//! Bind-end coalescing of the list constants copy window: one bind's copies
//! pay one transition in and one flip out, however the bind leaves.

use super::{ConstantsState, ConstantsWindow};

#[test]
fn one_bind_transitions_once_and_flips_once() {
    let mut window = ConstantsWindow::new();
    // First copy of a bind: no transition in (the buffer starts in COMMON),
    // but the UAV barrier is owed.
    assert_eq!(window.before_copy(), (false, true));
    window.copied();
    // Same-bind copies: already in COPY_DEST, and the UAV was paid.
    assert_eq!(window.before_copy(), (false, false));
    window.copied();
    assert_eq!(window.before_copy(), (false, false));
    window.copied();
    // Bind end flips COPY_DEST back to a read state exactly once.
    assert!(window.bind_end());
    assert!(!window.bind_end());
    // Next bind: transition back in, and the UAV is owed again.
    assert_eq!(window.before_copy(), (true, true));
    window.copied();
    assert!(window.bind_end());
}

#[test]
fn a_dropped_bind_leaves_no_copy_window() {
    let mut window = ConstantsWindow::new();
    assert_eq!(window.before_copy(), (false, true));
    window.copied();
    // A bind that leaves by an early `false` still drops its guard, which
    // calls bind_end: the buffer is readable again, never left in COPY_DEST
    // for a following draw to read.
    assert!(window.bind_end());
    assert_eq!(window.state, ConstantsState::Readable);
    assert!(!window.bind_end());
    assert_eq!(window.before_copy(), (true, true));
}

#[test]
fn unknown_source_work_rearms_the_uav() {
    let mut window = ConstantsWindow::new();
    assert_eq!(window.before_copy(), (false, true));
    window.copied();
    // Work that may have written the copy's source (memory_ready's tail)
    // re-arms the UAV, without a transition: still in COPY_DEST.
    window.maybe_wrote_source();
    assert_eq!(window.state, ConstantsState::CopyDest);
    assert_eq!(window.before_copy(), (false, true));
    window.copied();
    assert_eq!(window.before_copy(), (false, false));
}
