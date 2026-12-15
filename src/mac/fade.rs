//! A window the user dismisses goes the same short way on a Mac as on Windows (win/fade.rs
//! `fade_out`): its last picture fades from where its opacity stands to nothing over `OUT_S`
//! (110 ms, easing out); meanwhile it takes no clicks and nothing of it answers the keyboard
//! (its owner has let it go), and then it is ordered out and closed. At once with less motion,
//! when it is not on screen, or when it shows nothing already. Every window still going is
//! taken away before any picture of the screen (`end_all`, from the captures), so it is never
//! in a screenshot nor in the glass of the window that opens next. Nothing waits for it.

use super::surface::Surface;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use std::cell::RefCell;
use std::time::Instant;

/// How long the way out takes (s): the shared `anim::LEAVE_S`, as on Windows.
pub const OUT_S: f32 = crate::ui::anim::LEAVE_S;

/// A window on its way out: the window, what lets it go at the end (its owner's close), since
/// when, and the opacity it set off from.
struct Going {
    /// (kept alive by `end`, which owns the window's owner until it is called)
    win: *const AnyObject,
    end: Box<dyn FnOnce()>,
    t0: Instant,
    from: f64,
    /// How long it takes (s): `OUT_S`, or the whole page's control's own `hand::LEAVE`.
    secs: f32,
}

thread_local! {
    static GOING: RefCell<Vec<Going>> = const { RefCell::new(Vec::new()) };
    static COMING: RefCell<Vec<Coming>> = const { RefCell::new(Vec::new()) };
}

/// A window on its way in (`Surface::appear`): it fades in and rises `anim::RISE` points into
/// place over `anim::ARRIVE_S`, eased by `anim::ease_out`, the shared timings and curve (as
/// win/fade.rs `Fade::step`). The window is kept here until it is there.
struct Coming {
    win: Retained<super::surface::SkyWindow>,
    t0: Instant,
    /// How far down it stands now (points), to move it by the difference.
    down: f64,
}

/// Starts a window's way in: it is shown at no opacity, `anim::RISE` points low.
pub fn arrive(win: Retained<super::surface::SkyWindow>) {
    let rise = crate::ui::anim::RISE as f64;
    unsafe {
        let f: objc2_foundation::NSRect = msg_send![&*win, frame];
        let _: () = msg_send![&*win, setAlphaValue: 0.0f64];
        // (AppKit counts upwards: lower is less)
        let _: () = msg_send![&*win, setFrameOrigin: objc2_foundation::NSPoint::new(f.origin.x, f.origin.y - rise)];
    }
    COMING.with(|c| c.borrow_mut().push(Coming { win, t0: crate::ui::anim::now(), down: rise }));
    super::start_timer(super::Timer::Fade, 1.0 / 60.0);
}

/// One frame of every window on its way in; true while one still comes.
fn arrive_frame() -> bool {
    COMING.with(|c| {
        let Ok(mut c) = c.try_borrow_mut() else { return true };
        c.retain_mut(|x| {
            let t = (crate::ui::anim::since(x.t0).as_secs_f32() / crate::ui::anim::ARRIVE_S).min(1.0);
            let e = crate::ui::anim::ease_out(t) as f64;
            let down = (1.0 - e) * crate::ui::anim::RISE as f64;
            unsafe {
                let f: objc2_foundation::NSRect = msg_send![&*x.win, frame];
                let _: () = msg_send![&*x.win, setFrameOrigin: objc2_foundation::NSPoint::new(f.origin.x, f.origin.y + (x.down - down))];
                let _: () = msg_send![&*x.win, setAlphaValue: e];
            }
            x.down = down;
            t < 1.0
        });
        !c.is_empty()
    })
}

/// The window of `surface` goes its short way out, and is closed at the end.
pub fn fade_out(surface: Surface) {
    let win = Retained::as_ptr(&surface.win) as *const AnyObject;
    fade_window(win, move || surface.close());
}

/// The same for a window whose owner closes it by itself (`end`, called at the end or at once,
/// and which must keep that window alive until then).
pub fn fade_window(win: *const AnyObject, end: impl FnOnce() + 'static) {
    fade_window_over(win, OUT_S, end)
}

/// The same over `secs` (the whole page's control leaves over `hand::LEAVE`, as on Windows).
pub fn fade_window_over(win: *const AnyObject, secs: f32, end: impl FnOnce() + 'static) {
    let (visible, from): (bool, f64) = unsafe { (msg_send![&*win, isVisible], msg_send![&*win, alphaValue]) };
    if super::settings::reduce_motion() || crate::ui::anim::reduced() || !visible || from <= 0.01 {
        end();
        return;
    }
    unsafe {
        // (it takes no clicks while it goes: they reach what is under it)
        let _: () = msg_send![&*win, setIgnoresMouseEvents: true];
    }
    GOING.with(|g| g.borrow_mut().push(Going { win, end: Box::new(end), t0: crate::ui::anim::now(), from, secs }));
    super::start_timer(super::Timer::Fade, 1.0 / 60.0);
}

/// One frame of every window on its way out; the timer stops once none is left.
pub fn frame() {
    let done: Vec<Going> = GOING.with(|g| {
        let Ok(mut g) = g.try_borrow_mut() else { return Vec::new() };
        let mut done = Vec::new();
        let mut i = 0;
        while i < g.len() {
            let t = crate::ui::anim::since(g[i].t0).as_secs_f32() / g[i].secs;
            if t >= 1.0 {
                done.push(g.remove(i));
            } else {
                let a = g[i].from * (1.0 - crate::ui::anim::ease_out(t) as f64);
                unsafe {
                    let _: () = msg_send![&*g[i].win, setAlphaValue: a];
                }
                i += 1;
            }
        }
        done
    });
    for d in done {
        (d.end)();
    }
    let coming = arrive_frame();
    if !coming && GOING.with(|g| g.try_borrow().map(|g| g.is_empty()).unwrap_or(false)) {
        super::stop_timer(super::Timer::Fade);
    }
}

/// (before a picture of the screen is taken) Every window still on its way out goes at once.
/// True when there was one.
pub fn end_all() -> bool {
    let all: Vec<Going> = GOING.with(|g| g.try_borrow_mut().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default());
    let any = !all.is_empty();
    for d in all {
        (d.end)();
    }
    if any && COMING.with(|c| c.try_borrow().map(|c| c.is_empty()).unwrap_or(false)) {
        super::stop_timer(super::Timer::Fade);
    }
    any
}

/// For the live test: how many windows are on their way out.
pub fn going() -> usize {
    GOING.with(|g| g.try_borrow().map(|g| g.len()).unwrap_or(0))
}
