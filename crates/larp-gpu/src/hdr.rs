//! HDR10 presentation (`LARP_HDR=1`): queries the host display's HDR luminance
//! via `IDXGIOutput6::GetDesc1` for `XDisplayTryEnableHdrMode` and configures
//! the swap chain color space (`DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020`).
//!
//! Ported from Darner (`host/hdr.rs`, GPL-3.0-or-later).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
    DXGI_FORMAT, DXGI_FORMAT_R10G10B10A2_UNORM,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_OUTPUT_DESC1, IDXGIFactory1, IDXGIOutput6, IDXGISwapChain3,
};
use windows::core::Interface;

static HDR_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Whether HDR10 output was opted in via `LARP_HDR=1`.
pub fn hdr_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_HDR").is_ok_and(|v| asked_on(&v))
            || std::env::var("DARNER_HDR").is_ok_and(|v| asked_on(&v))
    })
}

/// Whether a `LARP_HDR` value asks for HDR10: `1`, the spaces around it
/// left out (a cmd line's `set LARP_HDR=1 && ...` leaves `1 `, which kept
/// HDR off with nothing said), as `LARP_HDR_PAPER_WHITE` is read.
fn asked_on(value: &str) -> bool {
    value.trim() == "1"
}

#[cfg(test)]
mod tests {
    use super::{
        HDR_ASKED, MAX_NITS_RANGE, PAPER_WHITE_RANGE, ask_hdr, asked_bits, asked_nits, asked_on, env_max_nits, env_paper_white,
        hdr_wanted, nits_wanted,
    };
    use std::sync::atomic::Ordering;

    #[test]
    fn the_settings_row_has_the_last_word_on_hdr_and_nothing_asked_leaves_the_variable() {
        assert!(!hdr_wanted(0, false), "off by default");
        assert!(hdr_wanted(0, true));
        assert!(!hdr_wanted(1, true));
        assert!(hdr_wanted(2, false));
    }

    #[test]
    fn on_off_paper_white_and_peak_are_decided_the_same_way() {
        // What the settings ask goes first for each (they hand over the
        // variable's value where one is set), the variable read here last.
        assert_eq!(nits_wanted(Some(203.0), Some(150.0)), Some(203.0));
        assert_eq!(nits_wanted(None, Some(150.0)), Some(150.0));
        assert_eq!(nits_wanted(None, None), None);
        for (asked, env) in [(Some(true), false), (Some(false), true), (None, true), (None, false)] {
            let code = match asked {
                None => 0,
                Some(false) => 1,
                Some(true) => 2,
            };
            let nits = nits_wanted(asked.map(|on| if on { 1.0 } else { 0.0 }), Some(if env { 1.0 } else { 0.0 }));
            assert_eq!(hdr_wanted(code, env), nits == Some(1.0), "asked {asked:?}, variable {env}");
        }
    }

    #[test]
    fn the_peak_variable_is_a_number_within_its_range_or_nothing() {
        assert_eq!(env_max_nits(None), None);
        assert_eq!(env_max_nits(Some("bright")), None);
        assert_eq!(env_max_nits(Some("NaN")), None);
        assert_eq!(env_max_nits(Some(" 1450 ")), Some(1450.0));
        assert_eq!(env_max_nits(Some("50")), Some(200.0));
        assert_eq!(env_max_nits(Some("99999")), Some(10_000.0));
    }

    #[test]
    fn the_hdr_row_is_kept_as_asked_for_the_one_read_at_the_titles_question() {
        // `larp_hle::settings::load` asks before a title thread runs; the
        // title's question (`display_info`) reads this once.
        ask_hdr(Some(true));
        assert_eq!(HDR_ASKED.load(Ordering::Relaxed), 2);
        ask_hdr(Some(false));
        assert_eq!(HDR_ASKED.load(Ordering::Relaxed), 1);
        ask_hdr(None);
        assert_eq!(HDR_ASKED.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_value_asked_for_is_kept_within_its_range_and_none_is_none() {
        assert_eq!(asked_nits(asked_bits(None, PAPER_WHITE_RANGE)), None);
        assert_eq!(asked_nits(asked_bits(Some(f32::NAN), PAPER_WHITE_RANGE)), None);
        assert_eq!(asked_nits(asked_bits(Some(203.0), PAPER_WHITE_RANGE)), Some(203.0));
        assert_eq!(asked_nits(asked_bits(Some(20.0), PAPER_WHITE_RANGE)), Some(80.0));
        assert_eq!(asked_nits(asked_bits(Some(900.0), PAPER_WHITE_RANGE)), Some(500.0));
        assert_eq!(asked_nits(asked_bits(Some(1500.0), MAX_NITS_RANGE)), Some(1500.0));
        assert_eq!(asked_nits(asked_bits(Some(50.0), MAX_NITS_RANGE)), Some(200.0));
        assert_eq!(asked_nits(asked_bits(Some(1e9), MAX_NITS_RANGE)), Some(10_000.0));
    }

    #[test]
    fn the_paper_white_is_150_unless_the_variable_says_a_number() {
        assert_eq!(env_paper_white(None), 150.0);
        assert_eq!(env_paper_white(Some("abc")), 150.0);
        assert_eq!(env_paper_white(Some("NaN")), 150.0);
        assert_eq!(env_paper_white(Some(" 203 ")), 203.0);
        assert_eq!(env_paper_white(Some("50")), 80.0);
        assert_eq!(env_paper_white(Some("2000")), 500.0);
    }


    #[test]
    fn hdr_is_asked_for_by_1_with_spaces_around_it() {
        // `set LARP_HDR=1 && larp.exe ...` in cmd leaves `1 `.
        for v in ["1", "1 ", " 1", "\t1\r\n"] {
            assert!(asked_on(v), "{v:?} asks for HDR");
        }
        for v in ["", "0", " 0 ", "10", "on"] {
            assert!(!asked_on(v), "{v:?} does not");
        }
    }
}

/// Whether the swap chain is currently presenting in HDR10 (PQ / BT.2020).
pub fn hdr_active() -> bool {
    HDR_ACTIVE.load(Ordering::Relaxed)
}

/// SDR UI paper white brightness in nits on an HDR10 output (`LARP_HDR_PAPER_WHITE`, 80..=500, default 150).
pub fn paper_white() -> f32 {
    static NITS: OnceLock<f32> = OnceLock::new();
    *NITS.get_or_init(|| {
        std::env::var("LARP_HDR_PAPER_WHITE")
            .or_else(|_| std::env::var("DARNER_HDR_PAPER_WHITE"))
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(150.0)
            .clamp(80.0, 500.0)
    })
}

fn output_desc() -> Option<DXGI_OUTPUT_DESC1> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let adapter = factory.EnumAdapters1(0).ok()?;
        let output = adapter.EnumOutputs(0).ok()?;
        let output6: IDXGIOutput6 = output.cast().ok()?;
        output6.GetDesc1().ok()
    }
}

/// Host display HDR luminance `[min, max, max_full_frame]` in nits when
/// `LARP_HDR=1` and the Windows display is in HDR mode.
pub fn display_info() -> Option<[f32; 3]> {
    static INFO: OnceLock<Option<[f32; 3]>> = OnceLock::new();
    *INFO.get_or_init(|| {
        if !hdr_enabled() {
            return None;
        }
        let Some(d) = output_desc() else {
            tracing::warn!("HDR: could not query DXGI output; falling back to SDR");
            return None;
        };
        tracing::info!(
            color_space = d.ColorSpace.0,
            min_nits = d.MinLuminance,
            max_nits = d.MaxLuminance,
            max_full_nits = d.MaxFullFrameLuminance,
            "HDR display output queried via DXGI"
        );
        if d.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
            tracing::warn!(
                color_space = d.ColorSpace.0,
                "HDR: Windows display is not in HDR mode; falling back to SDR"
            );
            return None;
        }
        let override_max = std::env::var("LARP_HDR_MAX_NITS")
            .or_else(|_| std::env::var("DARNER_HDR_MAX_NITS"))
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .map(|n| n.clamp(200.0, 10_000.0));
        let min = if d.MinLuminance > 0.0 && d.MinLuminance.is_finite() {
            d.MinLuminance
        } else {
            0.001
        };
        let mut max = if d.MaxLuminance > 100.0 && d.MaxLuminance.is_finite() {
            d.MaxLuminance
        } else {
            1000.0
        };
        let mut max_full = if d.MaxFullFrameLuminance > 100.0 && d.MaxFullFrameLuminance.is_finite() {
            d.MaxFullFrameLuminance
        } else {
            max
        };
        if let Some(m) = override_max {
            max = m;
            max_full = max_full.min(m);
        }
        Some([min, max, max_full])
    })
}

/// Configures the swap chain color space for HDR10 when `LARP_HDR=1` is active
/// and the back buffer is 10-bit (`DXGI_FORMAT_R10G10B10A2_UNORM`).
pub(crate) fn apply_swap_chain(swap_chain: &IDXGISwapChain3, format: DXGI_FORMAT) {
    let want_hdr = display_info().is_some() && format == DXGI_FORMAT_R10G10B10A2_UNORM;
    let cs = if want_hdr {
        DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
    } else {
        DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
    };
    let ok = unsafe { swap_chain.SetColorSpace1(cs) }.is_ok();
    HDR_ACTIVE.store(want_hdr && ok, Ordering::Relaxed);
    if want_hdr {
        if ok {
            tracing::info!("swap chain: HDR10 (DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020) active");
        } else {
            tracing::warn!("swap chain: SetColorSpace1(HDR10) failed; presenting SDR");
        }
    }
}
