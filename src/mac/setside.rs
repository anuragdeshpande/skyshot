//! The live preview of Settings > Appearance on a Mac: the window it is shown in. What it
//! shows is the shared ui/setlive.rs; here is the window, beside the Settings window on the
//! side of the screen that has room, as a child of it (AppKit moves it with the Settings
//! window and keeps it above it). It never takes the keyboard, and a click on it leaves
//! Skyshot and the keyboard where they are.
//!
//! It slides out from under the Settings window's edge: the window is as wide as has come
//! out, and its view is shifted (its bounds' origin) so that the part of the picture that has
//! come out is what shows. The picture itself is drawn whole each frame into the buffer, at
//! the Settings window's scale, and only the part that changed is shown again.
//!
//! Frames come from the Settings window's frame timer (a display link: `super::start_timer`)
//! for as long as `frame` says the preview wants them, and not at all once it is at rest or
//! gone. When the Settings window closes, the window goes with it.

use super::capture;
use super::surface::{Ev, Kind, SkyWindow, Surface, NONACTIVATING};
use crate::glass;
use crate::ui::anim;
use crate::ui::setlive;
use crate::ui::settings::{opt_of, shown_height, View, H, LOOK_TAB, M};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::cell::Cell;
use tiny_skia::Pixmap;

/// The window of the live preview.
pub struct Side {
    surface: Surface,
    /// The blurred screen behind the panel, for its glass (none without the right to see the
    /// screen: the glass is then plain).
    bd: Option<Pixmap>,
    /// On the right of the Settings window (else on its left), and how wide the panel is
    /// (points).
    right: bool,
    w: f32,
    /// On screen, as a child of the Settings window.
    shown: bool,
    /// Let go where it belongs on the other side or at another width: it slides back first,
    /// and comes out again there (as on Windows: win/settings.rs `resit`).
    resit: bool,
    /// How many columns of it showed and how solid it was, as last put on screen.
    put: Option<(i32, u8)>,
}

impl Drop for Side {
    fn drop(&mut self) {
        unsafe {
            let parent: Option<Retained<AnyObject>> = msg_send![&*self.surface.win, parentWindow];
            if let Some(p) = parent {
                let _: () = msg_send![&*p, removeChildWindow: &*self.surface.win];
            }
        }
        self.surface.close();
    }
}

/// Goes with the Settings window that closes: its short way out when it stands out whole, at
/// once when it is still sliding (fade.rs).
pub fn leave(side: Side) {
    let whole = side.shown && side.put.map(|(vis, _)| vis >= side.surface.w).unwrap_or(false);
    if whole {
        let win = Retained::as_ptr(&side.surface.win) as *const AnyObject;
        super::fade::fade_window(win, move || drop(side));
    }
}

/// For the test: what came of the frame timer and of the preview's window since last reset,
/// to tell apart a frame timer that does not tick, ticks that find the window busy, and a
/// preview that is not drawn although frames come.
#[derive(Clone, Copy, Default, Debug)]
pub struct Counts {
    /// Ticks of the Settings frame timer.
    pub ticks: u32,
    /// Of them, those that found the window busy (nothing drawn), and those where the window
    /// itself moved (all of it drawn).
    pub busy: u32,
    pub own: u32,
    /// Frames the preview was drawn for.
    pub drawn: u32,
    /// Pointer events from the preview's window (a real pointer on it ends a play).
    pub pointer: u32,
    /// Times its window was made (each with a new picture of the screen for its glass).
    pub made: u32,
}

thread_local! {
    static COUNTS: Cell<Counts> = const { Cell::new(Counts { ticks: 0, busy: 0, own: 0, drawn: 0, pointer: 0, made: 0 }) };
}

/// Counts something for the test (`Counts`).
pub fn count(f: impl FnOnce(&mut Counts)) {
    COUNTS.with(|c| {
        let mut n = c.get();
        f(&mut n);
        c.set(n);
    });
}

/// For the test: what was counted since the last call, and counting anew.
fn counted() -> Counts {
    COUNTS.with(|c| c.replace(Counts::default()))
}

/// Where the preview stands with `room_l` and `room_r` points free beside the Settings
/// window: the right when it has room for all of it, else the side with more room; None when
/// neither has room for the least of it. As on Windows.
fn pick(room_l: f32, room_r: f32) -> Option<(bool, f32)> {
    match (setlive::width(room_l), setlive::width(room_r)) {
        (_, Some(w)) if w >= setlive::WIDE || room_r >= room_l => Some((true, w)),
        (Some(w), _) => Some((false, w)),
        (None, Some(w)) => Some((true, w)),
        _ => None,
    }
}

/// The side of the Settings window `parent` the preview stands on, and how wide it is there,
/// by the room on the screen the window is on (without the menu bar and the Dock).
fn place(parent: &SkyWindow) -> Option<(bool, f32)> {
    unsafe {
        let f: NSRect = msg_send![parent, frame];
        let screen: Option<Retained<AnyObject>> = msg_send![parent, screen];
        // (a window not yet on screen may have none: the screen its middle is on)
        let screen = screen.or_else(|| {
            let (cx, cy) = (f.origin.x + f.size.width / 2.0, f.origin.y + f.size.height / 2.0);
            let all: Retained<objc2_foundation::NSArray<AnyObject>> = msg_send![objc2::class!(NSScreen), screens];
            (0..all.count()).map(|i| all.objectAtIndex(i)).find(|sc| {
                let r: NSRect = msg_send![&**sc, frame];
                cx >= r.origin.x && cx < r.origin.x + r.size.width && cy >= r.origin.y && cy < r.origin.y + r.size.height
            })
        });
        let vis: NSRect = msg_send![&*screen?, visibleFrame];
        // (the Settings panel's own edges: its window has room for its shadow round it)
        let (l, r) = (f.origin.x + M as f64, f.origin.x + f.size.width - M as f64);
        pick((l - vis.origin.x) as f32, (vis.origin.x + vis.size.width - r) as f32)
    }
}

/// The preview's window beside the Settings window `parent`, `w` points wide, with the
/// blurred screen behind it for its glass. Not on screen yet.
fn make(parent: &Surface, right: bool, w: f32) -> Option<Side> {
    let s = parent.scale;
    let (ww, wh) = ((setlive::GAP + w + M) as f64, (H + 2.0 * M) as f64);
    let main_h = capture::screens().first().map(|sc| sc.h)?;
    let (pf, level): (NSRect, isize) = unsafe { (msg_send![&*parent.win, frame], msg_send![&*parent.win, level]) };
    // (from the top-left of the main screen, as Surface counts)
    let (px, py) = (pf.origin.x, main_h - (pf.origin.y + pf.size.height));
    let x = if right { px + pf.size.width - M as f64 } else { px + M as f64 - ww };
    let surface = Surface::new_styled(Kind::SettingsLive, x, py, ww, wh, s, level, false, false, NONACTIVATING)?;
    // (the panel's own place in its window: after the gap on the right, after the shadow's
    // room on the left)
    let gx = x + if right { setlive::GAP } else { M } as f64;
    let (pw, ph) = ((w as f64 * s) as i32, (H as f64 * s) as i32);
    let bd = capture::allowed()
        .then(|| capture::capture_points(gx, py + M as f64, w as f64, H as f64))
        .flatten()
        .and_then(|(bw, bh, px)| glass::backdrop(&px, bw as usize, bh as usize, 0, 0, pw, ph));
    count(|c| c.made += 1);
    Some(Side { surface, bd, right, w, shown: false, resit: false, put: None })
}

impl Side {
    /// Puts the window where `vis` of its columns show, against the Settings window's edge:
    /// the window as wide as that, its view shifted so that those columns are what it shows.
    fn put_at(&self, parent: &Surface, vis: i32) {
        let s = self.surface.scale;
        let (lw, lh) = (self.surface.w, self.surface.h);
        let from = if self.right { lw - vis } else { 0 };
        let (vw, h) = (vis as f64 / s, lh as f64 / s);
        unsafe {
            let pf: NSRect = msg_send![&*parent.win, frame];
            let x = if self.right { pf.origin.x + pf.size.width - M as f64 } else { pf.origin.x + M as f64 - vw };
            // (AppKit counts from the bottom: the tops are level)
            let frame = NSRect::new(NSPoint::new(x, pf.origin.y + pf.size.height - h), NSSize::new(vw, h));
            let _: () = msg_send![&*self.surface.win, setFrame: frame, display: false];
            let _: () = msg_send![&*self.surface.view, setFrameSize: NSSize::new(vw, h)];
            let _: () = msg_send![&*self.surface.view, setBoundsOrigin: NSPoint::new(from as f64 / s, 0.0)];
        }
    }

    /// On screen, above the Settings window and moved with it. Not while the Settings window
    /// is not on screen itself (it is drawn once before it shows): false, and it is put there
    /// at the next frame.
    fn attach(&mut self, parent: &Surface) -> bool {
        unsafe {
            let visible: bool = msg_send![&*parent.win, isVisible];
            if !visible {
                return false;
            }
            // (NSWindowAbove)
            let _: () = msg_send![&*parent.win, addChildWindow: &*self.surface.win, ordered: 1isize];
        }
        self.surface.show(false);
        self.shown = true;
        true
    }

    /// Off screen; nothing of it is kept on show.
    fn hide(&mut self, parent: &Surface) {
        unsafe {
            let _: () = msg_send![&*parent.win, removeChildWindow: &*self.surface.win];
            let _: () = msg_send![&*self.surface.win, orderOut: std::ptr::null::<AnyObject>()];
        }
        (self.shown, self.put) = (false, None);
    }

    /// Draws the preview and shows as much of it as has slid out (`out`, 0 to 1), as solid as
    /// the Settings window (`fade`) and the slide say.
    fn show(&mut self, parent: &Surface, out: f32, hh: f32, fade: f32) {
        let s = parent.scale as f32;
        let (lw, lh) = (self.surface.w, self.surface.h);
        let drew = setlive::draw(&mut self.surface.buf, lw, lh, s, self.right, self.w, hh, self.bd.as_ref());
        // (the part that changed, when only the picture did)
        let part = setlive::drew_part();
        count(|c| c.drawn += 1);
        let vis = ((anim::ease_out(out) * lw as f32).round() as i32).clamp(1, lw);
        let alpha = ((out * 3.0).min(1.0) * fade * 255.0) as u8;
        let put = (vis, alpha);
        let moved = self.put != Some(put);
        if moved {
            self.put_at(parent, vis);
            self.surface.set_alpha(alpha);
        }
        if !self.shown && !self.attach(parent) {
            // (placed again when it is put on screen)
            self.put = None;
            return;
        }
        // (shown again only where its picture changed; all of it where it moved, its view
        // being shifted anew)
        match (moved, drew, part) {
            (true, _, _) | (_, true, None) => self.surface.invalidate(None),
            (false, true, Some([l, t, r, b])) => self.surface.invalidate(Some((l, t, r, b))),
            _ => {}
        }
        self.put = Some(put);
    }
}

/// One frame of the live preview beside the Settings window `parent`, which shows `view` and
/// has faded in `fade` (0 to 1): made when the Appearance tab is first shown where the
/// screen has room beside the window, slid out from the window's edge (and back on another
/// tab), and drawn. True while it wants more frames.
///
/// Whenever it is not there (another tab once it has slid back, no room beside the window,
/// no window for it) nothing of it plays or is pointed at any more, it is off screen, and it
/// asks for no frames.
///
/// While the Settings window is `dragging` the preview keeps its side and width and only goes
/// with it (worked out anew for every point of a drag, it was made anew each time, with a new
/// picture of the screen, and flickered). Let go where it belongs elsewhere, it slides back on
/// its own side and comes out again on the new one. As on Windows (win/settings.rs
/// `render_side`).
pub fn frame(side: &mut Option<Side>, parent: &Surface, view: &View, fade: f32, dragging: bool) -> bool {
    let mut want = setlive::LIVE_HERE && view.tab == LOOK_TAB;
    let mut place = place(&parent.win);
    let mut gone = false;
    if let Some(sd) = side.as_mut() {
        let kept = Some((sd.right, sd.w));
        if dragging || sd.resit {
            place = kept;
        } else if place != kept && sd.shown {
            sd.resit = true;
            place = kept;
        } else if place != kept {
            gone = true;
        }
    }
    // (made anew where the window was moved to where another side or width is called for)
    if gone {
        *side = None;
    }
    let resit = side.as_ref().map(|sd| sd.resit).unwrap_or(false);
    if resit {
        want = false;
    }
    let s = parent.scale as f32;
    let out = setlive::shown(want && place.is_some());
    let there = match place {
        Some((right, w)) if want || out > 0.0 => {
            // (what the pointer is on in the Settings window plays in the picture)
            setlive::point(if want { view.hover.and_then(opt_of) } else { None }, s);
            if side.is_none() {
                *side = make(parent, right, w);
            }
            match side.as_mut() {
                Some(sd) => {
                    sd.show(parent, out, shown_height(view, s), fade);
                    true
                }
                None => false,
            }
        }
        _ => false,
    };
    if !there {
        setlive::rest();
    }
    let more = there && setlive::animating();
    if !more {
        if let Some(sd) = side.as_mut().filter(|sd| sd.shown && !(want && place.is_some())) {
            sd.hide(parent);
        }
    }
    // (slid back for a new place: it is made there and slides out again at once)
    if resit && !more {
        *side = None;
        return frame(side, parent, view, fade, dragging);
    }
    more
}

/// What happened in the preview's window. True when a frame is due: the pointer tries the
/// menu in the picture (a click there is nobody's).
pub fn event(side: &mut Side, ev: Ev) -> bool {
    match ev {
        Ev::Draw(dirty) => {
            side.surface.blit(dirty);
            false
        }
        Ev::MouseMove(x, y) => {
            count(|c| c.pointer += 1);
            setlive::pointer(Some((x, y)));
            true
        }
        Ev::Exited => {
            setlive::pointer(None);
            true
        }
        _ => false,
    }
}

/// For the test: the preview's window as it is.
pub fn window(side: &Side) -> Retained<SkyWindow> {
    side.surface.win.clone()
}

/// For the test: what the preview's window is, against the Settings window `parent`.
pub fn probe(parent: &Surface, side: Option<&Side>) -> String {
    let Some(sd) = side else { return "no preview window".into() };
    unsafe {
        let win = &*sd.surface.win;
        let visible: bool = msg_send![win, isVisible];
        let key: bool = msg_send![win, isKeyWindow];
        let can_key: bool = msg_send![win, canBecomeKeyWindow];
        let up: Option<Retained<AnyObject>> = msg_send![win, parentWindow];
        let child = up.map(|p| Retained::as_ptr(&p) as *const u8 == Retained::as_ptr(&parent.win) as *const u8).unwrap_or(false);
        let (f, pf): (NSRect, NSRect) = (msg_send![win, frame], msg_send![&*parent.win, frame]);
        let backing: f64 = msg_send![win, backingScaleFactor];
        let bounds: NSRect = msg_send![&*sd.surface.view, bounds];
        // (against the Settings window's edge, where its shadow's room begins, tops level)
        let edge = if sd.right { f.origin.x - (pf.origin.x + pf.size.width - M as f64) } else { (pf.origin.x + M as f64) - (f.origin.x + f.size.width) };
        let top = (f.origin.y + f.size.height) - (pf.origin.y + pf.size.height);
        let full = (setlive::GAP + sd.w + M) as f64;
        let px_ok = sd.surface.w == (full * sd.surface.scale).round() as i32 && sd.surface.h == ((H + 2.0 * M) as f64 * sd.surface.scale).round() as i32;
        format!(
            "visible {visible}, key {key} (can be {can_key}), child of Settings {child}, on the {} {} points wide, beside {} (edge {edge:.1}, top {top:.1}), window {:.0} x {:.0} points showing from {:.0}, buffer {} x {} px at scale {} (screen {backing}), scale right {}",
            if sd.right { "right" } else { "left" },
            sd.w,
            edge.abs() < 0.01 && top.abs() < 0.01,
            f.size.width,
            f.size.height,
            bounds.origin.x,
            sd.surface.w,
            sd.surface.h,
            sd.surface.scale,
            px_ok && (sd.surface.scale - backing).abs() < 0.01,
        )
    }
}

/// For the test: whether the screen is locked (the display link hardly ticks then), by the
/// session's own word.
fn screen_locked() -> Option<bool> {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGSessionCopyCurrentDictionary() -> super::ffi::Ref;
    }
    unsafe {
        let d = CGSessionCopyCurrentDictionary();
        if d.is_null() {
            return None;
        }
        // (a CFDictionary is an NSDictionary)
        let dict = &*(d as *const AnyObject);
        let v: Option<Retained<AnyObject>> = msg_send![dict, objectForKey: &*objc2_foundation::NSString::from_str("CGSSessionScreenIsLocked")];
        let locked = v.map(|v| msg_send![&*v, boolValue]).unwrap_or(false);
        super::ffi::CFRelease(d);
        Some(locked)
    }
}

/// For the test: which screen the pointer is on and which the Settings window is on (from 0,
/// as NSScreen lists them), with how many frames a second each shows at most. The frame timer
/// is a display link of the screen under the pointer (`super::start_timer`).
fn screens() -> String {
    unsafe {
        let all: Retained<objc2_foundation::NSArray<AnyObject>> = msg_send![objc2::class!(NSScreen), screens];
        let p: NSPoint = msg_send![objc2::class!(NSEvent), mouseLocation];
        let mut out = format!("{} screen(s)", all.count());
        let under = (0..all.count()).find(|&i| {
            let r: NSRect = msg_send![&*all.objectAtIndex(i), frame];
            p.x >= r.origin.x && p.x < r.origin.x + r.size.width && p.y >= r.origin.y && p.y < r.origin.y + r.size.height
        });
        let settings = super::settings::test_screen();
        for (what, i) in [("pointer", under), ("Settings", settings)] {
            match i.filter(|&i| i < all.count()) {
                Some(i) => {
                    let most: isize = msg_send![&*all.objectAtIndex(i), maximumFramesPerSecond];
                    out += &format!(", {what} on #{i} (up to {most} a second)");
                }
                None => out += &format!(", {what} on none"),
            }
        }
        out
    }
}

/// For the test: what keeps the frame timer on or off.
fn why() -> String {
    let (own, side, ticking) = super::settings::test_state().unwrap_or((false, false, false));
    format!(
        "frame timer {} (window ticking {ticking}); window moving {own} (update check {}, options or presets moving {}, presets {}), preview moving {side} (now {})",
        if super::timer_on(super::Timer::SettingsFrame) { "on" } else { "off" },
        crate::update::checking(),
        crate::ui::settings::animating(),
        crate::ui::preview::presets_moving(),
        setlive::animating(),
    )
}

/// For the drag test: the preview's side, width, whether it is on screen and on its way back
/// for a new place.
pub fn state(side: &Side) -> (bool, f32, bool, bool) {
    (side.right, side.w, side.shown, side.resit)
}

/// `SKYSHOT_SIDE_DRAG_TEST=1`: Settings opened on Appearance with its preview out, then
/// dragged 400 points to the right in steps of 16 (as a drag by its title moves it, the
/// pointer left alone), to where the preview belongs on the left; then let go. The log says
/// ("side drag: ...") how often the preview's window was made during the drag (it must not
/// be: it keeps its side and width and goes with the window) and, once let go, how it slides
/// back on the right and comes out on the left (made once more). Then Skyshot quits.
pub fn drag_test() {
    use super::{later, log, settings};
    settings::open(Some(LOOK_TAB));
    later(1.2, || {
        log(&format!("side drag: before: {:?}", settings::test_side_state()));
        let _ = counted();
        fn step(n: u32) {
            if n < 25 {
                settings::test_drag_step(16.0, true);
                if n % 6 == 0 {
                    log(&format!("side drag: step {n}: {:?}", settings::test_side_state()));
                }
                super::later(0.016, move || step(n + 1));
                return;
            }
            log(&format!("side drag: dragged; made during the drag {} (0 is right): {:?}", counted().made, settings::test_side_state()));
            settings::test_drag_step(0.0, false);
            fn watch(t: u32) {
                log(&format!("side drag: {} ms after letting go: {:?}, made {}", t * 50, settings::test_side_state(), COUNTS.with(|c| c.get().made)));
                if t < 16 {
                    super::later(0.05, move || watch(t + 1));
                }
            }
            watch(0);
        }
        step(0);
    });
    later(3.2, || {
        settings::close();
        super::quit();
    });
}

/// `SKYSHOT_SETTINGS_LIVE_TEST=1`: Settings opened on Appearance, the preview beside it looked
/// at, the frames counted while an option plays, another tab (it hides and stops), the
/// presets, the size's slider by its keys, a preset's picture played and left on its tab, and
/// Settings closed (the preview goes too); then Skyshot quits. The log says each step
/// ("settings live: ..."), and with the frames what came of the frame timer (`Counts`), the
/// screens, less motion and a locked screen, to tell their causes apart. The settings are put
/// back as they were before it ends.
pub fn test() {
    use super::{later, log, settings};
    use crate::config;
    use crate::ui::settings::{Item, Opt, MENUS, PRESETS_TAB};
    let before = config::get();
    log(&format!("settings live: less motion {}, screen locked {:?}", anim::reduced(), screen_locked()));
    settings::open(Some(LOOK_TAB));
    later(0.8, || {
        log(&format!("settings live: on Appearance: {}", settings::test_side().map(|(p, _)| p).unwrap_or_else(|| "Settings not open".into())));
        log(&format!("settings live: {}", screens()));
        // (an option pointed at plays in the preview: frames come for as long)
        let _ = counted();
        settings::test_focus(None, Some(Item::Row(Opt::Look)));
        log(&format!("settings live: Look pointed at: {}", why()));
    });
    later(1.3, || log(&format!("settings live: Look half a second on: {}", why())));
    later(1.8, || {
        let n = counted();
        log(&format!(
            "settings live: in 1 s while Look plays: {} frame timer ticks ({} found the window busy, {} with its own motion), preview drawn {} times, {} pointer events on it; screen locked {:?}",
            n.ticks, n.busy, n.own, n.drawn, n.pointer, screen_locked()
        ));
        settings::test_focus(None, None);
        settings::test_click(Item::Tab(0));
    });
    later(2.6, || {
        let _ = counted();
        log(&format!("settings live: on General: {}", settings::test_side().map(|(p, _)| p).unwrap_or_else(|| "Settings not open".into())));
    });
    later(3.1, || {
        let n = counted();
        log(&format!("settings live: on General, in 0.5 s: {} ticks, preview drawn {} times; {}", n.ticks, n.drawn, why()));
        for i in 0..config::PRESETS.len() {
            settings::test_click(Item::Preset(i as u8));
            let c = config::get();
            log(&format!("settings live: preset {} -> menu {} ({}), preset now {:?}", config::PRESETS[i].name, c.capture_menu, MENUS[c.capture_menu.min(2) as usize], crate::ui::settings::preset_now()));
        }
    });
    later(3.4, || {
        settings::test_click(Item::Tab(LOOK_TAB));
        settings::test_focus(Some(Item::MenuSize), None);
        let size = || config::get().menu_size;
        let start = size();
        let (r, tab) = settings::test_key(124, false, false);
        let right = size();
        let _ = settings::test_key(124, false, false);
        let twice = size();
        let _ = settings::test_key(123, false, false);
        let left = size();
        let _ = settings::test_key(119, false, false);
        let end = size();
        let _ = settings::test_key(115, false, false);
        let home = size();
        log(&format!("settings live: size slider {start}, Right {right}, Right {twice}, Left {left}, End {end}, Home {home}; still reached {r:?} on tab {tab} (Appearance {LOOK_TAB})"));
        // (each kind of menu keeps its own size: another kind and back)
        let kind = config::get().capture_menu;
        settings::test_click(Item::Menu((kind + 1) % 3));
        let other = size();
        settings::test_click(Item::Menu(kind));
        log(&format!("settings live: kind {kind} size {home}, kind {} size {other}, back to kind {kind}: size {}", (kind + 1) % 3, size()));
        // (a preset's picture set playing, and its tab left at once)
        settings::test_click(Item::Tab(PRESETS_TAB));
        settings::test_focus(None, Some(Item::Preset(1)));
        log(&format!("settings live: Premium pointed at on Presets: presets moving {}", crate::ui::preview::presets_moving()));
        settings::test_focus(None, None);
        settings::test_click(Item::Tab(0));
    });
    later(4.4, || log(&format!("settings live: Presets left for General 1 s ago: {}", why())));
    later(4.6, move || {
        config::update(|c| *c = before.clone());
        let win = settings::test_side().and_then(|(_, w)| w);
        settings::test_click(Item::Close);
        let gone = win
            .map(|w| unsafe {
                let visible: bool = msg_send![&*w, isVisible];
                let up: Option<Retained<AnyObject>> = msg_send![&*w, parentWindow];
                format!("visible {visible}, still a child {}", up.is_some())
            })
            .unwrap_or_else(|| "there was no preview window".into());
        log(&format!("settings live: closed: Settings open {}; preview window {gone}; {}", settings::is_open(), why()));
    });
    later(5.1, super::quit);
}
