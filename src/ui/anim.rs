//! Motion: the few curves and helpers every moving thing uses (docs/DESIGN.md, "Motion").
//! A window that has something moving asks its system for frames only while it moves; when
//! the system asks for less motion (`set_reduced`), everything arrives at once.

// (the welcome will use the curves the Settings window does not need yet)
#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, Ordering};

static REDUCED: AtomicBool = AtomicBool::new(false);

/// The system says whether the user asked for less motion (each system tells at its start).
pub fn set_reduced(on: bool) {
    REDUCED.store(on, Ordering::Relaxed);
}

pub fn reduced() -> bool {
    #[cfg(test)]
    if let Some(r) = TEST_REDUCED.with(|c| c.get()) {
        return r;
    }
    REDUCED.load(Ordering::Relaxed)
}

#[cfg(test)]
thread_local! {
    /// A test's own clock (`test_clock`) and its own wish for less motion (`test_reduced`): on
    /// its thread only, so that tests running beside it keep the real clock and full motion.
    static TEST_US: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    static TEST_REDUCED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// For a test: the clock of this thread stands at `us` microseconds from a fixed start until set
/// again (`None`: the real clock). Other threads, other tests, are not touched.
#[cfg(test)]
pub fn test_clock(us: Option<u64>) {
    FILM_BASE.get_or_init(std::time::Instant::now);
    TEST_US.with(|c| c.set(us));
}

/// For a test: less motion on this thread only (`None`: as the system says).
#[cfg(test)]
pub fn test_reduced(on: Option<bool>) {
    TEST_REDUCED.with(|c| c.set(on));
}

/// The film's clock (`set_film_time`): microseconds from `FILM_BASE`, or `u64::MAX` while the
/// real clock runs, as always but when a film is made.
static FILM_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);
static FILM_BASE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Now, for everything that moves: the real time; while a film is made (`set_film_time`), the
/// time of the frame being drawn, so that each frame is exactly what the eye would see at that
/// moment however long drawing it took, and motion in the film is never uneven.
pub fn now() -> std::time::Instant {
    #[cfg(test)]
    if let Some(us) = TEST_US.with(|c| c.get()) {
        return *FILM_BASE.get_or_init(std::time::Instant::now) + std::time::Duration::from_micros(us);
    }
    match FILM_US.load(Ordering::Acquire) {
        u64::MAX => std::time::Instant::now(),
        us => *FILM_BASE.get_or_init(std::time::Instant::now) + std::time::Duration::from_micros(us),
    }
}

/// How long ago `t` was (by `now`).
pub fn since(t: impl std::borrow::Borrow<std::time::Instant>) -> std::time::Duration {
    now().saturating_duration_since(*t.borrow())
}

/// Makes a film: the clock stands at `us` microseconds from the film's start until set again;
/// `None` gives the real clock back.
pub fn set_film_time(us: Option<u64>) {
    if us.is_some() {
        FILM_BASE.get_or_init(std::time::Instant::now);
    }
    FILM_US.store(us.unwrap_or(u64::MAX), Ordering::Release);
}

/// For things that arrive: fast at first, settling at the end.
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// For things that travel: gentle at both ends.
pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// For marks that pop: a little past the end, then back.
pub fn spring(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let c = 1.70158;
    1.0 + (c + 1.0) * (t - 1.0).powi(3) + c * (t - 1.0).powi(2)
}

/// Moves `cur` towards `target` so that the whole way (0 to 1) takes `time` seconds; `dt` is
/// the time since the last frame. True while it is still on its way.
pub fn approach(cur: &mut f32, target: f32, dt: f32, time: f32) -> bool {
    if reduced() || time <= 0.0 {
        *cur = target;
        return false;
    }
    let step = dt / time;
    if (*cur - target).abs() <= step {
        *cur = target;
        false
    } else {
        *cur += step * (target - *cur).signum();
        true
    }
}

/// How far a thing that started `since` seconds ago and takes `time` seconds has come, 0 to 1.
pub fn progress(since: f32, time: f32) -> f32 {
    if reduced() || time <= 0.0 {
        1.0
    } else {
        (since / time).clamp(0.0, 1.0)
    }
}

/// Cross-fades: `dst` (the new picture) becomes `old` at t = 0 and stays itself at t = 1.
/// Both are premultiplied pixels of the same size.
pub fn blend_from(dst: &mut [u8], old: &[u8], t: f32) {
    let k = (t.clamp(0.0, 1.0) * 256.0) as u32;
    if k >= 256 || dst.len() != old.len() {
        return;
    }
    for (d, o) in dst.iter_mut().zip(old) {
        *d = ((*d as u32 * k + *o as u32 * (256 - k)) >> 8) as u8;
    }
}

/// Where the travelling part of a bar whose length is not known stands, `phase` (0 to 1) of
/// its way to and fro: 0 at one end, 1 at the other, gentle at both. With less motion it does
/// not travel: it stands in the middle (the words beside it say that work goes on).
pub fn to_and_fro(phase: f32) -> f32 {
    to_and_fro_with(phase, reduced())
}

pub fn to_and_fro_with(phase: f32, reduced: bool) -> f32 {
    if reduced {
        0.5
    } else {
        0.5 - 0.5 * (phase * std::f32::consts::TAU).cos()
    }
}

/// Between two values.
pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// A value that glides to where it is sent: fast at first, settling at the end.
#[derive(Clone, Copy)]
pub struct Glide {
    from: f32,
    to: f32,
    since: std::time::Instant,
    time: f32,
}

impl Glide {
    pub fn at(v: f32) -> Glide {
        Glide { from: v, to: v, since: crate::ui::anim::now(), time: 0.0 }
    }

    /// Sends it to `v` over `time` seconds (at once when nothing is animated).
    pub fn go(&mut self, v: f32, time: f32, animate: bool) {
        if self.to == v {
            return;
        }
        *self = Glide { from: if animate { self.val() } else { v }, to: v, since: crate::ui::anim::now(), time };
    }

    pub fn val(&self) -> f32 {
        if self.time <= 0.0 || self.from == self.to {
            return self.to;
        }
        let t = crate::ui::anim::since(self.since).as_secs_f32() / self.time;
        self.from + (self.to - self.from) * ease_out(t)
    }

    pub fn busy(&self) -> bool {
        self.from != self.to && crate::ui::anim::since(self.since).as_secs_f32() < self.time
    }
}

// ---------------------------------------------------------------- the shared timings

/// A window arriving: it fades in over this and rises `RISE` units (docs/DESIGN.md, "Motion").
pub const ARRIVE_S: f32 = 0.16;
/// How far a window, a tab's content or a page travels as it arrives (design units).
pub const RISE: f32 = 8.0;
/// A window the user closes goes in this.
pub const LEAVE_S: f32 = 0.11;
/// A highlight under the pointer fades in over this ...
pub const HOVER_IN: f32 = 0.09;
/// ... and out over this, once the pointer has left it.
pub const HOVER_OUT: f32 = 0.12;
/// Content that changes in place (a tab, a page) cross-fades over this.
pub const SWAP_S: f32 = 0.18;

/// The highlight of what the pointer just left: rather than go out in one frame it fades to
/// nothing over `HOVER_OUT` from as lit as it was, while the new one fades in (each surface's own
/// `hover_a`). Kept by the shared drawing, so that every host gets it without a line of its own:
/// the drawing tells it each frame what is lit (`track`), asks how lit a thing still is (`of`)
/// and keeps asking for frames while `busy`. With less motion it is gone at once.
#[derive(Clone, Copy)]
pub struct Leave<T: Copy + PartialEq> {
    hot: Option<T>,
    hot_a: f32,
    left: Option<(T, f32, std::time::Instant)>,
}

impl<T: Copy + PartialEq> Leave<T> {
    pub const fn new() -> Leave<T> {
        Leave { hot: None, hot_a: 0.0, left: None }
    }

    /// What is lit at this frame, and how much (0 to 1).
    pub fn track(&mut self, hot: Option<T>, a: f32) {
        if hot != self.hot {
            if let Some(was) = self.hot {
                if !reduced() && self.hot_a > 0.01 {
                    self.left = Some((was, self.hot_a, now()));
                }
            }
            // (what comes back under the pointer takes over from its own fading)
            if self.left.is_some_and(|(l, ..)| Some(l) == hot) {
                self.left = None;
            }
        }
        self.hot = hot;
        self.hot_a = a;
    }

    /// How lit `item` still is as the pointer leaves it: 0 for anything else.
    pub fn of(&self, item: T) -> f32 {
        match self.left {
            Some((l, from, at)) if l == item => self.left_a(from, at),
            _ => 0.0,
        }
    }

    /// The thing being left and how lit it still is, if any.
    pub fn leaving(&self) -> Option<(T, f32)> {
        self.left.map(|(l, from, at)| (l, self.left_a(from, at))).filter(|(_, a)| *a > 0.0)
    }

    fn left_a(&self, from: f32, at: std::time::Instant) -> f32 {
        if reduced() {
            return 0.0;
        }
        let t = since(at).as_secs_f32() / HOVER_OUT;
        if t >= 1.0 { 0.0 } else { from * (1.0 - t) }
    }

    /// Still fading.
    pub fn busy(&self) -> bool {
        self.leaving().is_some()
    }

    /// Forgets it all (a window that opens again, a page that changes).
    pub fn clear(&mut self) {
        *self = Leave::new();
    }
}

/// A button held down: it shows at once (a firmer tile under it) and, let go, eases back to its
/// hover over `HOVER_IN`. Its amount is 0 to 1; a host keeps one per window.
#[derive(Clone, Copy)]
pub struct Press<T: Copy + PartialEq> {
    item: Option<T>,
    up: Option<(T, std::time::Instant)>,
}

impl<T: Copy + PartialEq> Press<T> {
    pub const fn new() -> Press<T> {
        Press { item: None, up: None }
    }

    /// The button goes down (None: nothing pressable under the pointer).
    pub fn down(&mut self, item: Option<T>) {
        self.item = item;
        self.up = None;
    }

    /// Let go (or the press is given up): it eases back.
    pub fn release(&mut self) {
        if let Some(i) = self.item.take() {
            if !reduced() {
                self.up = Some((i, now()));
            }
        }
    }

    /// What is held down now, if anything.
    pub fn held(&self) -> Option<T> {
        self.item
    }

    /// How pressed `item` looks, 0 to 1.
    pub fn of(&self, item: T) -> f32 {
        if self.item == Some(item) {
            return 1.0;
        }
        match self.up {
            Some((i, at)) if i == item && !reduced() => (1.0 - since(at).as_secs_f32() / HOVER_IN).max(0.0),
            _ => 0.0,
        }
    }

    /// Still easing back.
    pub fn busy(&self) -> bool {
        self.up.is_some_and(|(i, _)| self.of(i) > 0.0)
    }
}

/// How lit a button is with its hover (`hot`, 0 to 1) and its press (`down`, 0 to 1): a pressed
/// one is firmer than any hover (up to 1.5, which `draw::hover_tile` takes).
pub fn lit(hot: f32, down: f32) -> f32 {
    hot.max(down) + 0.5 * down
}

#[cfg(test)]
mod shared_tests {
    use super::*;

    #[test]
    fn what_the_pointer_leaves_fades_out_and_what_comes_back_takes_over() {
        test_clock(Some(1_000_000));
        let mut l: Leave<u8> = Leave::new();
        l.track(Some(1), 1.0);
        assert_eq!(l.of(1), 0.0, "nothing is left yet");
        l.track(Some(2), 0.0);
        assert!((l.of(1) - 1.0).abs() < 1e-3, "the one left starts as lit as it was");
        assert!(l.busy());
        test_clock(Some(1_000_000 + 60_000));
        assert!((l.of(1) - 0.5).abs() < 0.01, "half way at 60 ms: {}", l.of(1));
        assert_eq!(l.of(2), 0.0);
        test_clock(Some(1_000_000 + 130_000));
        assert_eq!(l.of(1), 0.0);
        assert!(!l.busy());
        // back to the one being left: it takes over from its own fading
        test_clock(Some(2_000_000));
        l.track(Some(1), 1.0);
        l.track(Some(2), 1.0);
        l.track(Some(1), 0.3);
        assert_eq!(l.of(1), 0.0);
        assert!((l.of(2) - 1.0).abs() < 1e-3);
        test_clock(None);
    }

    #[test]
    fn a_press_shows_at_once_and_eases_back_in_90_ms() {
        test_clock(Some(5_000_000));
        let mut p: Press<u8> = Press::new();
        p.down(Some(3));
        assert_eq!(p.of(3), 1.0);
        assert_eq!(p.of(4), 0.0);
        p.release();
        assert_eq!(p.held(), None);
        assert!((p.of(3) - 1.0).abs() < 1e-3);
        test_clock(Some(5_000_000 + 45_000));
        assert!((p.of(3) - 0.5).abs() < 0.01);
        test_clock(Some(5_000_000 + 95_000));
        assert_eq!(p.of(3), 0.0);
        assert!(!p.busy());
        assert!((lit(1.0, 1.0) - 1.5).abs() < 1e-6);
        assert_eq!(lit(0.4, 0.0), 0.4);
        test_clock(None);
    }

    #[test]
    fn with_less_motion_nothing_lingers() {
        test_reduced(Some(true));
        let mut l: Leave<u8> = Leave::new();
        l.track(Some(1), 1.0);
        l.track(None, 0.0);
        assert_eq!(l.of(1), 0.0);
        let mut p: Press<u8> = Press::new();
        p.down(Some(1));
        p.release();
        assert_eq!(p.of(1), 0.0);
        test_reduced(None);
    }
}
