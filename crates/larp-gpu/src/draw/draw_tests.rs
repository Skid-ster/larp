//! Tests for Built's incremental owed aggregate: owed_clear empties it and
//! owed_note follows every entry edit (a walk's set, the work transition's
//! clear, a redundant set, clearing a non-owed entry), matching a naive
//! recompute from the entries after every step.

use super::*;

fn check(b: &Built) {
    assert!(b.owed_consistent(), "owed aggregate disagrees with entries");
    let naive = b.entries.iter().filter(|e| **e & OWED != 0).count() as u32;
    assert_eq!(b.owed, naive);
    assert_eq!(b.owing.iter().map(|w| w.count_ones()).sum::<u32>(), naive);
    for &e in &b.entries {
        if e & OWED != 0 {
            assert!(b.owes(e & crate::tablefill::INDEX));
        }
    }
}

#[test]
fn owed_bits_follow_every_entry_edit() {
    let mut b = Built::default();
    b.words.resize(130, 0);
    b.entries = vec![3, 70, 129];
    let slots: std::collections::BTreeSet<u32> =
        b.entries.iter().map(|e| e & crate::tablefill::INDEX).collect();
    assert_eq!(slots.len(), b.entries.len(), "entries must name distinct slots");

    b.owed_clear();
    assert_eq!(b.words.len(), 130);
    assert_eq!(b.owing.len(), 3);
    assert_eq!(b.owed, 0);
    assert!(b.owing.iter().all(|w| *w == 0));
    check(&b);

    // Set via a walk.
    let was = b.entries[0];
    b.entries[0] = walked(was, &Entry { word: 10, owed: true, lasts: Lasts::List, own: Own::View });
    b.owed_note(was, b.entries[0]);
    check(&b);

    // Redundant set: walked again, still owed, no double count.
    let was = b.entries[0];
    b.entries[0] = walked(was, &Entry { word: 11, owed: true, lasts: Lasts::Counts, own: Own::View });
    b.owed_note(was, b.entries[0]);
    check(&b);

    // Clear via the work transition.
    let was = b.entries[0];
    b.entries[0] = was & !(OWED | 3 << LASTS_SHIFT) | (Lasts::Opening as u32) << LASTS_SHIFT;
    b.owed_note(was, b.entries[0]);
    check(&b);

    // Clearing a non-owed entry is a no-op.
    let was = b.entries[0];
    b.entries[0] = was & !(OWED | 3 << LASTS_SHIFT) | (Lasts::Counts as u32) << LASTS_SHIFT;
    b.owed_note(was, b.entries[0]);
    check(&b);

    // Set via a counts-style |= OWED, then clear it.
    let was = b.entries[1];
    b.entries[1] |= OWED;
    b.owed_note(was, b.entries[1]);
    check(&b);

    let was = b.entries[1];
    b.entries[1] = was & !OWED;
    b.owed_note(was, b.entries[1]);
    check(&b);
}
