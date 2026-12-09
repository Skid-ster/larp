//! The submit path's zones in the profiler (builds that are its client,
//! `larp_tracy::ON`; nothing otherwise): the title's queue calls and
//! present, the frame event wait, the layer's places around a submission
//! ([`enter`]), the stages of a submission one after another inside it
//! ([`submission`], [`to`]), and the waits and host calls inside those
//! ([`within`], [`host`]).
//!
//! A place entered is a zone until its guard goes; a stage is a zone from
//! its [`to`] until the next one or the end of the place it is in. A place
//! entered inside a stage is a zone inside the stage's, its own stages end
//! with it, and the stage goes on after it: zones end in the order they
//! began.
//! A reader of the trace finds the frames by "the title's present".

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;
use larp_tracy::Zone;

/// A place or stage that has a zone.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum Place {
    // `Host::submit`, stage by stage.
    /// Waiting for the submission lock.
    Lock,
    /// `plan_card_order`.
    Plan,
    /// `late_blocked` and the settle or wait it asks for.
    Blocked,
    /// The sweep, with the settle made for it.
    Sweep,
    /// `make_waiting`, `shadow::preparing`.
    Begin,
    /// The one write-watch asking, its rechecks and the settles they ask for.
    AskOnce,
    /// `run_deferred` of each list (with its planned fills' wait).
    Steps,
    /// `prelude` of each list.
    Preludes,
    /// `Batch::flush`.
    Flush,
    /// `ask_once_end`, `take_snapshots`, the settle for card results.
    Snapshots,
    PiecesSend,
    TextureSend,
    SmallSend,
    CardBefore,
    /// The host's `ExecuteCommandLists` of the lists, its `Signal`, the
    /// card clock's signal.
    Execute,
    /// After the send: the ranges the flight declares, until the return.
    After,
    /// A submission that is waited for: from its execute to the return.
    Sync,
    // Outside `Host::submit`.
    /// The title's `ExecuteCommandLists`, outside what is below.
    Queue,
    /// `execute_late` around its submission: joining the line of flights.
    Join,
    /// `execute_late` after the join: the settle or wait it asks for
    /// (fewer than 256 lists in the air; bottom-of-pipe writes).
    Most,
    /// `land`: landed flights' lists reset and kept.
    Land,
    /// `queue::release_held`, outside the submissions it makes.
    Release,
    /// The title's present, outside the above.
    Present,
    /// The title's queue `Signal`.
    Signal,
    /// The title's queue `Wait`.
    Wait,
    /// The frame event wait (`frame::wait`, sleeping to the tick).
    FrameWait,
}

/// How many [`Place`]s there are.
const PLACES: usize = Place::FrameWait as usize + 1;

/// Microseconds timed in each place since the last report.
static PLACE_US: [AtomicU64; PLACES] = [const { AtomicU64::new(0) }; PLACES];
/// Stretches timed in each place since the last report.
static PLACE_STRETCHES: [AtomicU64; PLACES] = [const { AtomicU64::new(0) }; PLACES];

/// Each [`Place`]'s name in [`places_text`], in enum order.
const NAMES: [&str; PLACES] = [
    "lock",
    "plan",
    "blocked",
    "sweep",
    "begin",
    "ask once",
    "steps",
    "preludes",
    "flush",
    "snapshots",
    "pieces send",
    "texture send",
    "small send",
    "card before",
    "execute",
    "after",
    "sync",
    "queue",
    "join",
    "most",
    "land",
    "release",
    "present",
    "signal",
    "wait",
    "frame wait",
];

thread_local! {
    /// The places and stages this thread is in, innermost last: each with
    /// when it began.
    static TIMED: RefCell<Vec<(Place, Instant)>> = const { RefCell::new(Vec::new()) };
}

/// Whether places and stages are timed here (behind the report of the
/// card's time, [`crate::cardzones::times`]).
fn timing() -> bool {
    crate::cardzones::times()
}

/// This thread enters `place`.
fn begin(place: Place) {
    if timing() {
        TIMED.with(|timed| timed.borrow_mut().push((place, Instant::now())));
    }
}

/// This thread leaves the innermost place or stage it is in.
fn end() {
    if timing() {
        let ended = TIMED.with(|timed| timed.borrow_mut().pop());
        if let Some((place, start)) = ended {
            took(place, start.elapsed().as_micros() as u64);
        }
    }
}

/// `us` microseconds were spent in `place`, in one stretch of it.
fn took(place: Place, us: u64) {
    PLACE_US[place as usize].fetch_add(us, Relaxed);
    PLACE_STRETCHES[place as usize].fetch_add(1, Relaxed);
}

/// A wait or host call inside a place ([`within`]).
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    /// Waiting for flights to land, or for the card.
    Landings,
    /// Waiting for the submission lock outside a submission.
    Lock,
    /// A host call of the layer's own: list resets and closes,
    /// `ExecuteCommandLists`, `UpdateTileMappings`, signals.
    Host,
}

thread_local! {
    /// The zone of the stage this thread is in.
    static STAGE: RefCell<Option<Zone>> = const { RefCell::new(None) };
}

fn of(place: Place) -> Zone {
    use larp_tracy::location as at;
    if !larp_tracy::connected() {
        return Zone::off();
    }
    Zone::at(match place {
        Place::Lock => at!("submit: the submission lock"),
        Place::Plan => at!("submit: plan_card_order"),
        Place::Blocked => at!("submit: late_blocked"),
        Place::Sweep => at!("submit: sweep"),
        Place::Begin => at!("submit: make_waiting"),
        Place::AskOnce => at!("submit: the write-watch asking"),
        Place::Steps => at!("submit: steps (copies, refreshes, fills)"),
        Place::Preludes => at!("submit: preludes"),
        Place::Flush => at!("submit: flushes"),
        Place::Snapshots => at!("submit: snapshots"),
        Place::PiecesSend => at!("submit: pieces_send"),
        Place::TextureSend => at!("submit: texture_send"),
        Place::SmallSend => at!("submit: small_send"),
        Place::CardBefore => at!("submit: card_before"),
        Place::Execute => at!("submit: execute and signal"),
        Place::After => at!("submit: after the send"),
        Place::Sync => at!("submit: waited-for submission"),
        Place::Queue => at!("the title's ExecuteCommandLists"),
        Place::Join => at!("execute_late: join the line"),
        Place::Most => at!("execute_late: the wait under 256 lists"),
        Place::Land => at!("land: lists reset"),
        Place::Release => at!("release_held"),
        Place::Present => at!("the title's present"),
        Place::Signal => at!("the title's queue Signal"),
        Place::Wait => at!("the title's queue Wait"),
        Place::FrameWait => at!("frame event wait"),
    })
}

/// A place's zone and the stage it interrupts, until the guard goes.
#[must_use]
pub(crate) struct Opened {
    zone: Option<Zone>,
    outer: Option<Zone>,
}

/// In `place` until the guard goes.
pub(crate) fn enter(place: Place) -> Opened {
    begin(place);
    if !larp_tracy::ON {
        return Opened { zone: None, outer: None };
    }
    let zone = of(place);
    let outer = STAGE.with(|s| s.take());
    Opened { zone: Some(zone), outer }
}

/// `Host::submit` until the guard goes: its first stage is the lock.
pub(crate) fn submission() -> Opened {
    begin(Place::Lock);
    if !larp_tracy::ON {
        return Opened { zone: None, outer: None };
    }
    let zone = larp_tracy::zone!("submission");
    let outer = STAGE.with(|s| s.replace(Some(of(Place::Lock))));
    Opened { zone: Some(zone), outer }
}

impl Drop for Opened {
    fn drop(&mut self) {
        end();
        if !larp_tracy::ON {
            return;
        }
        // Its last stage, then itself, then the stage it interrupted
        // goes on: zones end in the order they began.
        drop(STAGE.with(|s| s.take()));
        drop(self.zone.take());
        let outer = self.outer.take();
        STAGE.with(|s| *s.borrow_mut() = outer);
    }
}

/// The next stage of a submission (or the next part of a place).
pub(crate) fn to(place: Place) {
    end();
    begin(place);
    if !larp_tracy::ON {
        return;
    }
    drop(STAGE.with(|s| s.take()));
    let next = of(place);
    STAGE.with(|s| *s.borrow_mut() = Some(next));
}

/// A wait or host call, a zone until it goes.
pub(crate) fn within(kind: Kind) -> Zone {
    use larp_tracy::location as at;
    if !larp_tracy::connected() {
        return Zone::off();
    }
    Zone::at(match kind {
        Kind::Landings => at!("wait: landings or the card"),
        Kind::Lock => at!("wait: the submission lock"),
        Kind::Host => at!("host call"),
    })
}

/// `f`, a host call of the layer's own ([`Kind::Host`]).
pub(crate) fn host<R>(f: impl FnOnce() -> R) -> R {
    let _host = within(Kind::Host);
    f()
}

/// The places timed since the last report, heaviest first, each as ms a
/// frame and stretches a frame over `frames`; a place with no stretch is
/// left out. Taking the text resets the sums.
fn places_text(frames: f64) -> String {
    let mut rows: Vec<(usize, u64, u64)> = Vec::new();
    for i in 0..PLACES {
        let us = PLACE_US[i].swap(0, Relaxed);
        let stretches = PLACE_STRETCHES[i].swap(0, Relaxed);
        if stretches > 0 {
            rows.push((i, us, stretches));
        }
    }
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows.iter()
        .map(|&(i, us, stretches)| {
            format!("{} {:.3} ({:.1})", NAMES[i], us as f64 / 1e3 / frames, stretches as f64 / frames)
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Behind the report of the card's time (`LARP_CARD_TIMES`): the submit
/// path's places since the last report, `frames` being the frames of that
/// time.
pub(crate) fn report(frames: f64) {
    let text = places_text(frames);
    if !text.is_empty() {
        tracing::info!(
            "the submit path's places (LARP_CARD_TIMES), per frame over {frames:.0} frames, heaviest first as ms a \
             frame (stretches a frame): {text}"
        );
    }
}

#[cfg(test)]
mod place_tests {
    use super::*;

    #[test]
    fn the_places_time_is_summed_by_place_and_shown_heaviest_first() {
        took(Place::Lock, 1500);
        took(Place::Lock, 500);
        took(Place::Sweep, 250);
        let text = places_text(1.0);
        assert!(text.contains("lock 2.000 (2.0)"), "{text}");
        assert!(text.contains("sweep 0.250 (1.0)"), "{text}");
        assert!(text.find("lock").unwrap() < text.find("sweep").unwrap(), "{text}");
        assert!(places_text(1.0).is_empty());
    }

    #[test]
    fn names_are_in_place_order() {
        assert_eq!(
            NAMES,
            [
                "lock",
                "plan",
                "blocked",
                "sweep",
                "begin",
                "ask once",
                "steps",
                "preludes",
                "flush",
                "snapshots",
                "pieces send",
                "texture send",
                "small send",
                "card before",
                "execute",
                "after",
                "sync",
                "queue",
                "join",
                "most",
                "land",
                "release",
                "present",
                "signal",
                "wait",
                "frame wait",
            ]
        );
        assert_eq!(NAMES.len(), PLACES);
    }
}
