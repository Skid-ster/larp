#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use crate::Console;

    fn cache() -> PathBuf {
        std::env::temp_dir().join("larp-safe-mode-cache")
    }

    fn value<'a>(plan: &'a Plan, var: &str) -> Option<&'a str> {
        plan.overrides
            .iter()
            .find(|o| o.var == var)
            .map(|o| o.value.as_str())
    }

    fn safe_plan() -> Plan {
        plan(true, false, &cache(), Given::default())
    }

    #[test]
    fn without_safe_mode_nothing_is_overridden() {
        let given = Given {
            console: Some(Console::SeriesX),
            stream_budget: Some(3000),
            card_budget: Some(5000),
        };
        let plan = plan(false, false, &cache(), given);
        assert!(!plan.safe);
        assert!(plan.overrides.is_empty());
        assert!(plan.left_alone.is_empty());
        assert_eq!(plan.console, Some(Console::SeriesX));
        assert_eq!(plan.stream_budget, Some(3000));
        assert_eq!(plan.card_budget, Some(5000));
        assert_eq!(banner(&plan), "");
    }

    #[test]
    fn safe_turns_off_the_optional_pieces() {
        let plan = safe_plan();
        assert_eq!(value(&plan, "LARP_NO_MODS"), Some("1"));
        assert_eq!(value(&plan, "LARP_MFG_UNLOCKER"), Some("0"));
        assert_eq!(value(&plan, "LARP_MFG_UNLOCKER_DLL"), Some(""));
        assert_eq!(value(&plan, "LARP_FRAME_GENERATION"), Some("off"));
        assert_eq!(value(&plan, "LARP_DISPLAY_MODE"), Some("windowed"));
        assert_eq!(
            value(&plan, "LARP_PIPELINE_CACHE_DIR"),
            Some(cache().join("safe-pipelines").to_string_lossy().as_ref())
        );
        // The upscaler and the replacement shaders are strict's.
        assert_eq!(value(&plan, "LARP_UPSCALER"), None);
        assert_eq!(value(&plan, "LARP_SHADER_REPLACE"), None);
        assert!(plan.left_alone.is_empty());
    }

    #[test]
    fn strict_adds_no_upscaler_and_no_replacement_shaders() {
        let plan = plan(true, true, &cache(), Given::default());
        assert!(plan.strict);
        assert_eq!(value(&plan, "LARP_UPSCALER"), Some("off"));
        assert_eq!(value(&plan, "LARP_SHADER_REPLACE"), Some("0"));
        // Already safe's, not a duplicate.
        assert_eq!(
            plan.overrides
                .iter()
                .filter(|o| o.var == "LARP_MFG_UNLOCKER")
                .count(),
            1
        );
        // The one thing strict cannot apply early enough is said.
        assert_eq!(plan.left_alone.len(), 1);
        assert_eq!(plan.left_alone[0].0, "LARP_AGILITY");
    }

    #[test]
    fn strict_alone_is_safe_too() {
        let plan = plan(false, true, &cache(), Given::default());
        assert!(plan.safe && plan.strict);
        assert_eq!(value(&plan, "LARP_NO_MODS"), Some("1"));
        assert_eq!(value(&plan, "LARP_UPSCALER"), Some("off"));
    }

    #[test]
    fn safe_defaults_the_budgets_and_the_console() {
        let plan = safe_plan();
        assert_eq!(plan.stream_budget, Some(STREAM_BUDGET_MB));
        assert_eq!(plan.card_budget, Some(CARD_BUDGET_MB));
        assert_eq!(plan.console, Some(Console::SeriesS));
        assert_eq!(STREAM_BUDGET_MB, 2000);
        assert_eq!(CARD_BUDGET_MB, 4096);
    }

    #[test]
    fn the_command_lines_budgets_and_console_are_kept() {
        let given = Given {
            console: Some(Console::SeriesX),
            stream_budget: Some(3000),
            card_budget: Some(5000),
        };
        let plan = plan(true, false, &cache(), given);
        assert_eq!(plan.stream_budget, Some(3000));
        assert_eq!(plan.card_budget, Some(5000));
        assert_eq!(plan.console, Some(Console::SeriesX));
        // Every safe override is still applied.
        assert_eq!(value(&plan, "LARP_NO_MODS"), Some("1"));
        assert_eq!(value(&plan, "LARP_FRAME_GENERATION"), Some("off"));
    }

    #[test]
    fn the_safe_pipeline_cache_is_beside_the_normal_one_and_outside_the_tree() {
        let safe = pipelines_dir(&cache());
        assert_eq!(safe, cache().join("safe-pipelines"));
        assert_ne!(safe, cache().join("pipelines"));
        assert!(!safe.starts_with(env!("CARGO_MANIFEST_DIR")));
        assert!(larp_core::ensure_outside_repo(&safe).is_ok());
    }

    #[test]
    fn the_banner_lists_every_override_budget_and_console() {
        let text = banner(&safe_plan());
        for important in [
            "SAFE MODE",
            "LARP_NO_MODS=1",
            "LARP_MFG_UNLOCKER=0",
            "LARP_FRAME_GENERATION=off",
            "LARP_DISPLAY_MODE=windowed",
            "safe-pipelines",
            "2000 MB",
            "4096 MB",
            "Series S",
        ] {
            assert!(text.contains(important), "{important} not in:\n{text}");
        }
        assert!(!text.contains("LARP_UPSCALER=off"), "{text}");
    }

    #[test]
    fn the_strict_banner_names_what_it_adds_and_what_it_leaves_alone() {
        let text = banner(&plan(true, true, &cache(), Given::default()));
        assert!(text.contains("SAFE MODE (strict)"), "{text}");
        assert!(text.contains("LARP_UPSCALER=off"), "{text}");
        assert!(text.contains("LARP_SHADER_REPLACE=0"), "{text}");
        assert!(text.contains("LARP_AGILITY"), "{text}");
        assert!(text.contains("not changed"), "{text}");
    }

    #[test]
    fn the_banner_says_when_the_command_line_gave_a_value() {
        let given = Given {
            console: Some(Console::SeriesX),
            stream_budget: Some(3000),
            card_budget: Some(5000),
        };
        let text = banner(&plan(true, false, &cache(), given));
        assert!(text.contains("3000 MB (the command line's)"), "{text}");
        assert!(text.contains("5000 MB (the command line's)"), "{text}");
        assert!(text.contains("Series X (the command line's)"), "{text}");
        assert!(
            !text.contains("2000 MB"),
            "the default replaced the command line's: {text}"
        );
    }

    #[test]
    fn safe_mode_and_strict_mode_come_from_the_environment() {
        for on in ["1", "true", "on", "yes", " TRUE "] {
            assert_eq!(env_flags(Some(on), None), (true, false), "{on:?}");
            assert_eq!(env_flags(None, Some(on)), (true, true), "{on:?}");
        }
        for off in ["", "0", "false", "no", "off"] {
            assert_eq!(env_flags(Some(off), Some(off)), (false, false), "{off:?}");
        }
        assert_eq!(env_flags(None, None), (false, false));
    }

    /// A folder of this test's own, removed at the end.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "larp-safe-mode-marker-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("the test folder");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write_exe(dir: &Path, bytes: &[u8]) -> PathBuf {
        let exe = dir.join("game_scarlett_master.exe");
        std::fs::write(&exe, bytes).expect("the test executable");
        exe
    }

    #[test]
    fn a_clean_exit_clears_the_crash_marker() {
        let dir = Scratch::new("clean");
        let exe = write_exe(dir.path(), b"build 1");
        // The cache folder is made by the first marker write.
        let cache = dir.path().join("cache");
        let marker = CrashMarker::new(&cache, &exe).expect("a marker");
        marker.arm();
        assert!(marker.path.exists(), "armed before the title starts");
        marker.clear();
        assert!(!marker.path.exists(), "removed on a clean return");
        assert!(
            !marker.take_previous(),
            "nothing is left to ask for safe mode"
        );
    }

    #[test]
    fn a_forced_termination_asks_for_exactly_one_safe_start() {
        let dir = Scratch::new("killed");
        let exe = write_exe(dir.path(), b"build 1");
        let running = CrashMarker::new(dir.path(), &exe).expect("a marker");
        running.arm();
        // The process is killed: nothing clears the marker.
        drop(running);

        let next = CrashMarker::new(dir.path(), &exe).expect("a marker");
        assert!(next.take_previous(), "the next start is Safe Mode");
        assert!(!next.path.exists(), "the marker is consumed");
        assert!(!next.take_previous(), "only one start is forced");
    }

    #[test]
    fn an_orderly_close_clears_the_marker_before_the_next_launch() {
        let dir = Scratch::new("orderly-close");
        let exe = write_exe(dir.path(), b"build 1");
        let cache = dir.path().join("cache");
        let marker = CrashMarker::new(&cache, &exe).expect("a marker");
        marker.arm();
        assert!(marker.path.exists(), "armed before the title starts");

        // What an orderly title close does before it ends the process: the
        // launcher registers this very hook (`main.rs`), and the shutdown
        // runs it before `TerminateProcess` skips the cleanup after `run`
        // returns. A normal window close must not force Safe Mode on the
        // next launch.
        let registered = marker.clone();
        larp_hle::modules::lifecycle::on_orderly_shutdown(Box::new(move || registered.clear()));
        larp_hle::modules::lifecycle::run_orderly_shutdown_hooks();
        assert!(
            !marker.path.exists(),
            "removed when the orderly shutdown begins"
        );

        // The relaunch (or any next start) reads no marker: it starts plain.
        let relaunched = CrashMarker::new(&cache, &exe).expect("a marker");
        assert!(
            !relaunched.take_previous(),
            "a normal close does not ask for Safe Mode"
        );
    }

    #[test]
    fn an_updated_executable_invalidates_an_old_marker() {
        let dir = Scratch::new("updated");
        let exe = write_exe(dir.path(), b"old build");
        let old = CrashMarker::new(dir.path(), &exe).expect("a marker");
        old.arm();

        // A new build: same path, other size (and usually other time).
        std::fs::write(&exe, b"new build with a different size").expect("the updated executable");
        let updated = CrashMarker::new(dir.path(), &exe).expect("a marker");
        assert!(!updated.take_previous(), "an older build's marker is stale");
        assert!(!updated.path.exists(), "the stale marker is cleared");

        // A marker for another executable at the same cache path is stale too.
        let other = dir.path().join("other.exe");
        std::fs::write(&other, b"same bytes").expect("the other executable");
        let other_marker = CrashMarker::new(dir.path(), &other).expect("a marker");
        other_marker.arm();
        let current = CrashMarker::new(dir.path(), &exe).expect("a marker");
        assert!(
            !current.take_previous(),
            "another executable's marker is stale"
        );
        assert!(!current.path.exists(), "the stale marker is cleared");
    }

    #[test]
    fn partial_and_corrupt_markers_are_ignored_and_cleared() {
        let dir = Scratch::new("partial");
        let exe = write_exe(dir.path(), b"build 1");
        let marker = CrashMarker::new(dir.path(), &exe).expect("a marker");
        for text in [
            "",
            "larp-safe-mode-marker=1\n",
            "larp-safe-mode-marker=1\npath=C:\\game.exe\nsize=12\n",
            "larp-safe-mode-marker=2\npath=C:\\game.exe\nsize=12\nmodified=3\n",
            "larp-safe-mode-marker=1\npath=C:\\game.exe\nsize=not-a-number\nmodified=3\n",
            "larp-safe-mode-marker=1\npath=C:\\game.exe\nsize=12\nmodified=3\nextra=4\n",
            "not a marker at all\n",
        ] {
            std::fs::write(&marker.path, text).expect("the test marker");
            assert!(!marker.take_previous(), "treated as absent: {text:?}");
            assert!(!marker.path.exists(), "cleared: {text:?}");
        }
    }

    #[test]
    fn marker_writes_are_atomic_and_replace_an_older_marker() {
        let dir = Scratch::new("atomic");
        let exe = write_exe(dir.path(), b"build 1");
        let marker = CrashMarker::new(dir.path(), &exe).expect("a marker");
        marker.arm();
        let first = std::fs::read_to_string(&marker.path).expect("the marker");
        assert_eq!(parse_marker(&first), Some(marker.exe.clone()), "{first}");
        marker.arm();
        let second = std::fs::read_to_string(&marker.path).expect("the marker");
        assert_eq!(parse_marker(&second), Some(marker.exe.clone()), "{second}");
        let temporary: Vec<_> = std::fs::read_dir(dir.path())
            .expect("the test folder")
            .flatten()
            .filter(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.contains(MARKER_FILE) && name.ends_with(".tmp")
            })
            .collect();
        assert!(temporary.is_empty(), "a temporary write was left behind");

        // A partial temp file from a killed writer is not the marker.
        let partial = dir
            .path()
            .join(format!(".{MARKER_FILE}.{}.tmp", std::process::id()));
        std::fs::write(&partial, "larp-safe-mode-marker=1\npath=half").expect("the partial file");
        marker.clear();
        assert!(
            !marker.take_previous(),
            "a partial temporary file is never read as the marker"
        );
    }

    #[test]
    fn a_marker_is_never_written_inside_the_source_tree() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("safe-mode-marker-never-made");
        let marker = CrashMarker {
            path: marker_path(&dir),
            exe: Executable {
                path: PathBuf::from("game.exe"),
                size: 1,
                modified: None,
            },
        };
        marker.arm();
        assert!(!dir.exists(), "the marker policy refused the source tree");
    }

    #[test]
    fn a_previous_crash_is_named_in_the_banner() {
        let plan = safe_plan().from_previous_crash();
        assert!(plan.from_previous_crash);
        let text = banner(&plan);
        assert!(text.contains("previous run"), "{text}");
        assert!(text.contains("crash marker"), "{text}");
    }
}
