//! The guest-memory position probe (`LARP_POS_PROBE`): once a second, three
//! consecutive `f32` (a position) at each listed title address, logged as
//! `POS t=<age_s> <addr>=<x>,<y>,<z> ...`, for finding the vehicle / player
//! transform offset by a live scan.
//!
//! `LARP_POS_PROBE` is a comma-separated list of hex addresses
//! (`0x14A2B3C0,0x1C4D5E60`; the `0x` is optional). Unset or empty: nothing
//! runs - no thread and no line. Set: one thread, named `larp-pos-probe`,
//! which reads each address through [`crate::host::read_title`], the
//! kernel-checked read the heap feed and the write-combined heap's check
//! use for title memory: an address that is not mapped logs `?` and never
//! faults the process.
//!
//! [`start`] runs from `host::tick` (the first frame begun or submission),
//! once: a CRT initializer would need its object to be linked and kept,
//! which an unreferenced module's is not (a static in `.CRT$XCU` was
//! dropped in a test link of the same toolchain), while `tick` is already
//! on the path every run takes and needs one call.

use std::time::{Duration, Instant};

/// The environment variable.
const VAR: &str = "LARP_POS_PROBE";
/// Between samples.
const EVERY: Duration = Duration::from_secs(1);

/// Starts the probe, once: the first call reads the environment and, when it
/// lists addresses, starts the thread; later calls do nothing.
pub(crate) fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // The one read when off; then nothing at all.
        let Some(value) = std::env::var_os(VAR) else {
            return;
        };
        let value = value.to_string_lossy().into_owned();
        match parse(Some(&value)) {
            Ok(addrs) if addrs.is_empty() => {}
            Ok(addrs) => {
                let thread = std::thread::Builder::new()
                    .name("larp-pos-probe".into())
                    .spawn(move || sample(addrs));
                if let Err(e) = thread {
                    tracing::warn!(error = %e, "position probe: thread not started");
                }
            }
            Err(error) => {
                tracing::warn!(%error, "position probe: LARP_POS_PROBE not read; nothing sampled");
            }
        }
    });
}

/// The probe thread: a line a second, forever.
fn sample(addrs: Vec<usize>) {
    let start = Instant::now();
    loop {
        std::thread::sleep(EVERY);
        tracing::info!("{}", line(start.elapsed(), &addrs));
    }
}

/// The addresses `LARP_POS_PROBE` lists: empty when unset or empty; an error
/// naming the entry that is not a hex address.
fn parse(value: Option<&str>) -> Result<Vec<usize>, String> {
    let Some(list) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(Vec::new());
    };
    let mut addrs = Vec::new();
    for (i, entry) in list.split(',').enumerate() {
        let entry = entry.trim();
        let hex = entry
            .strip_prefix("0x")
            .or_else(|| entry.strip_prefix("0X"))
            .unwrap_or(entry);
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("entry {} ({entry:?}) is not a hex address", i + 1));
        }
        match usize::from_str_radix(hex, 16) {
            Ok(at) => addrs.push(at),
            Err(e) => return Err(format!("entry {} ({entry:?}): {e}", i + 1)),
        }
    }
    Ok(addrs)
}

/// Three consecutive little-endian `f32` at title address `at`: a position,
/// at whatever offset of a transform it lies. `None` if a page of the 12
/// bytes is not readable.
fn position(at: usize) -> Option<[f32; 3]> {
    let mut bytes = [0u8; 12];
    if !crate::host::read_title(at as *const u8, &mut bytes) {
        return None;
    }
    let f = |i: usize| f32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    Some([f(0), f(4), f(8)])
}

/// One `POS` line: the age in seconds and, per address, the position there
/// (or `?` if it cannot be read).
fn line(age: Duration, addrs: &[usize]) -> String {
    let mut line = format!("POS t={:.1}", age.as_secs_f64());
    for &at in addrs {
        match position(at) {
            Some([x, y, z]) => line.push_str(&format!(" 0x{at:08X}={x},{y},{z}")),
            None => line.push_str(&format!(" 0x{at:08X}=?")),
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::{line, parse, position};
    use std::time::Duration;

    #[test]
    fn a_hex_list_is_read_with_or_without_0x() {
        assert_eq!(
            parse(Some("0x14A2B3C0, 0x1C4D5E60")),
            Ok(vec![0x14A2_B3C0, 0x1C4D_5E60])
        );
        assert_eq!(
            parse(Some("14a2b3c0,1C4D5E60\r\n")),
            Ok(vec![0x14A2_B3C0, 0x1C4D_5E60])
        );
        assert_eq!(parse(Some(" 0X10 ")), Ok(vec![0x10]));
    }

    #[test]
    fn a_garbage_entry_is_an_error_naming_it() {
        let error = parse(Some("0x14A2B3C0,not_hex")).unwrap_err();
        assert!(error.contains("not_hex"), "{error}");
        assert!(parse(Some("0x")).is_err());
        assert!(parse(Some("0x1,,0x2")).is_err());
        assert!(parse(Some("0x1,0x10000000000000000")).is_err());
    }

    #[test]
    fn unset_or_empty_is_disabled() {
        assert_eq!(parse(None), Ok(Vec::new()));
        assert_eq!(parse(Some("")), Ok(Vec::new()));
        assert_eq!(parse(Some(" \t\r\n")), Ok(Vec::new()));
    }

    #[test]
    fn a_position_is_three_f32_read_from_title_memory() {
        let at = [1.5f32, -2.0, 3.25];
        assert_eq!(position(at.as_ptr() as usize), Some(at));
        // Not mapped: unreadable, not a fault of the process.
        assert_eq!(position(1), None);
    }

    #[test]
    fn a_line_names_each_address_and_marks_what_cannot_be_read() {
        let at = [1.0f32, 2.0, 3.0];
        let addr = at.as_ptr() as usize;
        let line = line(Duration::from_millis(1500), &[addr, 1]);
        assert!(line.starts_with("POS t=1.5 "), "{line}");
        assert!(line.contains(&format!("0x{addr:08X}=1,2,3")), "{line}");
        assert!(line.contains("0x00000001=?"), "{line}");
    }
}
