//! Frame pacing: the title sets a frame interval and waits for each frame
//! to begin. Ours is a clock started by the first interval set, ticking
//! once per interval; the token is the frame number. Each event kind
//! (origin, vblank, flip) happens once per tick, so two waits for the same
//! kind never end on the same tick: the title polls the origin
//! with "token on time-out" (starting its next frame at once) and is paced
//! by a blocking wait for the flip before each present.
//!
//! shortcut: event offsets are ignored (every event is at the tick); tie
//! the clock to presentation if a title paces by them.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::object::{HRESULT, S_FALSE, S_OK, This};

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// Make the frame's token even if the wait times out (the title starts the
/// frame early).
const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);

struct Clock {
    start: Instant,
    interval: Duration,
    /// The tick number at `start` (ticks go on across interval changes).
    first: u64,
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);
static FRAME: AtomicU64 = AtomicU64::new(0);
/// When the last frame began, for even pacing ([`even_pacing`]).
static LAST_BEGIN: Mutex<Option<Instant>> = Mutex::new(None);

/// `LARP_EVEN_PACING=1`: frames begin at least one interval apart, never
/// sooner to catch up (see [`wait`]). Off unless set. (Zelbrad/VIda-LARP 6426a77.)
fn even_pacing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_EVEN_PACING");
        if on {
            tracing::info!("frame pacing: even (a frame begins at least one interval after the last, never sooner to catch up)");
        }
        on
    })
}

/// How long an even-paced frame that follows one begun at `last_begin`
/// waits from `now`: until one interval after that begin, never sooner
/// (at once when late, when none has begun).
fn even_wait(last_begin: Option<Instant>, interval: Duration, now: Instant) -> Duration {
    last_begin.map_or(Duration::ZERO, |b| (b + interval).saturating_duration_since(now))
}

/// The begin an even-paced frame keeps: the even schedule when on time
/// (the sleep's few hundred microseconds over do not add up), `now` when late.
fn even_begin(last_begin: Option<Instant>, interval: Duration, now: Instant) -> Instant {
    let target = last_begin.map_or(now, |b| b + interval);
    if now.saturating_duration_since(target) < Duration::from_millis(2) { target } else { now }
}

fn clock() -> std::sync::MutexGuard<'static, Option<Clock>> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Device method: a frame every `length` microseconds. The period is how
/// many intervals a frame may take to reach the display (pipeline depth),
/// not part of the rate.
pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    let interval = match length {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    };
    REQUESTED_US.store(u64::try_from(interval.as_micros()).unwrap_or(u64::MAX), Ordering::Relaxed);
    let selected = selected_interval(interval);
    tracing::info!(?interval, ?selected, "frame interval: requested and selected");
    start_clock(selected);
    S_OK
}

/// The interval the title last asked for, in microseconds (0: none yet).
static REQUESTED_US: AtomicU64 = AtomicU64::new(0);
/// The frame-rate cap of the title's settings as last applied (the F10
/// menu's or `settings.ini`'s `frame_rate`), 0 before any.
static SETTING_RATE: AtomicU32 = AtomicU32::new(0);

/// A cap above 60 frames a second, if one is asked for: `LARP_FRAME_RATE`
/// when set (it fixes the setting), else the settings' `frame_rate`.
fn rate_above_sixty() -> Option<u32> {
    std::env::var("LARP_FRAME_RATE")
        .ok()
        .and_then(|rate| rate.trim().parse::<u32>().ok())
        .or_else(|| Some(SETTING_RATE.load(Ordering::Relaxed)))
        .filter(|rate| (61..=1000).contains(rate))
}

/// The clock's interval for a requested one. The title still requests a
/// 60 Hz device clock with a higher setting; requests for longer intervals,
/// such as a 30 Hz sequence, are kept.
fn selected_interval(interval: Duration) -> Duration {
    rate_above_sixty()
        .filter(|_| interval <= SIXTIETH)
        .map_or(interval, |rate| interval.min(Duration::from_secs(1) / rate))
}

/// The clock runs at `interval` from now, after the last tick handed out.
fn start_clock(interval: Duration) {
    let first = LAST.iter().map(|t| t.load(Ordering::Relaxed)).max().unwrap_or(0);
    *clock() = Some(Clock { start: Instant::now(), interval, first });
}

/// The title's settings applied a frame-rate cap of `rate` frames a second
/// (`frame_rate`, field 0x660). The title keeps asking for a 60 Hz device
/// clock whatever its cap, so a cap of 120 or 240 takes effect here: the
/// clock is set again from the interval the title asked for.
pub fn setting_rate(rate: u32) {
    if SETTING_RATE.swap(rate, Ordering::Relaxed) == rate {
        return;
    }
    let requested = REQUESTED_US.load(Ordering::Relaxed);
    if requested == 0 {
        return; // set_interval has not run yet; it reads the rate then.
    }
    let interval = Duration::from_micros(requested);
    let selected = selected_interval(interval);
    if clock_interval() != selected {
        tracing::info!(rate, ?interval, ?selected, "frame interval: the settings' frame-rate cap changed");
        start_clock(selected);
    }
}

/// The clock's interval now (a sixtieth before the title set one).
fn clock_interval() -> Duration {
    clock().as_ref().map_or(SIXTIETH, |c| c.interval)
}

/// Device method: events are scheduled at every tick.
pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// Frames begun so far (frame waits that ended).
pub fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Per event kind (origin, vblank, flip and later kinds): the last tick a
/// wait for it ended on.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn last(kind: u32) -> &'static AtomicU64 {
    &LAST[(kind as usize).min(LAST.len() - 1)]
}

/// The next tick after now and after the last one a wait for `kind` ended
/// on (an event happens once per tick: a wait woken a little early must not
/// let the next one end on the same tick), and how long until it.
fn next_tick(kind: u32) -> (u64, Duration, Duration) {
    let mut clock = clock();
    let c = clock.get_or_insert_with(|| Clock {
        start: Instant::now(),
        interval: SIXTIETH,
        first: 0,
    });
    let elapsed = c.start.elapsed().as_nanos();
    let interval = c.interval;
    let interval_ns = interval.as_nanos().max(1);
    let tick =
        (c.first + (elapsed / interval_ns + 1) as u64).max(last(kind).load(Ordering::Relaxed) + 1);
    let at = u128::from(tick - c.first) * interval_ns;
    (
        tick,
        Duration::from_nanos(at.saturating_sub(elapsed) as u64),
        interval,
    )
}

/// Final spin-wait tail for sub-millisecond frame pacing, avoiding coarse
/// `std::thread::sleep` quantum overshoots near frame tick edges.
const PACE_SPIN_TAIL: Duration = Duration::from_micros(1_500);

/// Sleeps `dur`: coarse-sleeps all but the spin tail, then spins to the
/// deadline. Returns
/// the spin's iterations and microseconds (0 when the sums are off:
/// the loop is the same either way, only the counting is gated).
fn sleep_precise(dur: Duration) -> (u64, u64) {
    if dur.is_zero() {
        return (0, 0);
    }
    let deadline = Instant::now() + dur;
    let mut iters = 0u64;
    if let Some(coarse) = dur.checked_sub(PACE_SPIN_TAIL)
        && !coarse.is_zero()
    {
        std::thread::sleep(coarse);
    }
    let spun = Instant::now();
    while Instant::now() < deadline {
        std::hint::spin_loop();
        iters += 1;
    }
    #[cfg(feature = "diagnostics")]
    {
        let us = spun.elapsed().as_micros() as u64;
        return (iters, us);
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        let _ = (iters, spun);
        (0, 0)
    }
}
/// Device method: blocks until the next tick (or the time-out); an origin
/// wait then hands out the new frame's token. Other events keep the token
/// the title passes. Ticks are absolute (start plus whole intervals), so
/// lateness never accumulates.
pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    larp_tracy::title_thread_name("title: waits for frame events");
    let _zones = crate::submitzones::enter(crate::submitzones::Place::FrameWait);
    let origin = kind == ORIGIN;
    let (mut tick, mut wait, interval) = next_tick(kind);
    let limit = Duration::from_millis(u64::from(timeout_ms));
    // A poll: its time is up before the clock's next tick can come.
    let _timed = crate::framewaits::call(if limit < interval {
        crate::framewaits::Call::EventPoll
    } else {
        crate::framewaits::Call::EventWait
    });
    // A blocking wait for an event that has happened since the last wait
    // for it ended (a frame took longer than a tick) ends at once, on the
    // tick that passed: sleeping on to the next one cost 17 ms of every
    // 730 ms frame (one run: "2.0 frame waits sleeping 16.8 ms"). Polls (a
    // time-out shorter than a tick) answer as before.
    let even = origin && even_pacing() && limit >= interval;
    if even {
        // Even pacing (`LARP_EVEN_PACING=1`): a frame begins one interval after the last one
        // began, or at once if it is late, but never sooner. On the grid a late frame is
        // followed by one begun at once to catch up (presents 14 ms apart after 45 ms ones at a
        // 33 ms cap), which frame generation shows as a judder.
        let begun = *LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner());
        wait = even_wait(begun, interval, Instant::now());
    } else if limit >= wait && tick > last(kind).load(Ordering::Relaxed) + 1 {
        tick -= 1;
        wait = Duration::ZERO;
    }
    crate::framewaits::slept(wait.min(limit).as_micros() as u64);
    let hr = if wait > limit {
        std::thread::sleep(limit);
        TIMEOUT
    } else {
        #[cfg(feature = "diagnostics")]
        let pace_deadline = Instant::now() + wait;
        let (spin_iters, spin_us) = sleep_precise(wait);
        #[cfg(not(feature = "diagnostics"))]
        let _ = (spin_iters, spin_us);
        #[cfg(feature = "diagnostics")]
        {
            crate::copystat::pace_spin(spin_iters, spin_us);
            crate::copystat::pace_late(
                Instant::now()
                    .saturating_duration_since(pace_deadline)
                    .as_micros() as u64,
            );
        }
        last(kind).fetch_max(tick, Ordering::Relaxed);
        if even {
            // The begin kept on the even schedule when on time (the sleep's few hundred
            // microseconds over do not add up), moved to now when late.
            let mut begun = LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner());
            *begun = Some(even_begin(*begun, interval, Instant::now()));
        }
        S_OK
    };
    #[cfg(feature = "diagnostics")]
    {
        use crate::copystat::{C, add};
        add(C::PaceWaits, 1);
        add(C::PaceUs, wait.min(limit).as_micros() as u64);
    }
    // A frame begun on a time-out takes no tick: its flip still does.
    if origin && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0) {
        // Tokens count frames (consecutive), not ticks.
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        // The title's frame as it begins one: the origin event's new token.
        larp_tracy::frame_mark_named!("title frame (origin event)");
        crate::host::tick();
        crate::cardmem::pressure_tick(frame);
        crate::stall::start();
        crate::reflex::submit_begin();
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    }
    #[cfg(feature = "diagnostics")]
    tracing::trace!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick,
        wait_us = wait.as_micros() as u64,
        frame = current(),
        "frame wait: returned"
    );
    hr
}

/// Device method: no statistics are kept. The GDK reports unavailable records with S_FALSE.
pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_FALSE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_frame_statistics_are_unavailable_and_leave_output_untouched() {
        let mut count = 1;
        let mut out = [0xa5; 64];
        let status = statistics(std::ptr::null(), 1, 0x11100, &mut count, out.as_mut_ptr());
        assert_eq!(status, S_FALSE);
        assert_eq!(count, 0);
        assert_eq!(out, [0xa5; 64]);
    }

    #[test]
    fn sleep_precise_handles_zero_and_hits_short_deadline() {
        let t0 = Instant::now();
        let (iters, us) = sleep_precise(Duration::ZERO);
        assert_eq!((iters, us), (0, 0));
        assert!(t0.elapsed() < Duration::from_millis(5));

        let target = Duration::from_millis(4);
        let t1 = Instant::now();
        sleep_precise(target);
        assert!(t1.elapsed() >= target);
    }

    #[test]
    fn selected_interval_applies_setting_and_env_rates_above_sixty() {
        // The one test touching the process-wide env var and SETTING_RATE:
        // save and restore both so parallel tests see neither.
        let saved_env = std::env::var("LARP_FRAME_RATE").ok();
        let saved_setting = SETTING_RATE.load(Ordering::Relaxed);
        // SAFETY: only this test in this binary reads LARP_FRAME_RATE.
        unsafe { std::env::remove_var("LARP_FRAME_RATE") };
        // A 60 Hz title request with a 120 (240) setting runs at 1/120 (1/240)s.
        SETTING_RATE.store(120, Ordering::Relaxed);
        assert_eq!(selected_interval(SIXTIETH), Duration::from_secs(1) / 120);
        SETTING_RATE.store(240, Ordering::Relaxed);
        assert_eq!(selected_interval(SIXTIETH), Duration::from_secs(1) / 240);
        // LARP_FRAME_RATE fixes the rate, overriding the setting.
        SETTING_RATE.store(120, Ordering::Relaxed);
        // SAFETY: as above.
        unsafe { std::env::set_var("LARP_FRAME_RATE", "144") };
        assert_eq!(selected_interval(SIXTIETH), Duration::from_secs(1) / 144);
        // A request faster than the cap is not slowed: a 240 Hz request
        // with a 120 setting stays at 1/240s.
        // SAFETY: as above.
        unsafe { std::env::remove_var("LARP_FRAME_RATE") };
        assert_eq!(
            selected_interval(Duration::from_secs(1) / 240),
            Duration::from_secs(1) / 240
        );
        // A request for a longer interval (a 30 Hz sequence) is kept.
        SETTING_RATE.store(240, Ordering::Relaxed);
        assert_eq!(selected_interval(Duration::from_millis(33)), Duration::from_millis(33));
        SETTING_RATE.store(saved_setting, Ordering::Relaxed);
        if let Some(v) = saved_env {
            // SAFETY: as above.
            unsafe { std::env::set_var("LARP_FRAME_RATE", v) };
        }
    }

    #[test]
    fn even_pacing_next_begin_is_never_sooner_than_last_begin_plus_interval() {
        let interval = Duration::from_millis(33);
        let now = Instant::now();
        // No frame has begun: the first begins at once.
        assert_eq!(even_wait(None, interval, now), Duration::ZERO);
        // A frame just began: the next waits the whole interval, never sooner.
        assert_eq!(even_wait(Some(now), interval, now), interval);
        // Part-way through the interval: what is left of it, no sooner.
        assert_eq!(even_wait(Some(now - Duration::from_millis(10)), interval, now), Duration::from_millis(23));
        // A late frame (45 ms at a 33 ms cap): the next begins at once, not
        // early on a catch-up burst.
        assert_eq!(even_wait(Some(now - Duration::from_millis(45)), interval, now), Duration::ZERO);
        assert_eq!(even_begin(None, interval, now), now);
        // On time, the even schedule is kept; late by more than the slack,
        // the begin moves to now.
        assert_eq!(even_begin(Some(now - Duration::from_millis(33)), interval, now), now);
        assert_eq!(even_begin(Some(now - Duration::from_millis(45)), interval, now), now);
        let on_time = now - Duration::from_millis(32);
        assert_eq!(even_begin(Some(on_time), interval, now), on_time + interval);
    }
}
