//! Rule #1, enforced at runtime: game-derived data never lands in the repo.
//!
//! Everything larp produces from the user's files (converted assets,
//! prepared images, shader caches, crash dumps) is as much "from the game"
//! as the files themselves. Every tool that writes such output must call
//! [`ensure_outside_repo`] on the destination first.

use std::path::{Component, Path, PathBuf};

/// Marker file at the root of the source tree.
pub const ROOT_MARKER: &str = ".larp-root";

/// The source tree this binary was compiled from.
fn compiled_workspace_root() -> PathBuf {
    // crates/larp-core -> workspace root
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[derive(Debug, thiserror::Error)]
pub enum PolicyError {
    #[error(
        "refusing to use {path} for game-derived data: it is inside the larp source tree \
         ({root}). Keep game files, caches and outputs outside the repository"
    )]
    InsideRepo { path: PathBuf, root: PathBuf },
    #[error("cannot resolve {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Returns `Ok` only if `path` is outside every larp source tree.
///
/// `path` does not have to exist yet. Two checks are made:
/// 1. it is not below the source tree this binary was built from;
/// 2. none of its ancestors contains the [`ROOT_MARKER`] file (catches
///    other clones/copies of the repository).
pub fn ensure_outside_repo(path: &Path) -> Result<(), PolicyError> {
    let resolved = resolve(path)?;

    if let Ok(root) = std::fs::canonicalize(compiled_workspace_root())
        && root.join(ROOT_MARKER).is_file()
        && resolved.starts_with(&root)
    {
        return Err(PolicyError::InsideRepo {
            path: path.to_path_buf(),
            root,
        });
    }

    for ancestor in resolved.ancestors() {
        if ancestor.join(ROOT_MARKER).is_file() {
            return Err(PolicyError::InsideRepo {
                path: path.to_path_buf(),
                root: ancestor.to_path_buf(),
            });
        }
    }
    Ok(())
}

/// Canonicalizes the longest existing prefix of `path` and re-appends the
/// rest, so that paths which do not exist yet can still be compared.
fn resolve(path: &Path) -> Result<PathBuf, PolicyError> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|source| PolicyError::Io {
                path: path.to_path_buf(),
                source,
            })?
            .join(path)
    };

    let mut existing = absolute.as_path();
    let mut rest = Vec::new();
    loop {
        match std::fs::canonicalize(existing) {
            Ok(canon) => {
                let mut out = canon;
                for component in rest.iter().rev() {
                    out.push(component);
                }
                return Ok(normalize(&out));
            }
            Err(source) => match (existing.parent(), existing.file_name()) {
                (Some(parent), Some(name)) => {
                    rest.push(name.to_os_string());
                    existing = parent;
                }
                _ => {
                    return Err(PolicyError::Io {
                        path: path.to_path_buf(),
                        source,
                    });
                }
            },
        }
    }
}

/// Removes `.` and resolves `..` lexically (only used on the non-existing tail).
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_existing_path_inside_repo_is_rejected() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("newdir")
            .join("inside");
        assert!(
            matches!(
                ensure_outside_repo(&path),
                Err(PolicyError::InsideRepo { .. })
            ),
            "expected non-existing path resolving inside repo to return InsideRepo: {path:?}"
        );
    }

    /// Symlink tests need real symlinks; gated to Unix (the host here is
    /// macOS, CI runs Windows). Std-only tempdirs: no new dev-deps.
    #[cfg(unix)]
    mod symlink_tail {
        use super::*;
        use std::os::unix::fs::symlink;
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct TempDir(PathBuf);

        impl TempDir {
            fn new(label: &str) -> Self {
                static NEXT: AtomicUsize = AtomicUsize::new(0);
                let n = NEXT.fetch_add(1, Ordering::Relaxed);
                let dir = std::env::temp_dir()
                    .join(format!("larp-policy-{label}-{}-{n}", std::process::id()));
                std::fs::create_dir_all(&dir).expect("create temp dir");
                let dir = std::fs::canonicalize(&dir).expect("canonicalize temp dir");
                Self(dir)
            }

            fn path(&self) -> &Path {
                &self.0
            }
        }

        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        fn marked_repo(base: &Path) -> PathBuf {
            let repo = base.join("repo");
            std::fs::create_dir_all(&repo).expect("create repo dir");
            std::fs::write(repo.join(ROOT_MARKER), "").expect("write marker");
            repo
        }

        #[test]
        fn dangling_symlink_tail_into_marked_repo_is_rejected() {
            let base = TempDir::new("dangling-in");
            let repo = marked_repo(base.path());
            let cache = base.path().join("cache");
            std::fs::create_dir_all(&cache).expect("create cache dir");
            symlink(repo.join("newdir"), cache.join("link")).expect("create dangling link");
            for path in [cache.join("link"), cache.join("link").join("sub")] {
                assert!(
                    matches!(
                        ensure_outside_repo(&path),
                        Err(PolicyError::InsideRepo { ref root, .. }) if *root == repo
                    ),
                    "expected dangling link into repo to return InsideRepo at {repo:?}: {path:?}"
                );
            }
            symlink("../repo/newdir2", cache.join("rellink")).expect("create relative link");
            assert!(
                matches!(
                    ensure_outside_repo(&cache.join("rellink")),
                    Err(PolicyError::InsideRepo { .. })
                ),
                "expected relative dangling link into repo to be rejected"
            );
            symlink(repo.join("newdir3"), cache.join("link2")).expect("create link2");
            symlink(cache.join("link2"), cache.join("link1")).expect("create link1");
            assert!(
                matches!(
                    ensure_outside_repo(&cache.join("link1")),
                    Err(PolicyError::InsideRepo { .. })
                ),
                "expected chained dangling links into repo to be rejected"
            );
        }

        #[test]
        fn dangling_symlink_tail_outside_repo_is_allowed() {
            let base = TempDir::new("dangling-out");
            let cache = base.path().join("cache");
            std::fs::create_dir_all(&cache).expect("create cache dir");
            symlink(base.path().join("outside-newdir"), cache.join("link"))
                .expect("create dangling link");
            for path in [cache.join("link"), cache.join("link").join("sub/deep")] {
                assert!(
                    ensure_outside_repo(&path).is_ok(),
                    "expected dangling link outside repo to be allowed: {path:?}"
                );
            }
            let outside = base.path().join("outside");
            std::fs::create_dir_all(&outside).expect("create outside dir");
            symlink(&outside, cache.join("link2")).expect("create link to existing dir");
            assert!(
                ensure_outside_repo(&cache.join("link2").join("sub")).is_ok(),
                "expected link to existing outside dir to be allowed"
            );
        }

        #[test]
        fn plain_tail_behaviour_unchanged() {
            let base = TempDir::new("plain");
            let repo = marked_repo(base.path());
            let cache = base.path().join("cache");
            std::fs::create_dir_all(&cache).expect("create cache dir");
            std::fs::write(cache.join("plain-file"), b"x").expect("write plain file");
            for path in [
                cache.join("plain-file"),
                cache.join("plain-file").join("missing"),
                cache.join("missing").join("deep"),
            ] {
                assert!(
                    ensure_outside_repo(&path).is_ok(),
                    "expected plain outside path to be allowed: {path:?}"
                );
            }
            assert!(
                matches!(
                    ensure_outside_repo(&repo.join("newdir").join("sub")),
                    Err(PolicyError::InsideRepo { .. })
                ),
                "expected plain missing tail inside repo to be rejected"
            );
        }

        #[test]
        fn dotdot_after_dangling_symlink_uses_expanded_path() {
            let base = TempDir::new("dotdot");
            let repo = marked_repo(base.path());
            let cache = base.path().join("cache");
            std::fs::create_dir_all(&cache).expect("create cache dir");
            symlink(repo.join("newdir"), cache.join("link")).expect("create dangling link");
            assert!(
                matches!(
                    ensure_outside_repo(&cache.join("link").join("../evil")),
                    Err(PolicyError::InsideRepo { .. })
                ),
                "expected link/../evil to resolve inside the repo and be rejected"
            );
            let outside = base.path().join("outside");
            std::fs::create_dir_all(&outside).expect("create outside dir");
            symlink(outside.join("newdir"), cache.join("outlink")).expect("create outside link");
            assert!(
                ensure_outside_repo(&cache.join("outlink").join("../back")).is_ok(),
                "expected outside link/../back to be allowed"
            );
        }

        #[test]
        fn symlink_loop_tail_is_rejected_not_hang() {
            let base = TempDir::new("loop");
            let cache = base.path().join("cache");
            std::fs::create_dir_all(&cache).expect("create cache dir");
            symlink(cache.join("b"), cache.join("a")).expect("create link a");
            symlink(cache.join("a"), cache.join("b")).expect("create link b");
            symlink(cache.join("self"), cache.join("self")).expect("create self link");
            for path in [
                cache.join("a"),
                cache.join("a").join("sub"),
                cache.join("self"),
            ] {
                assert!(
                    matches!(ensure_outside_repo(&path), Err(PolicyError::Io { .. })),
                    "expected symlink loop to fail closed with Io error: {path:?}"
                );
            }
        }
    }
}
