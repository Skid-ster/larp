//! `larp tdr`: Windows' GPU timeout (`TdrDelay`, `TdrDdiDelay`) for slow frames.
//!
//! RED-first staging stubs: `check_delay`, `raises` and `partly` below are
//! intentionally wrong/no-op so the upstream tests fail on assertions;
//! `command` is a no-op and never touches the registry.

use larp_gpu::tdr::DEFAULT_DDI_DELAY;

/// The values `--delay` accepts, seconds. Below 5 would leave driver calls
/// less room than Windows' own `TdrDdiDelay` default.
pub const DELAYS: std::ops::RangeInclusive<u32> = DEFAULT_DDI_DELAY..=60;

// STUB (red-first): returns every delay, including invalid ones.
pub fn check_delay(delay: u32) -> anyhow::Result<u32> {
    Ok(delay)
}

// STUB (red-first): never raises anything.
pub fn raises(_delay: u32, _now_delay: Option<u32>, _now_ddi: Option<u32>) -> [Option<u32>; 2] {
    [None, None]
}

// STUB (red-first): drops the "already changed" context.
fn partly(error: anyhow::Error, _done: &[&str], _what: &str) -> anyhow::Error {
    error
}

/// The `larp tdr` command. STUB (red-first): no-op.
pub fn command(_delay: Option<u32>, _reset: bool) -> anyhow::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_below_windows_ddi_default_or_above_60_are_refused() {
        assert_eq!(check_delay(5).unwrap(), 5);
        assert_eq!(check_delay(10).unwrap(), 10);
        assert_eq!(check_delay(60).unwrap(), 60);
        for bad in [0, 2, 3, 4, 61] {
            assert!(check_delay(bad).is_err(), "--delay {bad}");
        }
    }

    #[test]
    fn unset_values_are_raised_from_windows_defaults() {
        assert_eq!(raises(10, None, None), [Some(10), Some(10)]);
    }

    #[test]
    fn a_higher_value_is_never_lowered() {
        // #4990 review: TdrDdiDelay=60 with TdrDelay unset keeps its 60.
        assert_eq!(raises(10, None, Some(60)), [Some(10), None]);
        assert_eq!(raises(10, Some(30), None), [None, Some(10)]);
        assert_eq!(raises(10, Some(10), Some(10)), [None, None]);
    }

    #[test]
    fn tdr_ddi_delay_never_goes_below_windows_default() {
        // --delay 5 raises TdrDelay but leaves an unset TdrDdiDelay at 5 s.
        assert_eq!(raises(5, None, None), [Some(5), None]);
        assert_eq!(raises(5, None, Some(3)), [Some(5), Some(5)]);
    }

    #[test]
    fn a_failure_after_a_change_names_what_already_changed() {
        let first = partly(anyhow::anyhow!("TdrDelay: refused"), &[], "set");
        assert_eq!(format!("{first:#}"), "TdrDelay: refused");
        let second = partly(anyhow::anyhow!("TdrDdiDelay: refused"), &["TdrDelay"], "set");
        let said = format!("{second:#}");
        assert!(said.contains("TdrDelay was already set"), "{said}");
        assert!(said.contains("TdrDdiDelay: refused"), "{said}");
    }
}
