//! `larp zip-logs`: bundles the latest logs and settings into a single `.zip`
//! with the Windows username stripped out for safe bug reporting.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

/// Redacts the profile roots and the username from `input`.
fn sanitize_text(input: &str) -> String {
    let user = std::env::var("USERNAME").ok().filter(|user| !user.is_empty());
    let userprofile = std::env::var_os("USERPROFILE").map(|value| value.to_string_lossy().into_owned());
    let home = std::env::var_os("HOME").map(|value| value.to_string_lossy().into_owned());
    let roots = profile_roots(userprofile.as_deref(), home.as_deref(), user.as_deref());
    sanitize_with(input, &roots, user.as_deref())
}

/// The profile roots whose paths are stripped from logs: `USERPROFILE`,
/// `HOME`, and the Wine (`Z:\home\<user>`) and Unix (`/home/<user>`) homes.
/// Trailing separators are dropped and the same path in any case or separator
/// is kept once.
fn profile_roots(userprofile: Option<&str>, home: Option<&str>, user: Option<&str>) -> Vec<String> {
    fn push(roots: &mut Vec<String>, value: &str) {
        let value = value.trim_end_matches(['\\', '/']);
        if value.is_empty() || roots.iter().any(|root| same_path(root, value)) {
            return;
        }
        roots.push(value.to_owned());
    }
    let mut roots = Vec::new();
    for value in [userprofile, home].into_iter().flatten() {
        push(&mut roots, value);
    }
    if let Some(user) = user.filter(|user| !user.is_empty()) {
        push(&mut roots, &format!("Z:\\home\\{user}"));
        push(&mut roots, &format!("/home/{user}"));
    }
    roots
}

/// `a` and `b` are the same path: ASCII case and `\`/`/` do not matter.
fn same_path(a: &str, b: &str) -> bool {
    fn norm(b: u8) -> u8 {
        if b == b'/' { b'\\' } else { b.to_ascii_lowercase() }
    }
    a.len() == b.len() && a.bytes().zip(b.bytes()).all(|(a, b)| norm(a) == norm(b))
}

/// Redacts `roots` (each whole, as `<user>`) and then `user`: a long,
/// uncommon name wherever it stands as a token, a short or common one
/// (`user`, `pc`, `admin`, `me`, `12`, or one character) only as a path
/// component. One pass, matching in place without per-variant allocations.
fn sanitize_with(input: &str, roots: &[String], user: Option<&str>) -> String {
    // Longest first: a root that contains another wins at its position.
    let mut roots: Vec<&str> = roots.iter().map(String::as_str).collect();
    roots.sort_by(|a, b| b.len().cmp(&a.len()));
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut copied = 0;
    while i < bytes.len() {
        let root = roots.iter().find(|root| {
            match_root(bytes, i, root.as_bytes()) && path_name_boundary(bytes, i, root.len())
        });
        if let Some(root) = root {
            out.push_str(&input[copied..i]);
            out.push_str("<user>");
            i += root.len();
            copied = i;
            continue;
        }
        if let Some(user) = user {
            if !user.is_empty()
                && token_boundary(bytes, i, user.len())
                && match_name(bytes, i, user.as_bytes())
                && (can_replace_bare(user) || path_context(bytes, i, user.len()))
            {
                out.push_str(&input[copied..i]);
                out.push_str("<user>");
                i += user.len();
                copied = i;
                continue;
            }
        }
        i += input[i..].chars().next().map_or(1, char::len_utf8);
    }
    out.push_str(&input[copied..]);
    out
}

/// A name distinctive enough to redact wherever it stands; short and common
/// ones are only redacted as path components.
fn can_replace_bare(user: &str) -> bool {
    const COMMON: [&str; 5] = ["user", "pc", "admin", "me", "12"];
    user.chars().count() >= 2 && !COMMON.iter().any(|name| user.eq_ignore_ascii_case(name))
}

/// `needle` matches at `at` ignoring ASCII case.
fn match_name(hay: &[u8], at: usize, needle: &[u8]) -> bool {
    hay.len() - at >= needle.len()
        && hay[at..at + needle.len()]
            .iter()
            .zip(needle)
            .all(|(h, n)| h.eq_ignore_ascii_case(n))
}

/// `needle` matches at `at` as a path: ASCII case does not matter, `\` and `/`
/// match each other, and a drive letter matches any letter.
fn match_root(hay: &[u8], at: usize, needle: &[u8]) -> bool {
    hay.len() - at >= needle.len()
        && needle.iter().enumerate().all(|(k, &n)| {
            let h = hay[at + k];
            if k == 0 && needle.get(1) == Some(&b':') {
                h.is_ascii_alphabetic()
            } else if n == b'\\' || n == b'/' {
                h == b'\\' || h == b'/'
            } else {
                h.eq_ignore_ascii_case(&n)
            }
        })
}

/// The token at `at..at+len` is not part of a longer word.
fn token_boundary(hay: &[u8], at: usize, len: usize) -> bool {
    let before = at.checked_sub(1).map(|i| hay[i]);
    let after = hay.get(at + len).copied();
    !before.is_some_and(|b| b.is_ascii_alphanumeric())
        && !after.is_some_and(|b| b.is_ascii_alphanumeric())
}

/// A path name does not continue into a longer name (`.` `-` `_` digits).
fn path_name_boundary(hay: &[u8], at: usize, len: usize) -> bool {
    fn name_byte(b: u8) -> bool {
        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
    }
    let before = at.checked_sub(1).map(|i| hay[i]);
    let after = hay.get(at + len).copied();
    !before.is_some_and(name_byte) && !after.is_some_and(name_byte)
}

/// The name is a path component: after a separator or drive, or before one.
fn path_context(hay: &[u8], at: usize, len: usize) -> bool {
    fn separator(b: u8) -> bool {
        b == b'\\' || b == b'/'
    }
    let before = at.checked_sub(1).map(|i| hay[i]);
    let after = hay.get(at + len).copied();
    before.is_some_and(|b| separator(b) || b == b':') || after.is_some_and(separator)
}

/// CRC-32 (IEEE 802.3, reflected `0xEDB8_8320`) table, built at compile time:
/// no dependency and nothing built per archive.
const CRC32_TABLE: [u32; 256] = crc32_table();

const fn crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc = (crc >> 8) ^ CRC32_TABLE[((crc ^ u32::from(byte)) & 0xFF) as usize];
    }
    !crc
}

/// Writes a standard uncompressed (Store) ZIP file containing `(name, bytes)` entries.
/// The text of a log or settings file whatever its encoding: UTF-16 by its
/// byte order mark (LE or BE), UTF-8 without its mark, and anything else as
/// UTF-8 with the bytes that are not UTF-8 replaced, so no file is left out of
/// the zip for its encoding. A UTF-16 file cut off after an odd byte ends
/// in U+FFFD for it.
fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], word: fn([u8; 2]) -> u16| {
        let words = rest.chunks_exact(2).map(|c| word([c[0], c[1]]));
        let mut text: String = char::decode_utf16(words)
            .map(|c| c.unwrap_or('\u{FFFD}'))
            .collect();
        if !rest.len().is_multiple_of(2) {
            text.push('\u{FFFD}');
        }
        text
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Adds the file at `path`, decoded ([`decode_text`]) and redacted
/// ([`sanitize_text`]), to `entries` as `zip_name`; a file that cannot be
/// read is left out.
fn add_text_file(entries: &mut Vec<(String, Vec<u8>)>, zip_name: String, path: &Path) {
    if let Ok(bytes) = fs::read(path) {
        let clean = sanitize_text(&decode_text(&bytes));
        entries.push((zip_name, clean.into_bytes()));
    }
}

/// Chooses a fresh archive name without replacing an earlier diagnostic bundle.
fn next_zip_path(out_dir: &Path, stamp: u64) -> PathBuf {
    let first = out_dir.join(format!("larp-logs-{stamp}.zip"));
    if !first.exists() {
        return first;
    }
    for suffix in 1u64.. {
        let candidate = out_dir.join(format!("larp-logs-{stamp}-{suffix}.zip"));
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!("the finite directory cannot contain every u64 suffix")
}

/// Rejects entries whose size, or the running archive offset they push past
/// `u32::MAX`, cannot be represented in a 32-bit zip, instead of silently
/// truncating them in the headers. Pure: takes `(name, len)` pairs, no data.
fn validate_zip_sizes(entries: &[(&str, usize)]) -> Result<()> {
    // The EOCD entry counts are 16-bit fields.
    if entries.len() > usize::from(u16::MAX) {
        anyhow::bail!(
            "zip has {} entries, more than the u16::MAX ({}) a classic zip can hold",
            entries.len(),
            u16::MAX
        );
    }
    let mut offset: u64 = 0;
    // Central directory bytes: 46-byte header + name, per entry. The EOCD
    // central-directory size is a 32-bit field.
    let mut central: u64 = 0;
    for (name, len) in entries {
        let len = u64::try_from(*len).unwrap_or(u64::MAX);
        let name_len = u64::try_from(name.len()).unwrap_or(u64::MAX);
        // The local and central headers write the name length as u16.
        if name_len > u64::from(u16::MAX) {
            anyhow::bail!(
                "zip entry {name:?} has a name of {name_len} bytes, longer than u16::MAX ({})",
                u16::MAX
            );
        }
        // Local header (30 bytes) + name + data, the bytes this entry adds.
        // Saturating: a fabricated len near usize::MAX must not overflow here.
        let entry = 30u64.saturating_add(name_len).saturating_add(len);
        offset = offset.saturating_add(entry);
        central = central.saturating_add(46u64.saturating_add(name_len));
        if len > u32::MAX as u64 || offset > u32::MAX as u64 {
            anyhow::bail!(
                "zip entry {name:?} does not fit in a 32-bit zip (size {len} bytes, running offset {offset})"
            );
        }
    }
    // The EOCD central-directory size is a 32-bit field.
    if central > u32::MAX as u64 {
        anyhow::bail!(
            "zip central directory would be {central} bytes, larger than u32::MAX ({})",
            u32::MAX
        );
    }
    Ok(())
}

fn write_zip(dest: &Path, entries: &[(String, Vec<u8>)]) -> Result<()> {
    let sizes: Vec<(&str, usize)> = entries.iter().map(|(n, d)| (n.as_str(), d.len())).collect();
    validate_zip_sizes(&sizes)?;
    // create_new closes the race between choosing a free name and creating it.
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)
        .with_context(|| format!("creating {}", dest.display()))?;
    let mut central = Vec::new();
    let mut offset = 0u32;

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32(data);
        // Checked above by validate_zip_sizes: both fit in u32.
        let size = u32::try_from(data.len()).expect("entry size validated before writing");

        // Local file header
        let mut local = Vec::with_capacity(30 + name_bytes.len());
        local.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        local.extend_from_slice(&20u16.to_le_bytes()); // version needed
        const UTF8_NAMES: u16 = 1 << 11;
        local.extend_from_slice(&UTF8_NAMES.to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes()); // method = Store
        local.extend_from_slice(&0u16.to_le_bytes()); // mod time
        local.extend_from_slice(&0u16.to_le_bytes()); // mod date
        local.extend_from_slice(&crc.to_le_bytes());
        local.extend_from_slice(&size.to_le_bytes());
        local.extend_from_slice(&size.to_le_bytes());
        local.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes()); // extra len
        local.extend_from_slice(name_bytes);

        f.write_all(&local)?;
        f.write_all(data)?;

        // Central directory header
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&UTF8_NAMES.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // method = Store
        central.extend_from_slice(&0u16.to_le_bytes()); // mod time
        central.extend_from_slice(&0u16.to_le_bytes()); // mod date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);

        // Checked above: the running offset cannot exceed u32::MAX.
        offset += u32::try_from(local.len() + data.len()).expect("entry size validated before writing");
    }

    let cd_offset = offset;
    // Checked above by validate_zip_sizes: fits in u32.
    let cd_size = u32::try_from(central.len()).expect("central directory size validated before writing");
    f.write_all(&central)?;

    // End of central directory record
    // Checked above by validate_zip_sizes: fits in u16.
    let count = u16::try_from(entries.len()).expect("entry count validated before writing");
    f.write_all(&0x0605_4B50u32.to_le_bytes())?;
    f.write_all(&0u16.to_le_bytes())?;
    f.write_all(&0u16.to_le_bytes())?;
    f.write_all(&count.to_le_bytes())?;
    f.write_all(&count.to_le_bytes())?;
    f.write_all(&cd_size.to_le_bytes())?;
    f.write_all(&cd_offset.to_le_bytes())?;
    f.write_all(&0u16.to_le_bytes())?;
    Ok(())
}

/// Writes an archive without losing a name if another collector wins the race.
fn write_zip_unique(out_dir: &Path, stamp: u64, entries: &[(String, Vec<u8>)]) -> Result<PathBuf> {
    write_zip_unique_with(out_dir, stamp, entries, write_zip)
}

fn write_zip_unique_with(
    out_dir: &Path,
    stamp: u64,
    entries: &[(String, Vec<u8>)],
    mut write: impl FnMut(&Path, &[(String, Vec<u8>)]) -> Result<()>,
) -> Result<PathBuf> {
    loop {
        let dest = next_zip_path(out_dir, stamp);
        match write(&dest, entries) {
            Ok(()) => return Ok(dest),
            Err(error)
                if error.chain().any(|cause| {
                    cause
                        .downcast_ref::<io::Error>()
                        .is_some_and(|io_error| io_error.kind() == io::ErrorKind::AlreadyExists)
                }) =>
            {
                // Another process created this candidate after next_zip_path checked it.
            }
            Err(error) => return Err(error),
        }
    }
}
/// The controls file larp reads, the first of its places that is a file,
/// in the order `gameinput::mouse` tries them: `LARP_CONTROLS_INI`
/// (`explicit`, trimmed), `<root>\controls.ini`,
/// `<root>\data\7952987A\controls.ini`, `<bin>\controls.ini`, the working
/// folder's (`cwd`), then the folder of the title's `settings.ini`
/// (`settings_dir`: `<data>\7952987A` of the data folder larp uses).
fn controls_file(
    explicit: Option<&str>,
    root: &Path,
    bin_dir: &Path,
    cwd: Option<&Path>,
    settings_dir: Option<&Path>,
) -> Option<PathBuf> {
    let explicit = explicit.and_then(|p| larp_core::config::env_path_value(std::ffi::OsStr::new(p)));
    explicit
        .into_iter()
        .chain([
            root.join("controls.ini"),
            root.join("data").join("7952987A").join("controls.ini"),
            bin_dir.join("controls.ini"),
        ])
        .chain(cwd.map(|d| d.join("controls.ini")))
        .chain(settings_dir.map(|d| d.join("controls.ini")))
        .find(|p| p.is_file())
}

/// The data folders to take each title's `crashes.log` and `settings.ini`
/// from, with the folder name they get in the zip: the one larp uses
/// (`configured`, `larp_core::Config`'s: `LARP_DATA_DIR`, else the user's
/// folder) as `data`, and without the variable (`env_set`) the folder beside
/// larp as well, which the launchers point the variable at.
fn data_dirs(configured: Option<PathBuf>, env_set: bool, root: &Path) -> Vec<(&'static str, PathBuf)> {
    let beside = root.join("data");
    match configured {
        Some(dir) if env_set || dir == beside => vec![("data", dir)],
        Some(dir) => vec![("data", dir), ("data-beside-larp", beside)],
        None => vec![("data", beside)],
    }
}

/// Log files one archive keeps. `play.log` and `crashes.log` are always
/// kept; the caps bound the file count and the source bytes of the rest.
const MAX_LOG_FILES: usize = 32;
const MAX_LOG_BYTES: u64 = 16 * 1024 * 1024;

/// A log to bundle, with the mtime and size that select it.
struct LogFile {
    zip_name: String,
    path: PathBuf,
    mtime: SystemTime,
    len: u64,
    priority: bool,
}

impl LogFile {
    /// The log at `path` as `zip_name`, or nothing if it cannot be read.
    fn at(zip_name: String, path: PathBuf) -> Option<Self> {
        let meta = fs::metadata(&path).ok()?;
        Some(Self {
            priority: is_priority_log_name(&zip_name),
            zip_name,
            path,
            mtime: meta.modified().unwrap_or(UNIX_EPOCH),
            len: meta.len(),
        })
    }
}

/// The logs a bug report needs most: the main log and the crash log.
fn is_priority_log_name(zip_name: &str) -> bool {
    Path::new(zip_name).file_name().is_some_and(|name| {
        let name = name.to_string_lossy();
        name.eq_ignore_ascii_case("play.log") || name.eq_ignore_ascii_case("crashes.log")
    })
}

/// Whether a file in a logs folder goes into the zip: the logs, and the
/// text files diagnostics leave there (`*.txt`).
fn is_log_text(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("log") || e.eq_ignore_ascii_case("txt"))
}

/// The text files the layer keeps beside its compiled pipelines, which a
/// report on pipelines compiled again or drawn wrong needs and which are in
/// no logs folder: the static samplers' order (Wine) and the pipelines
/// lists.
const PIPELINE_NOTES: [&str; 3] = ["static-samplers.txt", "quad-pipelines.txt", "drawn-pipelines.txt"];
/// The largest of them taken: they are lists of names, a few hundred KB.
const PIPELINE_NOTE_MAX: u64 = 8 << 20;

/// The pipelines folders to look in, the one in use first:
/// `LARP_PIPELINE_CACHE_DIR` (`explicit`), `pipelines` under the cache
/// larp uses (`cache`), and under the `cache` folder beside larp, which the
/// launchers name.
fn pipeline_dirs(explicit: Option<&str>, cache: Option<&Path>, root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let explicit = explicit.map(str::trim).filter(|p| !p.is_empty()).map(PathBuf::from);
    for dir in explicit
        .into_iter()
        .chain(cache.map(|c| c.join("pipelines")))
        .chain([root.join("cache").join("pipelines")])
    {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// Adds each of [`PIPELINE_NOTES`] from the first of `dirs` that has it,
/// as `cache/pipelines/<name>`.
fn add_pipeline_notes(entries: &mut Vec<(String, Vec<u8>)>, dirs: &[PathBuf]) {
    for name in PIPELINE_NOTES {
        let found = dirs.iter().map(|dir| dir.join(name)).find(|p| p.is_file());
        if let Some(path) = found
            && fs::metadata(&path).is_ok_and(|m| m.len() <= PIPELINE_NOTE_MAX)
        {
            add_text_file(entries, format!("cache/pipelines/{name}"), &path);
        }
    }
}

/// Every `*.log` and `*.txt` in `logs/` and `bin/logs/`, under those names
/// in the zip.
fn collect_logs(root: &Path, bin_dir: &Path) -> Vec<LogFile> {
    let mut logs = Vec::new();
    for (dir, prefix) in [(root.join("logs"), "logs"), (bin_dir.join("logs"), "bin/logs")] {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            let path = ent.path();
            if !path.is_file() || !is_log_text(&path) {
                continue;
            }
            let Some(name) = path.file_name().map(|name| name.to_string_lossy().into_owned()) else {
                continue;
            };
            logs.extend(LogFile::at(format!("{prefix}/{name}"), path));
        }
    }
    logs
}

/// The logs to bundle, newest first: `play.log`/`crashes.log` first and always
/// kept, then the rest while the file count is under `max_files` and the
/// source bytes are under `max_bytes`. A priority log can pass the caps; they
/// bound everything else.
fn select_logs(mut logs: Vec<LogFile>, max_files: usize, max_bytes: u64) -> Vec<LogFile> {
    logs.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then_with(|| b.mtime.cmp(&a.mtime))
            .then_with(|| a.zip_name.cmp(&b.zip_name))
    });
    let mut kept = Vec::new();
    let mut bytes = 0u64;
    for log in logs {
        if log.priority {
            bytes = bytes.saturating_add(log.len);
            kept.push(log);
        } else if kept.len() < max_files && bytes.saturating_add(log.len) <= max_bytes {
            bytes += log.len;
            kept.push(log);
        }
    }
    kept
}

pub fn run() -> Result<()> {
    let exe = std::env::current_exe().context("locating larp.exe")?;
    let bin_dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let root = bin_dir.parent().unwrap_or(bin_dir);

    // 1. logs: logs\*.log/*.txt, bin\logs\*.log/*.txt, and each title's crashes.log.
    let mut logs = collect_logs(root, bin_dir);
    let mut data_entries = Vec::new();
    let config = larp_core::Config::load().ok();
    let configured = config.as_ref().map(|c| c.data_dir.clone());
    let cache = config.as_ref().map(|c| c.cache_dir.clone());
    let env_set = larp_core::config::env_path("LARP_DATA_DIR").is_some();
    let settings_dir = configured.as_ref().map(|d| d.join("7952987A"));
    for (prefix, data_dir) in data_dirs(configured, env_set, root) {
        if let Ok(rd) = fs::read_dir(&data_dir) {
            for ent in rd.flatten() {
                let sub = ent.path();
                if sub.is_dir() {
                    let title_id = sub.file_name().unwrap_or_default().to_string_lossy();
                    let crashes = sub.join("crashes.log");
                    if crashes.is_file() {
                        logs.extend(LogFile::at(format!("{prefix}/{title_id}/crashes.log"), crashes));
                    }
                    let settings = sub.join("settings.ini");
                    if settings.is_file() {
                        add_text_file(&mut data_entries, format!("{prefix}/{title_id}/settings.ini"), &settings);
                    }
                }
            }
        }
    }

    let mut entries = Vec::new();
    for log in select_logs(logs, MAX_LOG_FILES, MAX_LOG_BYTES) {
        let LogFile { zip_name, path, .. } = log;
        add_text_file(&mut entries, zip_name, &path);
    }

    // 2. options.ini & controls.ini, and the package's build note
    for name in ["options.ini", "BUILD.txt"] {
        let path = root.join(name);
        if path.is_file() {
            add_text_file(&mut entries, name.to_owned(), &path);
        }
    }
    let explicit = std::env::var("LARP_CONTROLS_INI").ok();
    if let Some(controls) =
        controls_file(explicit.as_deref(), root, bin_dir, std::env::current_dir().ok().as_deref(), settings_dir.as_deref())
    {
        add_text_file(&mut entries, "controls.ini".to_owned(), &controls);
    }

    // 3. data\*\settings.ini (each title's crashes.log joined the logs above)
    entries.extend(data_entries);

    // 4. the text files beside the compiled pipelines
    let explicit = std::env::var("LARP_PIPELINE_CACHE_DIR").ok();
    add_pipeline_notes(&mut entries, &pipeline_dirs(explicit.as_deref(), cache.as_deref(), root));

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let out_dir = if root.join("logs").is_dir() {
        root.join("logs")
    } else {
        root.to_path_buf()
    };
    let zip_path = write_zip_unique(&out_dir, stamp, &entries)?;

    for (name, _) in &entries {
        println!("in the zip: {name}");
    }
    if entries.is_empty() {
        println!("No log files found yet.");
    }
    let kb = fs::metadata(&zip_path)
        .map_or(0, |m| m.len())
        .div_ceil(1024);
    println!(
        "Logs zipped ({kb} KB, Windows username stripped): {}",
        zip_path.display()
    );
    Ok(())
}

#[cfg(test)]
mod zip_path_tests {
    use super::{
        next_zip_path, validate_zip_sizes, write_zip, write_zip_unique, write_zip_unique_with,
    };

    /// The checked-arithmetic guard must not change a byte for valid inputs:
    /// two small Store entries, with the exact bytes the format prescribes
    /// (signatures, sizes, offsets 37 and 77, central dir of 102 bytes, EOCD).
    #[test]
    fn write_zip_bytes_match_the_store_format_for_valid_entries() {
        let dir = std::env::temp_dir().join(format!("larp-zip-golden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("golden.zip");
        let entries = vec![
            ("a.txt".to_owned(), b"hi".to_vec()),
            ("b.txt".to_owned(), b"there".to_vec()),
        ];
        write_zip(&dest, &entries).unwrap();
        let zip = std::fs::read(&dest).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        let local = |name: &[u8], data: &[u8]| -> Vec<u8> {
            let mut v = Vec::new();
            v.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
            v.extend_from_slice(&20u16.to_le_bytes()); // version needed
            v.extend_from_slice(&(1u16 << 11).to_le_bytes()); // UTF-8 names
            v.extend_from_slice(&0u16.to_le_bytes()); // method = Store
            v.extend_from_slice(&0u16.to_le_bytes()); // mod time
            v.extend_from_slice(&0u16.to_le_bytes()); // mod date
            v.extend_from_slice(&super::crc32(data).to_le_bytes());
            v.extend_from_slice(&(data.len() as u32).to_le_bytes());
            v.extend_from_slice(&(data.len() as u32).to_le_bytes());
            v.extend_from_slice(&(name.len() as u16).to_le_bytes());
            v.extend_from_slice(&0u16.to_le_bytes()); // extra len
            v.extend_from_slice(name);
            v
        };
        let central = |name: &[u8], data: &[u8], offset: u32| -> Vec<u8> {
            let mut v = Vec::new();
            v.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
            v.extend_from_slice(&20u16.to_le_bytes()); // version made by
            v.extend_from_slice(&20u16.to_le_bytes()); // version needed
            v.extend_from_slice(&(1u16 << 11).to_le_bytes()); // UTF-8 names
            v.extend_from_slice(&0u16.to_le_bytes()); // method = Store
            v.extend_from_slice(&0u16.to_le_bytes()); // mod time
            v.extend_from_slice(&0u16.to_le_bytes()); // mod date
            v.extend_from_slice(&super::crc32(data).to_le_bytes());
            v.extend_from_slice(&(data.len() as u32).to_le_bytes());
            v.extend_from_slice(&(data.len() as u32).to_le_bytes());
            v.extend_from_slice(&(name.len() as u16).to_le_bytes());
            v.extend_from_slice(&0u16.to_le_bytes()); // extra len
            v.extend_from_slice(&0u16.to_le_bytes()); // comment len
            v.extend_from_slice(&0u16.to_le_bytes()); // disk start
            v.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            v.extend_from_slice(&0u32.to_le_bytes()); // external attrs
            v.extend_from_slice(&offset.to_le_bytes());
            v.extend_from_slice(name);
            v
        };
        let mut want = Vec::new();
        want.extend(local(b"a.txt", b"hi"));
        want.extend(b"hi"); // entry 1 starts at 0, ends at offset 37
        want.extend(local(b"b.txt", b"there"));
        want.extend(b"there"); // entry 2 starts at 37, ends at offset 77
        want.extend(central(b"a.txt", b"hi", 0));
        want.extend(central(b"b.txt", b"there", 37));
        want.extend_from_slice(&0x0605_4B50u32.to_le_bytes()); // EOCD
        want.extend_from_slice(&0u16.to_le_bytes()); // disk number
        want.extend_from_slice(&0u16.to_le_bytes()); // start disk
        want.extend_from_slice(&2u16.to_le_bytes()); // entries on disk
        want.extend_from_slice(&2u16.to_le_bytes()); // total entries
        want.extend_from_slice(&102u32.to_le_bytes()); // central dir size
        want.extend_from_slice(&77u32.to_le_bytes()); // central dir offset
        want.extend_from_slice(&0u16.to_le_bytes()); // comment len
        assert_eq!(zip, want, "the zip bytes for valid entries are unchanged");
    }

    /// Sizes that cannot be represented in a 32-bit zip are rejected, not
    /// silently truncated by the `as u32` casts they replace.
    #[test]
    fn oversized_entries_are_rejected_instead_of_truncated() {
        // A size past u32::MAX: rejected (pre-fix this truncated to 16).
        let huge: usize = (1usize << 32) + 16;
        let error = validate_zip_sizes(&[("big.log", huge)]).unwrap_err();
        assert!(error.to_string().contains("big.log"), "{error}");
        // The largest size that still fits exactly, with its header bytes: ok.
        let fits = u32::MAX as usize - 30 - "max.log".len();
        assert!(validate_zip_sizes(&[("max.log", fits)]).is_ok());
        // u32::MAX alone pushes the running offset past u32::MAX: rejected.
        assert!(validate_zip_sizes(&[("max.log", u32::MAX as usize)]).is_err());
    }

    /// The 16-bit name-length field (`name_bytes.len() as u16`) must not
    /// truncate: names longer than u16::MAX bytes are rejected.
    #[test]
    fn oversized_names_are_rejected_instead_of_truncated() {
        // u16::MAX bytes of 'a': the largest name that fits, ok.
        let max_name = "a".repeat(u16::MAX as usize);
        let max_data = u32::MAX as usize - 30 - max_name.len();
        assert!(validate_zip_sizes(&[(&max_name, max_data)]).is_ok());
        // One byte longer: the header's u16 name length would wrap to 0.
        let over_name = "a".repeat(u16::MAX as usize + 1);
        let error = validate_zip_sizes(&[(&over_name, 1)]).unwrap_err();
        assert!(error.to_string().contains("u16::MAX"), "{error}");
    }

    /// The EOCD entry counts are 16-bit: more than u16::MAX entries are
    /// rejected instead of wrapping the count.
    #[test]
    fn too_many_entries_are_rejected_instead_of_truncated() {
        // u16::MAX tiny entries: the count still fits, ok.
        let max_entries: Vec<(&str, usize)> =
            (0..u16::MAX).map(|_| ("e", 0)).collect();
        assert_eq!(max_entries.len(), usize::from(u16::MAX));
        assert!(validate_zip_sizes(&max_entries).is_ok());
        // One entry more: `entries.len() as u16` would wrap to 0.
        let over_entries: Vec<(&str, usize)> =
            (0..=u16::MAX).map(|_| ("e", 0)).collect();
        let error = validate_zip_sizes(&over_entries).unwrap_err();
        assert!(error.to_string().contains("u16::MAX"), "{error}");
    }

    /// The EOCD central-directory size is 32-bit: a directory past u32::MAX
    /// bytes is rejected instead of truncating `central.len() as u32`.
    #[test]
    fn oversized_central_directory_is_rejected_instead_of_truncated() {
        // u16::MAX entries whose running local offset (65535 * 65530 ≈
        // 4.2945 GB) stays within u32::MAX, but whose central directory
        // (65535 * 65546 bytes) does not: only the central check can catch
        // this, so the message must name the central directory.
        let big_name = "b".repeat(65_500);
        let entries: Vec<(&str, usize)> = vec![(&big_name, 0); u16::MAX as usize];
        let error = validate_zip_sizes(&entries).unwrap_err();
        assert!(
            error.to_string().contains("central directory"),
            "{error}"
        );
    }

    #[test]
    fn zip_path_uses_a_suffix_instead_of_replacing_an_existing_archive() {
        let dir = std::env::temp_dir().join(format!("larp-zip-path-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let first = next_zip_path(&dir, 42);
        assert_eq!(first.file_name().unwrap(), "larp-logs-42.zip");
        std::fs::write(&first, b"keep this archive").unwrap();

        let second = next_zip_path(&dir, 42);
        assert_eq!(second.file_name().unwrap(), "larp-logs-42-1.zip");
        std::fs::write(&second, b"keep this archive too").unwrap();

        let third = next_zip_path(&dir, 42);
        assert_eq!(third.file_name().unwrap(), "larp-logs-42-2.zip");
        assert_eq!(std::fs::read(&first).unwrap(), b"keep this archive");
        assert_eq!(std::fs::read(&second).unwrap(), b"keep this archive too");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unique_writer_skips_names_claimed_before_it_starts() {
        let dir = std::env::temp_dir().join(format!("larp-zip-race-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let first = dir.join("larp-logs-42.zip");
        let second = dir.join("larp-logs-42-1.zip");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();

        let path = write_zip_unique(&dir, 42, &[]).unwrap();
        assert_eq!(path.file_name().unwrap(), "larp-logs-42-2.zip");
        assert_eq!(std::fs::read(first).unwrap(), b"first");
        assert_eq!(std::fs::read(second).unwrap(), b"second");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unique_writer_retries_when_another_process_claims_the_name() {
        let dir = std::env::temp_dir().join(format!("larp-zip-race-retry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut attempts = 0;
        let path = write_zip_unique_with(&dir, 42, &[], |dest, entries| {
            attempts += 1;
            if attempts == 1 {
                std::fs::write(dest, b"created by racing process").unwrap();
                return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists).into());
            }
            write_zip(dest, entries)
        })
        .unwrap();

        assert_eq!(attempts, 2);
        assert_eq!(path.file_name().unwrap(), "larp-logs-42-1.zip");
        assert_eq!(
            std::fs::read(dir.join("larp-logs-42.zip")).unwrap(),
            b"created by racing process"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_zip_never_truncates_an_existing_archive() {
        let dir = std::env::temp_dir().join(format!("larp-zip-create-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("existing.zip");
        std::fs::write(&dest, b"keep this archive").unwrap();

        assert!(write_zip(&dest, &[]).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"keep this archive");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod encoding_tests {
    use super::{add_text_file, decode_text};

    #[test]
    fn unicode_entry_names_are_marked_as_utf8_in_both_headers() {
        let name = "logs/日本語.log";
        let dest = std::env::temp_dir().join(format!("larp-zip-utf8-{}.zip", std::process::id()));
        super::write_zip(&dest, &[(name.to_owned(), Vec::new())]).unwrap();
        let zip = std::fs::read(&dest).unwrap();
        std::fs::remove_file(dest).unwrap();
        let central = 30 + name.len();
        for (flags, filename) in [(6, 30), (central + 8, central + 46)] {
            assert_ne!(u16::from_le_bytes([zip[flags], zip[flags + 1]]) & (1 << 11), 0);
            assert_eq!(&zip[filename..filename + name.len()], name.as_bytes());
        }
    }

    #[test]
    fn same_named_logs_keep_their_source_directories() {
        let root = std::env::temp_dir().join(format!("larp-log-paths-{}", std::process::id()));
        let bin = root.join("bin");
        for (dir, data) in [(&root, "root"), (&bin, "bin")] {
            std::fs::create_dir_all(dir.join("logs")).unwrap();
            std::fs::write(dir.join("logs/play.log"), data).unwrap();
        }
        let mut logs = super::collect_logs(&root, &bin);
        logs.sort_by(|a, b| a.zip_name.cmp(&b.zip_name));
        let kept = super::select_logs(logs, 32, u64::MAX);
        let mut entries: Vec<(String, String)> = kept
            .iter()
            .map(|log| (log.zip_name.clone(), std::fs::read_to_string(&log.path).unwrap()))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(
            entries,
            [
                ("bin/logs/play.log".to_owned(), "bin".to_owned()),
                ("logs/play.log".to_owned(), "root".to_owned()),
            ]
        );
    }

    /// A play.log written as UTF-16 LE (with its byte order mark) goes into
    /// the zip, decoded, with the profile path in it redacted. It was left
    /// out before: `fs::read_to_string` refused it and nothing said so.
    #[test]
    fn a_utf16_play_log_is_included_and_redacted() {
        let user = std::env::var("USERNAME").expect("USERNAME, which the redaction reads");
        assert!(!user.is_empty(), "a USERNAME the redaction acts on");
        let text = format!(r"INFO mods: C:\Users\{user}\Larp\bin\larp.exe")
            + "\r\nERROR device removed\r\n";
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        let dir = std::env::temp_dir().join(format!("larp-ziplogs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let path = dir.join("play.log");
        std::fs::write(&path, &bytes).expect("the log written");
        let mut entries = Vec::new();
        add_text_file(&mut entries, "logs/play.log".to_owned(), &path);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(entries.len(), 1, "the log is in the zip");
        let got = String::from_utf8(entries[0].1.clone()).expect("UTF-8 in the zip");
        assert_eq!(
            got,
            r"INFO mods: <user>\Larp\bin\larp.exe".to_owned()
                + "\r\nERROR device removed\r\n"
        );
    }

    #[test]
    fn every_encoding_decodes() {
        let be: Vec<u8> = [0xFE, 0xFF]
            .into_iter()
            .chain("é ok".encode_utf16().flat_map(u16::to_be_bytes))
            .collect();
        assert_eq!(decode_text(&be), "é ok", "UTF-16 BE");
        // Cut off after an odd byte, and a lone surrogate: each a U+FFFD.
        assert_eq!(
            decode_text(&[0xFF, 0xFE, b'o', 0, b'k', 0, b'!']),
            "ok\u{FFFD}"
        );
        assert_eq!(decode_text(&[0xFF, 0xFE, 0x00, 0xD8, b'a', 0]), "\u{FFFD}a");
        assert_eq!(
            decode_text(b"\xEF\xBB\xBFkey = 1"),
            "key = 1",
            "UTF-8 without its mark"
        );
        assert_eq!(decode_text("plain é".as_bytes()), "plain é");
        // A code-page byte (0xE9, é in Windows-1252) is replaced, the rest kept.
        assert_eq!(
            decode_text(b"caf\xE9 crash at +0x19f4f58"),
            "caf\u{FFFD} crash at +0x19f4f58"
        );
    }
}

#[cfg(test)]
mod place_tests {
    use super::{
        PIPELINE_NOTES, add_pipeline_notes, collect_logs, controls_file, data_dirs, pipeline_dirs,
        select_logs,
    };
    use std::path::{Path, PathBuf};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("larp-ziplogs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        dir
    }

    /// The controls file larp loads, in larp's order: `LARP_CONTROLS_INI`,
    /// beside the folder of `bin`, the title's data folder there, then `bin`.
    #[test]
    fn the_controls_file_is_the_one_larp_reads() {
        let root = scratch("controls");
        let bin = root.join("bin");
        let title = root.join("data").join("7952987A");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&title).unwrap();
        assert_eq!(controls_file(None, &root, &bin, None, None), None);
        // The working folder comes last, as in the game's loader.
        let cwd = root.join("cwd");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::write(cwd.join("controls.ini"), "w").unwrap();
        assert_eq!(controls_file(None, &root, &bin, Some(&cwd), None), Some(cwd.join("controls.ini")));
        std::fs::write(bin.join("controls.ini"), "a").unwrap();
        assert_eq!(controls_file(None, &root, &bin, None, None), Some(bin.join("controls.ini")));
        assert_eq!(controls_file(None, &root, &bin, Some(&cwd), None), Some(bin.join("controls.ini")));
        std::fs::write(title.join("controls.ini"), "b").unwrap();
        assert_eq!(controls_file(None, &root, &bin, None, None), Some(title.join("controls.ini")));
        std::fs::write(root.join("controls.ini"), "c").unwrap();
        assert_eq!(controls_file(None, &root, &bin, None, None), Some(root.join("controls.ini")));
        let elsewhere = root.join("mine.ini");
        std::fs::write(&elsewhere, "d").unwrap();
        let given = format!(" {} ", elsewhere.display());
        assert_eq!(controls_file(Some(&given), &root, &bin, None, None), Some(elsewhere.clone()));
        // cmd keeps the quotes of `set LARP_CONTROLS_INI="D:\my keys\controls.ini"`.
        let quoted = format!("\"{}\" ", elsewhere.display());
        assert_eq!(controls_file(Some(&quoted), &root, &bin, None, None), Some(elsewhere.clone()));
        // A path given that is not there: larp goes on to its own places.
        let missing = root.join("missing.ini").display().to_string();
        assert_eq!(controls_file(Some(&missing), &root, &bin, None, None), Some(root.join("controls.ini")));
        // The folder of the title's settings.ini comes after them all, as in the
        // game's loader: a file there is the one taken when no other place has one.
        let data = root.join("user-data").join("7952987A");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("controls.ini"), "e").unwrap();
        assert_eq!(controls_file(None, &root, &bin, None, Some(&data)), Some(root.join("controls.ini")));
        for p in [root.join("controls.ini"), title.join("controls.ini"), bin.join("controls.ini")] {
            std::fs::remove_file(p).unwrap();
        }
        assert_eq!(controls_file(None, &root, &bin, None, Some(&data)), Some(data.join("controls.ini")));
        assert_eq!(controls_file(None, &root, &bin, Some(&cwd), Some(&data)), Some(cwd.join("controls.ini")));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Without `LARP_DATA_DIR` larp keeps its data in the user's folder
    /// (`larp_core::Config`): that one is taken, and the folder beside larp
    /// too, as the launchers use it. With the variable, that folder only.
    #[test]
    fn the_data_folders_are_the_ones_larp_writes() {
        let root = Path::new("L:/Larp");
        let user = PathBuf::from("U:/AppData/Local/larp/data");
        assert_eq!(
            data_dirs(Some(user.clone()), false, root),
            vec![("data", user.clone()), ("data-beside-larp", root.join("data"))]
        );
        let set = PathBuf::from("D:/saves");
        assert_eq!(data_dirs(Some(set.clone()), true, root), vec![("data", set)]);
        // The launchers point the variable beside larp: one folder, once.
        assert_eq!(data_dirs(Some(root.join("data")), false, root), vec![("data", root.join("data"))]);
        assert_eq!(data_dirs(None, false, root), vec![("data", root.join("data"))]);
    }

    /// Diagnostics' text files in a logs folder go in beside the logs;
    /// an earlier zip and other files there do not. Adapted to the mirror's
    /// `collect_logs`/`select_logs` selection.
    #[test]
    fn text_files_in_the_logs_folder_are_taken_with_the_logs() {
        let root = scratch("logs");
        let logs = root.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        for name in ["play.log", "stacks.TXT", "larp-logs-1.zip", "frame.png"] {
            std::fs::write(logs.join(name), name).unwrap();
        }
        let kept = select_logs(collect_logs(&root, &root.join("bin")), 32, u64::MAX);
        let mut names: Vec<_> = kept.into_iter().map(|log| log.zip_name).collect();
        std::fs::remove_dir_all(&root).unwrap();
        names.sort();
        assert_eq!(names, ["logs/play.log", "logs/stacks.TXT"]);
    }

    /// The folder in use comes first, and one named twice is looked in once.
    #[test]
    fn the_pipelines_folder_in_use_is_looked_in_first() {
        let root = Path::new("root");
        assert_eq!(
            pipeline_dirs(Some(" elsewhere "), Some(Path::new("cache")), root),
            [PathBuf::from("elsewhere"), Path::new("cache").join("pipelines"), root.join("cache").join("pipelines")]
        );
        assert_eq!(
            pipeline_dirs(Some(""), Some(&root.join("cache")), root),
            [root.join("cache").join("pipelines")]
        );
        assert_eq!(pipeline_dirs(None, None, root), [root.join("cache").join("pipelines")]);
    }

    /// `static-samplers.txt` and the pipelines lists are taken from the
    /// first folder that has each, redacted like every text; the compiled
    /// pipelines beside them are not.
    #[test]
    fn the_notes_beside_the_pipelines_are_taken_and_nothing_else_there() {
        let root = scratch("notes");
        let (first, second) = (root.join("first"), root.join("second"));
        for dir in [&first, &second] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(second.join("static-samplers.txt"), "second").unwrap();
        // The mirror redactor replaces the whole profile root, so the note
        // carries the runner's own USERPROFILE and is taken as `<user>\x`.
        let userprofile = std::env::var("USERPROFILE").expect("USERPROFILE, which the redaction reads");
        std::fs::write(first.join("quad-pipelines.txt"), format!(r"{userprofile}\x")).unwrap();
        std::fs::write(second.join("quad-pipelines.txt"), "not this one").unwrap();
        std::fs::write(first.join("created-pipelines.bin"), [0u8; 8]).unwrap();
        let mut entries = Vec::new();
        add_pipeline_notes(&mut entries, &[first, second, root.join("missing")]);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            entries,
            [
                ("cache/pipelines/static-samplers.txt".to_owned(), b"second".to_vec()),
                ("cache/pipelines/quad-pipelines.txt".to_owned(), br"<user>\x".to_vec()),
            ]
        );
        assert!(PIPELINE_NOTES.contains(&"static-samplers.txt"));
    }
}

#[cfg(test)]
mod ziplogs_tests {
    use super::{
        CRC32_TABLE, LogFile, crc32, is_priority_log_name, profile_roots, sanitize_with,
        select_logs,
    };
    use std::path::PathBuf;
    use std::time::{Duration, UNIX_EPOCH};

    fn roots(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| (*p).to_owned()).collect()
    }

    fn log(zip_name: &str, mtime_secs: u64, len: u64) -> LogFile {
        LogFile {
            zip_name: zip_name.to_owned(),
            path: PathBuf::from(zip_name),
            mtime: UNIX_EPOCH + Duration::from_secs(mtime_secs),
            len,
            priority: is_priority_log_name(zip_name),
        }
    }

    fn names(kept: &[LogFile]) -> Vec<&str> {
        kept.iter().map(|l| l.zip_name.as_str()).collect()
    }

    /// USERPROFILE, HOME and the Wine and Unix homes are all roots, with
    /// trailing separators dropped and duplicates (same path in any case or
    /// separator) kept once.
    #[test]
    fn profile_roots_cover_the_profile_home_and_wine_homes() {
        // `/home/Jane` derived from the username is `/home/jane`, already there.
        assert_eq!(
            profile_roots(Some(r"C:\Users\Jane"), Some("/home/jane"), Some("Jane")),
            roots(&[
                r"C:\Users\Jane",
                "/home/jane",
                r"Z:\home\Jane",
            ])
        );
        // Trailing separators do not make a root a second one.
        assert_eq!(
            profile_roots(Some(r"C:\Users\Jane\"), Some(r"c:/users/jane"), Some("Jane")),
            roots(&[
                r"C:\Users\Jane",
                r"Z:\home\Jane",
                "/home/Jane",
            ])
        );
        // Without a username there are no derived homes.
        assert_eq!(profile_roots(Some("D:/me"), None, None), roots(&["D:/me"]));
        assert_eq!(profile_roots(None, None, Some("jane")), roots(&[r"Z:\home\jane", "/home/jane"]));
    }

    /// A profile root is matched case-insensitively, on any drive letter and
    /// with either separator, and replaced as a whole.
    #[test]
    fn a_custom_drive_profile_root_is_redacted() {
        let roots = roots(&[r"D:\Profiles\CaseUser"]);
        assert_eq!(
            sanitize_with(
                r"open d:/profiles/caseuser/Larp/bin and D:\PROFILES\CASEUSER\save",
                &roots,
                None
            ),
            r"open <user>/Larp/bin and <user>\save"
        );
    }

    /// `c:/Users/<User>` in mixed case, a Unix `/home/<user>`, and a Wine
    /// `Z:\home\<user>` are each redacted.
    #[test]
    fn mixed_case_and_foreign_home_roots_are_redacted() {
        assert_eq!(
            sanitize_with(
                "C:/Users/MixedCase/AppData/Local",
                &roots(&[r"c:\users\mixedcase"]),
                Some("MixedCase")
            ),
            "<user>/AppData/Local"
        );
        assert_eq!(
            sanitize_with("/home/jane/.local/share/larp", &roots(&["/home/jane"]), Some("jane")),
            "<user>/.local/share/larp"
        );
        assert_eq!(
            sanitize_with(r"Z:/home/JANE/AppData", &roots(&[r"z:\HOME\jane"]), Some("jane")),
            "<user>/AppData"
        );
    }

    /// A shorter root that is a prefix of the real path must not win: the
    /// longest root matching at a position is the one redacted.
    #[test]
    fn the_longest_profile_root_wins() {
        let roots = roots(&[r"C:\Users\jane", r"C:\Users\jane\AppData"]);
        assert_eq!(
            sanitize_with(r"C:\Users\jane\AppData\Local\Temp", &roots, Some("jane")),
            r"<user>\Local\Temp"
        );
    }

    /// A root that is only a name prefix (`...\jan` against `...\jane`) does
    /// not match, and a root repeated twice is redacted both times.
    #[test]
    fn roots_need_a_name_boundary_and_are_redacted_everywhere() {
        let roots = roots(&[r"C:\Users\jane"]);
        assert_eq!(sanitize_with(r"C:\Users\janex", &roots, None), r"C:\Users\janex");
        assert_eq!(
            sanitize_with(r"C:\Users\jane and c:/users/JANE", &roots, Some("jane")),
            r"<user> and <user>"
        );
    }

    /// A short or common username (`user`, `pc`, `admin`, `me`, `12`, or one
    /// character) is only redacted where it is a path component: prose keeps it.
    #[test]
    fn short_and_common_names_are_only_redacted_in_paths() {
        let none: Vec<String> = Vec::new();
        assert_eq!(sanitize_with("the user clicked the button", &none, Some("user")), "the user clicked the button");
        assert_eq!(sanitize_with(r"C:\games\user\save.dat", &none, Some("user")), r"C:\games\<user>\save.dat");
        assert_eq!(sanitize_with(r"user\file.txt", &none, Some("user")), r"<user>\file.txt");
        assert_eq!(sanitize_with("the pc crashed", &none, Some("pc")), "the pc crashed");
        assert_eq!(sanitize_with(r"D:\pc", &none, Some("pc")), r"D:\<user>");
        assert_eq!(sanitize_with(r"C:\admin\x", &none, Some("admin")), r"C:\<user>\x");
        assert_eq!(sanitize_with("call me later", &none, Some("me")), "call me later");
        assert_eq!(sanitize_with(r"\me\cfg", &none, Some("me")), r"\<user>\cfg");
        assert_eq!(sanitize_with("12 angry men", &none, Some("12")), "12 angry men");
        assert_eq!(sanitize_with(r"C:\12\save", &none, Some("12")), r"C:\<user>\save");
        // One-character names are never redacted bare, only as a path part.
        assert_eq!(sanitize_with("x marks the spot", &none, Some("x")), "x marks the spot");
        assert_eq!(sanitize_with(r"C:\x\file", &none, Some("x")), r"C:\<user>\file");
    }

    /// A long, uncommon username is redacted wherever it appears as a token,
    /// in any case; inside a longer word it is left alone.
    #[test]
    fn long_unique_names_are_redacted_bare_but_not_inside_words() {
        let none: Vec<String> = Vec::new();
        assert_eq!(sanitize_with("hi jayzachar!", &none, Some("jayzachar")), "hi <user>!");
        assert_eq!(
            sanitize_with("mail jayzachar@example.com", &none, Some("jayzachar")),
            "mail <user>@example.com"
        );
        assert_eq!(sanitize_with("JAYZACHAR logs", &none, Some("jayzachar")), "<user> logs");
        assert_eq!(sanitize_with("xjayzachary", &none, Some("jayzachar")), "xjayzachary");
        // No username known: no bare redaction.
        assert_eq!(sanitize_with("hi jayzachar!", &none, None), "hi jayzachar!");
    }

    /// Logs are kept newest first.
    #[test]
    fn logs_are_selected_newest_first() {
        let logs = vec![
            log("logs/a.log", 10, 1),
            log("logs/b.log", 30, 1),
            log("logs/c.log", 20, 1),
        ];
        assert_eq!(names(&select_logs(logs, 10, u64::MAX)), ["logs/b.log", "logs/c.log", "logs/a.log"]);
    }

    /// play.log and crashes.log are kept before everything else and are never
    /// dropped by the caps; the rest is dropped from the oldest when either
    /// cap is reached.
    #[test]
    fn play_and_crashes_are_kept_first_and_the_caps_drop_the_oldest() {
        let logs = vec![
            log("logs/old.log", 10, 60),
            log("logs/new.log", 30, 60),
            log("logs/mid.log", 20, 60),
        ];
        let kept = select_logs(logs, 10, 130);
        assert_eq!(names(&kept), ["logs/new.log", "logs/mid.log"]);

        let logs = vec![
            log("logs/old.log", 10, 60),
            log("logs/new.log", 30, 60),
            log("logs/mid.log", 20, 60),
        ];
        assert_eq!(names(&select_logs(logs, 2, u64::MAX)), ["logs/new.log", "logs/mid.log"]);

        let logs = vec![
            log("logs/other.log", 300, 100),
            log("logs/play.log", 200, 100),
            log("data/7952987A/crashes.log", 100, 100),
        ];
        let kept = select_logs(logs, 1, 50);
        assert_eq!(names(&kept), ["logs/play.log", "data/7952987A/crashes.log"]);
    }

    /// The standard CRC-32 known answers, from the table and from bytes.
    #[test]
    fn crc32_matches_the_standard_known_answers() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b"hello"), 0x3610_A686);
        assert_eq!(
            crc32(b"The quick brown fox jumps over the lazy dog"),
            0x414F_A339
        );
    }

    #[test]
    fn the_crc_table_holds_the_standard_reflected_polynomial_entries() {
        assert_eq!(CRC32_TABLE[0], 0);
        assert_eq!(CRC32_TABLE[1], 0x7707_3096);
        assert_eq!(CRC32_TABLE[2], 0xEE0E_612C);
        assert_eq!(CRC32_TABLE[255], 0x2D02_EF8D);
    }
}
