//! Where the title's frame stands in the layer, with the card's time
//! summed (`LARP_CARD_TIMES`; nothing otherwise): what the frame line
//! cannot say when no thread and not the card is at its limit.
//!
//! The title's frame is a chain of its own threads:
//! its update thread
//! waits for its render thread, which waits for its submit thread's
//! present and for the card's fence to reach the frame before's value,
//! while the submit thread runs the calls it is posted and waits for the
//! flip event before each present. The layer answers three of those: how
//! long each call of the title's takes ([`call`]), how long the wait for a
//! frame event sleeps ([`slept`]), and how long after the title's signal
//! of a fence the fence has its value ([`signalled`], [`reached`]), which
//! is what the render thread reads from the fence's memory.
//!
//! The title's own waits are semaphores between its threads, and polls
//! with `Sleep`: a spin with `Sleep(0)` on the fence's memory where its
//! render thread ends a frame, and `Sleep(1)` loops where a pool has run
//! out (its transient pages, its command lists, its job slots).
//! The `Sleep` calls are counted by the place in the
//! title that made them ([`title_sleep`]), with the time of the loop
//! around each: how long the render thread stands at the fence, and
//! whether a pool runs out in a frame at all.
//!
//! When in the frame its threads work is told by what they call: the draws
//! they record and the submissions they make, by the millisecond since the
//! present before ([`happened`]). A stretch of the frame with neither is
//! one in which the title records nothing and submits nothing. What its
//! threads do otherwise is theirs, and is in the sampled profile's shares
//! of a processor by thread.

use std::cell::Cell;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// A call of the title's into the layer that its frame's threads make.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum Call {
    /// `ExecuteCommandLists` of a queue.
    Execute,
    /// A queue's `Signal` of a fence.
    Signal,
    /// A queue's `Wait` for a fence.
    Wait,
    /// The present.
    Present,
    /// A wait for a frame event that may not block for a whole interval
    /// (the poll of the origin event that takes the frame's token).
    EventPoll,
    /// A wait for a frame event that blocks (the flip event before each
    /// present).
    EventWait,
}

const CALLS: usize = 6;
const NAMES: [&str; CALLS] = [
    "ExecuteCommandLists",
    "a queue's Signal",
    "a queue's Wait",
    "the present",
    "polls of a frame event",
    "blocking waits for a frame event",
];

/// Something the title's threads do in a frame, placed in the frame by
/// when it happens ([`happened`]).
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum Then {
    /// A draw or dispatch recorded.
    Draw,
    /// An `ExecuteCommandLists` begun.
    Execute,
}

/// The milliseconds after a present that have a count of their own; what
/// happens later is counted in the last.
const SLICES: usize = 48;

/// Per [`Then`] and per millisecond since the present before: how many
/// since the last report.
static AFTER_PRESENT: [[AtomicU64; SLICES]; 2] = [const { [const { AtomicU64::new(0) }; SLICES] }; 2];

/// When the title's last present began, in [`now`]'s nanoseconds.
static PRESENT_AT: AtomicU64 = AtomicU64::new(0);

/// Nanoseconds since the first look at the clock here.
pub(crate) fn now() -> u64 {
    static FIRST: OnceLock<Instant> = OnceLock::new();
    FIRST.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

/// `what` happens now.
pub(crate) fn happened(what: Then) {
    if !crate::cardzones::times() {
        return;
    }
    let ms = now().saturating_sub(PRESENT_AT.load(Relaxed)) / 1_000_000;
    AFTER_PRESENT[what as usize][(ms as usize).min(SLICES - 1)].fetch_add(1, Relaxed);
}

/// Per [`Call`] since the last report: calls, their microseconds, the
/// longest one's.
static IN: [[AtomicU64; 3]; CALLS] = [const { [const { AtomicU64::new(0) }; 3] }; CALLS];

/// Since the last report: waits for a frame event that slept, and their
/// microseconds asleep.
static SLEPT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Submission critical-path segments since the last report, in [`now`]'s
/// nanoseconds: prev-present->first-record, first-record->execute,
/// execute->locked, locked->sent (graphics, copy), sent->signal, the
/// signal->present-begun wall (the GPU span is inside it; [`CP_TICKS`]),
/// and present-copy->Present. Window extremes, not per-list genealogy:
/// a plain execute carries no frame token, so stamps are first/last in
/// the window and durations accumulate at the choke points. Sums only,
/// stamped only when [`crate::cardzones::times`] is on.
const CP_SEGMENTS: usize = 9;
static CP_SUM: [AtomicU64; CP_SEGMENTS] = [const { AtomicU64::new(0) }; CP_SEGMENTS];
static CP_CNT: [AtomicU64; CP_SEGMENTS] = [const { AtomicU64::new(0) }; CP_SEGMENTS];
/// GPU span ticks since the last report (converted at drain with the
/// queue clock, as `cardzones::report` converts them).
static CP_TICKS: AtomicU64 = AtomicU64::new(0);
/// First record after the last present, first execute begun, submission
/// locked, last graphics send returned, signal issued (0 = unset).
static CP_FIRST_RECORD: AtomicU64 = AtomicU64::new(0);
static CP_EXEC_FIRST: AtomicU64 = AtomicU64::new(0);
static CP_LOCKED: AtomicU64 = AtomicU64::new(0);
static CP_SEND_RET: AtomicU64 = AtomicU64::new(0);
static CP_SIGNAL: AtomicU64 = AtomicU64::new(0);
static CP_LAST_DRAIN: AtomicU64 = AtomicU64::new(0);

fn cp_add(slot: usize, dur: u64) {
    CP_SUM[slot].fetch_add(dur, Ordering::Relaxed);
    CP_CNT[slot].fetch_add(1, Ordering::Relaxed);
}

/// A stamp for a probe segment, or 0 when the sums are off.
pub(crate) fn cp_stamp() -> u64 {
    if crate::cardzones::times() {
        now()
    } else {
        0
    }
}

/// A list began recording: the first after a present stamps against the
/// last present's begin. (Thread-summed record time is `copystat`'s
/// `RecordNs`, a different quantity.)
pub(crate) fn cp_recorded() {
    if !crate::cardzones::times() {
        return;
    }
    let n = now();
    if CP_FIRST_RECORD
        .compare_exchange(0, n, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok()
    {
        cp_add(0, n.saturating_sub(PRESENT_AT.load(Ordering::Relaxed)));
    }
}

/// The title began an execute: the first of the frame stamps against
/// the first record.
pub(crate) fn cp_execute_begun() {
    if !crate::cardzones::times() {
        return;
    }
    let n = now();
    if CP_EXEC_FIRST
        .compare_exchange(0, n, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok()
    {
        let first = CP_FIRST_RECORD.load(Ordering::Relaxed);
        if first != 0 {
            cp_add(1, n.saturating_sub(first));
        }
    }
}

/// The submission lock was taken: since the frame's first execute.
pub(crate) fn cp_locked() {
    if !crate::cardzones::times() {
        return;
    }
    let n = now();
    if CP_LOCKED
        .compare_exchange(0, n, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok()
    {
        let first = CP_EXEC_FIRST.load(Ordering::Relaxed);
        if first != 0 {
            cp_add(2, n.saturating_sub(first));
        }
    }
}

/// A send returned (`t0` its [`cp_stamp`]): locked->sent for its queue;
/// a graphics send also stamps the return for sent->signal (the copy
/// queue signals separately).
pub(crate) fn cp_send_done(slot: usize, t0: u64) {
    if t0 != 0 {
        let n = now();
        cp_add(slot, n.saturating_sub(t0));
        if slot == 3 {
            CP_SEND_RET.store(n, Ordering::Relaxed);
        }
    }
}

/// The host signalled behind a send: sent->signal since it returned.
pub(crate) fn cp_signal() {
    if !crate::cardzones::times() {
        return;
    }
    let n = now();
    let ret = CP_SEND_RET.swap(0, Ordering::Relaxed);
    if ret != 0 {
        cp_add(5, n.saturating_sub(ret));
    }
    CP_SIGNAL.store(n, Ordering::Relaxed);
}

/// The title's present began: signal->present-begun wall (the GPU span
/// is inside it; the split happens at drain).
pub(crate) fn cp_present_begun() {
    if !crate::cardzones::times() {
        return;
    }
    let n = now();
    let sig = CP_SIGNAL.swap(0, Ordering::Relaxed);
    if sig != 0 {
        cp_add(7, n.saturating_sub(sig));
    }
}

/// GPU span ticks from `cardzones::between` (its spans' end-start).
pub(crate) fn cp_gpu_ticks(ticks: u64) {
    if ticks > 0 {
        CP_TICKS.fetch_add(ticks, Ordering::Relaxed);
        CP_CNT[6].fetch_add(1, Ordering::Relaxed);
    }
}

/// The present's own copy was sent from `t0` until `Present` returned.
pub(crate) fn cp_present_done(t0: u64) {
    if t0 != 0 {
        cp_add(8, now().saturating_sub(t0));
    }
}

/// A frame presented: the next frame's stamps start empty.
pub(crate) fn cp_window_reset() {
    for stamp in [&CP_FIRST_RECORD, &CP_EXEC_FIRST, &CP_LOCKED, &CP_SEND_RET, &CP_SIGNAL] {
        stamp.store(0, Ordering::Relaxed);
    }
}

/// Per-frame segment milliseconds from drained sums: the printed
/// segments in line order (S5 converted from ticks by the caller; S6
/// derived as the signal->present wall minus the GPU span, clamped at
/// 0), their chain, the wall per frame across the drain window, and
/// the residual.
fn cp_values(sums: &[u64; CP_SEGMENTS], s5_ns: u64, wall_ns: u64, frames: f64) -> ([f64; 9], f64, f64, f64) {
    let per = |ns: u64| ns as f64 / 1e6 / frames;
    let gpu = per(s5_ns);
    let segs = [
        per(sums[0]),
        per(sums[1]),
        per(sums[2]),
        per(sums[3]),
        per(sums[4]),
        per(sums[5]),
        gpu,
        (per(sums[7]) - gpu).max(0.0),
        per(sums[8]),
    ];
    let chain: f64 = segs.iter().sum();
    let wall = per(wall_ns);
    (segs, chain, wall, wall - chain)
}

fn cp_line(frames: f64) -> Option<String> {
    let sums: [u64; CP_SEGMENTS] = CP_SUM.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    let cnts: [u64; CP_SEGMENTS] = CP_CNT.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    let ticks = CP_TICKS.swap(0, Ordering::Relaxed);
    if cnts.iter().all(|&n| n == 0) && ticks == 0 {
        return None;
    }
    let hz = crate::host::host_if_initialized()
        .and_then(|h| h.queue_clock(0))
        .map(|(_, hz)| hz)
        .filter(|&hz| hz != 0);
    let s5_ns = hz.map_or(0, |hz| ticks * 1_000_000_000 / hz);
    let n = now();
    let last = CP_LAST_DRAIN.swap(n, Ordering::Relaxed);
    let wall_ns = n.saturating_sub(last);
    let (v, chain, wall, residual) = cp_values(&sums, s5_ns, wall_ns, frames);
    const NAMES: [&str; 9] = [
        "prev-present->first-record",
        "first-record->execute",
        "execute->locked",
        "locked->sent gfx",
        "locked->sent copy",
        "sent->signal",
        "signal->gpu-span",
        "value->present",
        "present-copy->Present",
    ];
    let longest = NAMES[v
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map_or(0, |(i, _)| i)];
    Some(format!(
        "the submission critical path (LARP_CARD_TIMES), per frame over {frames:.0} frames: prev-present->first-record {:.2} ms; first-record->execute {:.2}; execute->locked {:.2}; locked->sent(gfx {:.2} copy {:.2}); sent->signal {:.2}; signal->gpu-span {:.2}; value->present {:.2}; present-copy->Present {:.2}; longest {longest}; chain {chain:.2} wall {wall:.2} residual {residual:.2}",
        v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8]
    ))
}

thread_local! {
    /// Whether this thread is inside a call counted here: a call of the
    /// title's that another one makes (the extended form of one) counts
    /// once.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

/// A call being timed ([`call`]).
pub(crate) struct Timed(Option<(Call, Instant)>);

/// The title made the call `what` on this thread: timed until what this
/// returns is dropped.
pub(crate) fn call(what: Call) -> Timed {
    if !crate::cardzones::times() || INSIDE.replace(true) {
        return Timed(None);
    }
    match what {
        Call::Present => PRESENT_AT.store(now(), Relaxed),
        Call::Execute => happened(Then::Execute),
        _ => {}
    }
    Timed(Some((what, Instant::now())))
}

impl Drop for Timed {
    fn drop(&mut self) {
        let Some((what, since)) = self.0 else { return };
        INSIDE.set(false);
        let us = since.elapsed().as_micros() as u64;
        let sum = &IN[what as usize];
        sum[0].fetch_add(1, Relaxed);
        sum[1].fetch_add(us, Relaxed);
        sum[2].fetch_max(us, Relaxed);
    }
}

/// A wait for a frame event slept `us` microseconds.
pub(crate) fn slept(us: u64) {
    if us > 0 && crate::cardzones::times() {
        SLEPT[0].fetch_add(1, Relaxed);
        SLEPT[1].fetch_add(us, Relaxed);
    }
}

/// The title's signals of fences that have not reached their value, and
/// per fence (its address) since the last report: signals that reached
/// theirs, the microseconds from the signal's call to the value, the
/// longest.
struct Fences {
    pending: Vec<(usize, u64, Instant)>,
    sums: Vec<(usize, [u64; 3])>,
}

static FENCES: Mutex<Fences> = Mutex::new(Fences { pending: Vec::new(), sums: Vec::new() });

/// Signals kept at most: a fence that never takes a value signalled (one
/// released, or moved only by a list's write into its memory) is dropped
/// from the pending ones here.
const PENDING_MOST: usize = 4096;

/// The title called a queue's `Signal` of `fence` to `value`.
pub(crate) fn signalled(fence: usize, value: u64) {
    if !crate::cardzones::times() {
        return;
    }
    let mut fences = FENCES.lock().unwrap_or_else(|e| e.into_inner());
    if fences.pending.len() >= PENDING_MOST {
        fences.pending.clear();
    }
    fences.pending.push((fence, value, Instant::now()));
}

/// `fence` has taken `value`: the title's signals of it up to there have
/// what they asked for.
pub(crate) fn reached(fence: usize, value: u64) {
    if !crate::cardzones::times() {
        return;
    }
    let mut fences = FENCES.lock().unwrap_or_else(|e| e.into_inner());
    let Fences { pending, sums } = &mut *fences;
    pending.retain(|&(f, v, since)| {
        if f != fence || v > value {
            return true;
        }
        let us = since.elapsed().as_micros() as u64;
        let at = sums.iter().position(|s| s.0 == fence).unwrap_or_else(|| {
            sums.push((fence, [0; 3]));
            sums.len() - 1
        });
        let sum = &mut sums[at].1;
        (sum[0], sum[1], sum[2]) = (sum[0] + 1, sum[1] + us, sum[2].max(us));
        false
    });
}

/// The places in the title that call `Sleep`, at most, and one more that
/// sums the calls of any further place (its `at` stays 0).
const PLACES: usize = 256;

/// A place in the title that calls `Sleep` (its offset in the title's
/// image plus one; 0: none yet), and since the last report: its calls,
/// their nanoseconds asleep, the nanoseconds between one call's return
/// and the next from the same place where that was a loop ([`LOOP_GAP`]),
/// and the most milliseconds it asked for.
struct Place {
    at: AtomicUsize,
    sums: [AtomicU64; 4],
}

static SLEEPS: [Place; PLACES + 1] =
    [const { Place { at: AtomicUsize::new(0), sums: [const { AtomicU64::new(0) }; 4] } }; PLACES + 1];

/// The sums of the place `key`, which takes a free one the first time.
fn place(key: usize) -> &'static [AtomicU64; 4] {
    for place in &SLEEPS[..PLACES] {
        let at = match place.at.load(Relaxed) {
            0 => place.at.compare_exchange(0, key, Relaxed, Relaxed).err().unwrap_or(key),
            at => at,
        };
        if at == key {
            return &place.sums;
        }
    }
    &SLEEPS[PLACES].sums
}

/// Two `Sleep` calls from one place on one thread are passes of one loop
/// when the second comes this soon after the first returned: the title's
/// polls test a word and sleep again.
const LOOP_GAP: Duration = Duration::from_micros(100);

thread_local! {
    /// This thread's last `Sleep` counted: the place, and when it returned.
    static LAST_SLEEP: Cell<Option<(usize, Instant)>> = const { Cell::new(None) };
}

/// The title called `Sleep(ms)` from `at` (the return address's offset in
/// its image; 0: from below it), and `sleep` makes the call.
pub fn title_sleep(at: usize, ms: u32, sleep: impl FnOnce()) {
    if !crate::cardzones::times() {
        return sleep();
    }
    let key = at + 1;
    let sums = place(key);
    let began = Instant::now();
    if let Some((last, returned)) = LAST_SLEEP.get()
        && last == key
    {
        let gap = began.duration_since(returned);
        if gap < LOOP_GAP {
            sums[2].fetch_add(gap.as_nanos() as u64, Relaxed);
        }
    }
    sleep();
    let returned = Instant::now();
    sums[0].fetch_add(1, Relaxed);
    sums[1].fetch_add(returned.duration_since(began).as_nanos() as u64, Relaxed);
    sums[3].fetch_max(u64::from(ms), Relaxed);
    LAST_SLEEP.set(Some((key, returned)));
}

/// The report's line for the title's `Sleep` calls.
fn sleeps(frames: f64) {
    let mut places: Vec<(usize, [u64; 4])> = SLEEPS
        .iter()
        .filter_map(|p| {
            let sums = p.sums.each_ref().map(|c| c.swap(0, Relaxed));
            (sums[0] > 0).then(|| (p.at.load(Relaxed), sums))
        })
        .collect();
    if places.is_empty() {
        return;
    }
    places.sort_by_key(|p| std::cmp::Reverse(p.1[1] + p.1[2]));
    let ms = |ns: u64| ns as f64 / 1e6 / frames;
    let all: u64 = places.iter().map(|p| p.1[1] + p.1[2]).sum();
    let named: Vec<String> = places
        .iter()
        .take(12)
        .map(|&(at, [calls, asleep, between, most])| {
            let place = match at {
                0 => "further places".to_owned(),
                1 => "below the title's image".to_owned(),
                at => format!("+{:#x}", at - 1),
            };
            format!(
                "{place} Sleep({most}) {:.1} calls, {:.3} ms asleep, {:.3} ms between the calls of a loop",
                calls as f64 / frames,
                ms(asleep),
                ms(between)
            )
        })
        .collect();
    tracing::info!(
        "the title's own Sleep calls (LARP_CARD_TIMES), per frame over {frames:.0} frames, by the place in the title's image that called (the return address; the heaviest of {} places, {:.2} ms in all of them, threads added up): {}",
        places.len(),
        ms(all),
        named.join("; "),
    );
}

/// Behind the report of the card's time: the sums here since the last
/// report, `frames` being the frames of that time.
pub(crate) fn report(frames: f64) {
    sleeps(frames);
    // A frame's count in each millisecond, as far as the last that has one.
    let by_ms = |what: Then, decimals: usize| {
        let mut counts: Vec<u64> = AFTER_PRESENT[what as usize].iter().map(|c| c.swap(0, Relaxed)).collect();
        counts.truncate(counts.iter().rposition(|&n| n > 0).map_or(0, |last| last + 1));
        counts.iter().map(|&n| format!("{:.decimals$}", n as f64 / frames)).collect::<Vec<_>>().join(" ")
    };
    let (draws, executes) = (by_ms(Then::Draw, 0), by_ms(Then::Execute, 1));
    if !draws.is_empty() {
        tracing::info!(
            "the title's frame by the millisecond after its present (LARP_CARD_TIMES), per frame over {frames:.0} frames, \
             from the first millisecond on (the {SLICES}th has all that came later): draws and dispatches recorded: {draws}; \
             ExecuteCommandLists begun: {executes}",
        );
    }
    let calls: Vec<String> = IN
        .iter()
        .zip(NAMES)
        .filter_map(|(sum, name)| {
            let [n, us, longest] = sum.each_ref().map(|c| c.swap(0, Relaxed));
            (n > 0).then(|| {
                format!("{name} {:.2} ({:.1}, {:.2})", us as f64 / 1e3 / frames, n as f64 / frames, longest as f64 / 1e3)
            })
        })
        .collect();
    let [slept, slept_us] = SLEPT.each_ref().map(|c| c.swap(0, Relaxed));
    let mut sums = std::mem::take(&mut FENCES.lock().unwrap_or_else(|e| e.into_inner()).sums);
    sums.sort_by_key(|s| std::cmp::Reverse(s.1[0]));
    let fences: Vec<String> = sums
        .iter()
        .map(|&(fence, [n, us, longest])| {
            format!(
                "{fence:#x} {:.1} a frame, {:.2} ms on average, {:.2} at most",
                n as f64 / frames,
                us as f64 / 1e3 / n.max(1) as f64,
                longest as f64 / 1e3
            )
        })
        .collect();
    if let Some(line) = cp_line(frames) {
        tracing::info!("{line}");
    }
    if calls.is_empty() && fences.is_empty() {
        return;
    }
    tracing::info!(
        "the title's frame in the layer (LARP_CARD_TIMES), per frame over {frames:.0} frames: its calls as ms inside (calls a \
         frame, the longest in ms): {}; of the waits for a frame event {:.1} a frame slept, {:.2} ms; from the title's signal \
         of a fence to the fence's value: {}",
        calls.join("; "),
        slept as f64 / frames,
        slept_us as f64 / 1e3 / frames,
        if fences.is_empty() { "none signalled".to_owned() } else { fences.join("; ") },
    );
}

#[cfg(test)]
mod tests {
    use super::cp_values;

    #[test]
    fn cp_values_split_gpu_span_from_signal_wall() {
        // Sums in ns: S0..S4, unused tick slot, signal->present wall, S7.
        let sums = [
            2_000_000, 4_000_000, 1_000_000, 3_000_000, 500_000, 250_000, 0, 10_000_000, 750_000,
        ];
        let (segs, chain, wall, residual) = cp_values(&sums, 6_000_000, 30_000_000, 2.0);
        assert_eq!(segs, [1.0, 2.0, 0.5, 1.5, 0.25, 0.125, 3.0, 2.0, 0.375]);
        assert_eq!(chain, 10.75);
        assert_eq!(wall, 15.0);
        assert_eq!(residual, 4.25);
    }
}
