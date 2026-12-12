//! The title's first-person view, which no control of its reaches
//! (`larp_game::hooks::FirstPerson`): the settings' `first_person`, its
//! row of the menu, or F7.
//!
//! The title's own test for that view is true when its view mode is 2; its
//! camera selector then picks the first-person camera. While the option is
//! on, the mode is kept at 2 from the selector's entry ([`selecting`]),
//! which runs on the title's camera thread; switched off, the value found
//! there is put back. A short black cut, as when the title changes view.
//! The hook: `apps/larp` `hooks.rs` `first_person`.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const FIRST_PERSON: u32 = 2;

static ON: AtomicBool = AtomicBool::new(false);
/// The mode is ours, and what the title's was.
static HELD: AtomicBool = AtomicBool::new(false);
static SAVED: AtomicU32 = AtomicU32::new(0);

/// The option's value (`crate::settings`).
pub fn set(on: bool) {
    ON.store(on, Ordering::Release);
}

pub fn on() -> bool {
    ON.load(Ordering::Acquire)
}

/// At the entry of the title's camera selector: the view mode at `mode`
/// is made first person while the option is on, and the title's own again
/// once it is off.
///
/// # Safety
/// `mode` is the title's view mode, readable and writable, on the thread
/// that selects the camera.
pub unsafe fn selecting(mode: *mut u32) {
    // SAFETY: the caller's view mode.
    let now = unsafe { mode.read_unaligned() };
    if on() {
        if now != FIRST_PERSON {
            if !HELD.swap(true, Ordering::Relaxed) {
                SAVED.store(now, Ordering::Relaxed);
            }
            // SAFETY: as above.
            unsafe { mode.write_unaligned(FIRST_PERSON) };
        }
    } else if HELD.swap(false, Ordering::Relaxed) {
        // SAFETY: as above.
        unsafe { mode.write_unaligned(SAVED.load(Ordering::Relaxed)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_LAYOUT: ViewStateLayout = ViewStateLayout {
        suppress_owner_at: 0x30,
        suppress_flag_ptr_at: 0x38,
        mode_at: 0x98,
        override_target_at: 0xA8,
        suppress_frame_at: 0xD3,
        suspended_fp_at: 0xD4,
        override_active_at: 0xD6,
        pref_tp_at: 0xD8,
        ped_forbids_fp_at: 0xDE,
        user_toggled_at: 0xDF,
        use_pref_dist_at: 0xE8,
        director_override_at: 0xE9,
    };

    unsafe fn mock_set_view_mode(vs: *mut u8, mode: u32) {
        // SAFETY: test-owned 0x100-byte buffer.
        unsafe { vs.add(0x98).cast::<u32>().write_unaligned(mode) };
    }

    unsafe fn mock_get_pref_dist(vs: *mut u8) -> u32 {
        // SAFETY: test-owned 0x100-byte buffer.
        unsafe { vs.add(0xBC).cast::<u32>().read_unaligned() }
    }

    unsafe fn mock_apply_dist_mode(vs: *mut u8, dist: u32, _fallback: u32) {
        // SAFETY: test-owned 0x100-byte buffer; records applied 3P distance at +0xAC.
        unsafe { vs.add(0xAC).cast::<u32>().write_unaligned(dist) };
    }

    static MOCK_GAMEPLAY_DOM: AtomicBool = AtomicBool::new(true);
    static MOCK_NATIVE_FP_PRESSED: AtomicBool = AtomicBool::new(false);

    unsafe fn mock_update_presets(_vs: *mut u8) {}

    fn mock_is_gameplay_dominant() -> bool {
        MOCK_GAMEPLAY_DOM.load(Ordering::Relaxed)
    }

    fn mock_native_fp_pressed() -> bool {
        MOCK_NATIVE_FP_PRESSED.load(Ordering::Relaxed)
    }

    const MOCK_OPS: ViewStateOps = ViewStateOps {
        set_view_mode: mock_set_view_mode,
        get_pref_dist: mock_get_pref_dist,
        apply_dist_mode: mock_apply_dist_mode,
        update_presets: mock_update_presets,
        is_gameplay_dominant: mock_is_gameplay_dominant,
        native_fp_pressed: mock_native_fp_pressed,
    };

    fn make_vs() -> Vec<u8> {
        let mut buf = vec![0u8; 0x100];
        buf[0xA8..0xAC].copy_from_slice(&(-1i32).to_le_bytes());
        buf[0xBC..0xC0].copy_from_slice(&DEFAULT_TP_DIST.to_le_bytes());
        buf[0xD8] = 1;
        buf[0xE8] = 1;
        buf
    }

    fn rd32(buf: &[u8], off: usize) -> u32 {
        u32::from_le_bytes(buf[off..off + 4].try_into().unwrap())
    }

    fn wr32(buf: &mut [u8], off: usize, v: u32) {
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn wr64(buf: &mut [u8], off: usize, v: u64) {
        buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }

    #[test]
    fn native_view_state_toggle_handles_suppressions_prompt_sync_and_exit() {
        let mut vs = make_vs();
        let ext_flag = AtomicU8::new(1);
        set(false);
        APPLIED.store(false, Ordering::Relaxed);
        MOCK_NATIVE_FP_PRESSED.store(false, Ordering::Relaxed);
        MOCK_GAMEPLAY_DOM.store(true, Ordering::Relaxed);

        // Off at boot: view_state untouched.
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);
        assert_eq!(vs[0xD8], 1);
        assert_eq!(take_native_sync(), None);

        // Refused native 1P prompt (ped_forbids_fp, suppress_frame, override_to_3p, director_override)
        // does not flip option state or emit a menu sync.
        MOCK_NATIVE_FP_PRESSED.store(true, Ordering::Relaxed);
        for (off, val) in [(0xDE, 1u8), (0xD3, 1u8), (0xE9, 1u8)] {
            vs[off] = val;
            unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
            assert!(!on());
            assert_eq!(take_native_sync(), None);
            vs[off] = 0;
        }
        vs[0xD6] = 1;
        wr32(&mut vs, 0xA8, THIRD_PERSON);
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert!(!on());
        assert_eq!(take_native_sync(), None);
        vs[0xD6] = 0;
        wr32(&mut vs, 0xA8, (-1i32) as u32);

        // Allowed native 1P prompt syncs ON/APPLIED and queues menu sync for both enter and exit.
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert!(on());
        assert!(APPLIED.load(Ordering::Relaxed));
        assert_eq!(take_native_sync(), Some(true));
        wr32(&mut vs, 0x98, FIRST_PERSON);
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert!(!on());
        assert!(!APPLIED.load(Ordering::Relaxed));
        assert_eq!(take_native_sync(), Some(false));
        wr32(&mut vs, 0x98, THIRD_PERSON);
        MOCK_NATIVE_FP_PRESSED.store(false, Ordering::Relaxed);

        // Boot cinematic (non-gameplay director) and ext_suppress defer 1P entry.
        MOCK_GAMEPLAY_DOM.store(false, Ordering::Relaxed);
        set(true);
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);
        MOCK_GAMEPLAY_DOM.store(true, Ordering::Relaxed);
        wr64(&mut vs, 0x30, 0x1_0000);
        wr64(&mut vs, 0x38, ext_flag.as_ptr() as u64);
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);
        ext_flag.store(0, Ordering::Relaxed);

        // Gameplay camera takes over with no suppressions: enters 1P.
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert_eq!(rd32(&vs, 0x98), FIRST_PERSON);
        assert_eq!(vs[0xD8], 0);
        assert_eq!(vs[0xDF], 1);

        // Character swap sets suspended_fp and drops to 3P: we do not fight it.
        vs[0xDF] = 0;
        wr32(&mut vs, 0x98, THIRD_PERSON);
        vs[0xD4] = 1;
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);
        assert_eq!(vs[0xDF], 0);

        // Wardrobe / save load resets to 3P with suspended_fp cleared: re-enters 1P.
        vs[0xD4] = 0;
        vs[0xD8] = 1;
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert_eq!(rd32(&vs, 0x98), FIRST_PERSON);
        assert_eq!(vs[0xD8], 0);

        // Turning off while non-gameplay director or director_override is active defers exit.
        set(false);
        MOCK_GAMEPLAY_DOM.store(false, Ordering::Relaxed);
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert_eq!(rd32(&vs, 0x98), FIRST_PERSON);
        assert!(APPLIED.load(Ordering::Relaxed));
        MOCK_GAMEPLAY_DOM.store(true, Ordering::Relaxed);
        vs[0xE9] = 1;
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert_eq!(rd32(&vs, 0x98), FIRST_PERSON);
        vs[0xE9] = 0;

        // With `pref_dist == 0`, exiting falls back to `DEFAULT_TP_DIST`.
        wr32(&mut vs, 0xBC, 0);
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);
        assert_eq!(rd32(&vs, 0xAC), DEFAULT_TP_DIST);
        assert_eq!(vs[0xD8], 1);
        assert!(!APPLIED.load(Ordering::Relaxed));

        // With `use_pref_dist == 0`, exiting skips `apply_dist_mode`.
        set(true);
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert_eq!(rd32(&vs, 0x98), FIRST_PERSON);
        wr32(&mut vs, 0xAC, 99);
        vs[0xE8] = 0;
        set(false);
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);
        assert_eq!(rd32(&vs, 0xAC), 99);
    }

    #[test]
    fn suppresses_1p_camera_blink_only_when_already_in_first_person() {
        const BLINK: u32 = 0xB3BB_5C45;
        // Settled in 1P on gameplay director: redundant phone / handheld transition blink is suppressed.
        assert!(should_suppress_cam_blink(FP_BLINK_LAYER, BLINK, BLINK, true, true, false, false));
        // Third-person phone open/close keeps its blink.
        assert!(!should_suppress_cam_blink(FP_BLINK_LAYER, BLINK, BLINK, true, false, false, false));
        // Active 3P <-> 1P switch frame keeps its blink.
        assert!(!should_suppress_cam_blink(FP_BLINK_LAYER, BLINK, BLINK, true, true, true, false));
        assert!(!should_suppress_cam_blink(FP_BLINK_LAYER, BLINK, BLINK, true, true, false, true));
        // Non-gameplay camera director (cutscene/wardrobe) is left alone.
        assert!(!should_suppress_cam_blink(FP_BLINK_LAYER, BLINK, BLINK, false, true, false, false));
        // Unrelated PostFX hash or layer is left alone.
        assert!(!should_suppress_cam_blink(FP_BLINK_LAYER, 0x1234_5678, BLINK, true, true, false, false));
        assert!(!should_suppress_cam_blink(0x0C, BLINK, BLINK, true, true, false, false));
        assert!(!should_suppress_cam_blink(FP_BLINK_LAYER, 0, 0, true, true, false, false));
    }

    #[test]
    fn native_fp_prompt_injection_guards_pointers_and_avoids_duplicate_hash() {
        const VALID_PTR: u64 = 0x1000_0000;
        const CAM_CYCLE_HASH: u32 = 0xB363_75C2;

        // Hooked 3P camera-cycle call injects the native 1P prompt once before proceeding with 0xb36375c2.
        assert!(should_inject_native_fp_prompt(VALID_PTR, CAM_CYCLE_HASH, VALID_PTR));
        // Already registering the native 1P prompt hash skips injection to prevent duplication.
        assert!(!should_inject_native_fp_prompt(VALID_PTR, NATIVE_FP_PROMPT_HASH, VALID_PTR));
        // Invalid manager or context pointers skip injection.
        assert!(!should_inject_native_fp_prompt(0, CAM_CYCLE_HASH, VALID_PTR));
        assert!(!should_inject_native_fp_prompt(VALID_PTR, CAM_CYCLE_HASH, 0));
    }
}
