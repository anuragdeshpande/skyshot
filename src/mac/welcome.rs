//! The first-run welcome on a Mac. What it shows is the shared ui/welcome.rs; what its
//! switches, themes and folder do is what the panel's rows do (flyout.rs). Here: the window,
//! the mouse and keys, "Try it now" (the welcome steps aside for one capture and comes back on
//! the next step), the permissions step (looked at once a second), and its motion.
//!
//! A permission given in System Settings may count only once Skyshot starts again. To tell
//! that apart, a fresh copy of Skyshot is asked (`--access-probe`): what it sees is what a
//! restart would see.
#![cfg_attr(feature = "appstore", allow(unused_imports))]

use super::capture;
use super::ffi::*;
use super::flyout;
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT};
use crate::config;
use crate::glass;
use crate::ui::anim;
use crate::ui::welcome::{draw, items, key, knob_targets, pages, pick, Access, Item, Key, Page, Press, View, H, HEAD, M, W};
use objc2::msg_send;
use objc2_foundation::{NSPoint, NSRect};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Instant;
use tiny_skia::Pixmap;

struct Win {
    surface: Surface,
    bd: Option<Pixmap>,
    s: f32,
    view: View,
    last: Instant,
    /// How far the window has faded in, 0 to 1.
    shown: f32,
    /// How far down (points) the window stands while it rises into place as it fades in.
    risen: f64,
    /// The picture before the step changed, how far the new one has come over it, and the
    /// direction of travel (1 forward, -1 back).
    old: Option<Vec<u8>>,
    cross: f32,
    dir: f32,
    ticking: bool,
    /// "Try it now" is on: the window is hidden until the capture it opened has been open and
    /// has ended (or did not open within a few seconds).
    trying: bool,
    tried_open: bool,
    try_at: Instant,
    /// Dragging by the header: where the pointer and the window were when it began.
    drag: Option<((f64, f64), NSPoint)>,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
}

/// What the last fresh copy saw (bit 0 Screen Recording, bit 1 Paste from Other Apps), and
/// whether one is being asked now.
static PROBED: AtomicU8 = AtomicU8::new(0);
static PROBING: AtomicBool = AtomicBool::new(false);

/// What this running copy sees of each permission.
/// (In the Mac App Store build the rows are Screen Recording and Paste from Other Apps: no
/// Accessibility. The third place is then unused.)
fn here() -> [bool; 3] {
    #[cfg(not(feature = "appstore"))]
    return [capture::allowed(), unsafe { CGPreflightPostEventAccess() || AXIsProcessTrusted() }, super::clip::access() == super::clip::Access::Allowed];
    #[cfg(feature = "appstore")]
    return [capture::allowed(), super::clip::access() == super::clip::Access::Allowed, true];
}

/// The permissions as the step shows them: given and counting, given but waiting for a
/// restart, or not given.
fn access_now() -> [Access; 3] {
    let h = here();
    let p = PROBED.load(Ordering::SeqCst);
    #[cfg(not(feature = "appstore"))]
    let fresh = [p & 1 != 0, h[1], p & 2 != 0];
    #[cfg(feature = "appstore")]
    let fresh = [p & 1 != 0, p & 2 != 0, true];
    std::array::from_fn(|i| {
        if h[i] {
            Access::Granted
        } else if fresh[i] {
            Access::NeedsRestart
        } else {
            Access::Needs
        }
    })
}

/// Asks a fresh copy of Skyshot what it sees, on a thread of its own (its answer is read on
/// the next look).
fn probe() {
    if PROBING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        if let Ok(me) = std::env::current_exe() {
            if let Some(t) = probe_output(&me) {
                let mut bits = 0u8;
                if t.contains("screen") {
                    bits |= 1;
                }
                if t.contains("paste") {
                    bits |= 2;
                }
                PROBED.store(bits, Ordering::SeqCst);
            }
        }
        PROBING.store(false, Ordering::SeqCst);
    });
}

/// Runs the fresh copy and reads what it says; one that does not answer within three seconds
/// is stopped and counts as no answer.
fn probe_output(me: &std::path::Path) -> Option<String> {
    use std::io::Read;
    let mut child = std::process::Command::new(me).arg("--access-probe").stdout(std::process::Stdio::piped()).spawn().ok()?;
    let t0 = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t0.elapsed().as_secs() < 3 => std::thread::sleep(std::time::Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    Some(out)
}

/// `skyshot --access-probe`: says what this new process is allowed (for the welcome's
/// permissions step), and leaves.
pub fn access_probe() {
    let h = here();
    let mut out = String::new();
    if h[0] {
        out.push_str("screen ");
    }
    if h[2] {
        out.push_str("paste ");
    }
    println!("{}", out.trim());
}

impl Win {
    /// Moves what is moving by the time since the last frame, draws, and shows. Asks for
    /// frames while anything still moves.
    fn render(&mut self) {
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        let mut moving = false;
        for (k, t) in self.view.knobs.iter_mut().zip(knob_targets()) {
            moving |= anim::approach(k, t, dt, 0.14);
        }
        moving |= anim::approach(&mut self.view.hover_a, 1.0, dt, anim::HOVER_IN);
        moving |= anim::approach(&mut self.shown, 1.0, dt, anim::ARRIVE_S);
        moving |= anim::approach(&mut self.cross, 1.0, dt, 0.22);
        moving |= anim::approach(&mut self.view.dot, self.view.page as f32, dt, 0.2);
        // (a check mark pops when its permission is given; it goes at once when taken away)
        for i in 0..3 {
            if self.view.access[i] == Access::Needs {
                self.view.pop[i] = 0.0;
            } else {
                moving |= anim::approach(&mut self.view.pop[i], 1.0, dt, 0.26);
            }
        }
        self.view.slide = self.dir * 24.0 * (1.0 - anim::ease_out(self.cross));
        if anim::reduced() {
            self.view.time = 100.0;
        } else {
            self.view.time += dt;
            moving |= self.view.moving();
        }
        let (lw, lh) = (self.surface.w, self.surface.h);
        draw(&mut self.surface.buf, lw, lh, self.s, &self.view, self.bd.as_ref());
        // (the menu step's small pictures begin to move while they are drawn: asked again)
        if !anim::reduced() {
            moving |= self.view.moving();
        }
        if self.cross < 1.0 {
            if let Some(old) = &self.old {
                anim::blend_from(&mut self.surface.buf, old, anim::ease_out(self.cross));
            }
        } else {
            self.old = None;
        }
        unsafe {
            let _: () = msg_send![&*self.surface.win, setAlphaValue: anim::ease_out(self.shown) as f64];
        }
        // (it rises `anim::RISE` points into place as it fades in, as on Windows)
        let rise = ((1.0 - anim::ease_out(self.shown)) * anim::RISE) as f64;
        if (rise - self.risen).abs() > 0.01 {
            self.surface.shift(0.0, rise - self.risen);
            self.risen = rise;
        }
        self.surface.invalidate(None);
        if moving && !self.ticking {
            super::start_timer(super::Timer::WelcomeFrame, 0.015);
            self.ticking = true;
        } else if !moving && self.ticking {
            super::stop_timer(super::Timer::WelcomeFrame);
            self.ticking = false;
        }
    }

    fn item_at(&self, mx: i32, my: i32) -> Option<Item> {
        let (x, y) = (mx as f32 / self.s - M, my as f32 / self.s - M);
        // (the content may still be sliding: its items are where they will be)
        let mut v = self.view.clone();
        v.slide = 0.0;
        items(&v, self.s).into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }

    fn go(&mut self, page: usize) {
        if page == self.view.page || page >= pages().len() {
            return;
        }
        // (the picture as it is now stays under the new step while that comes in)
        self.old = Some(self.surface.buf.clone());
        self.cross = 0.0;
        self.dir = if page > self.view.page { 1.0 } else { -1.0 };
        self.view.page = page;
        self.view.time = 0.0;
        self.view.hover = None;
        self.view.warn = false;
        // (the keyboard's place was on a part of the step that is gone)
        self.view.focus = None;
        self.render();
    }

    /// The blurred screen behind the window, as it is now (the window must not be showing).
    fn take_backdrop(&mut self) {
        let frame: NSRect = unsafe { msg_send![&*self.surface.win, frame] };
        let main_h = capture::screens().first().map(|s| s.h).unwrap_or(0.0);
        let m = M as f64;
        let (x, y) = (frame.origin.x + m, main_h - (frame.origin.y + frame.size.height) + m);
        let (pw, ph) = ((W * self.s) as i32, (H * self.s) as i32);
        self.bd = capture::allowed()
            .then(|| capture::capture_points(x, y, W as f64, H as f64))
            .flatten()
            .and_then(|(bw, bh, px)| glass::backdrop(&px, bw as usize, bh as usize, 0, 0, pw, ph));
    }

    /// One step on (`by` 1) or back (-1): past the last one, Done.
    fn step(&mut self, by: i32) -> Act {
        // (on the permissions step without Screen Recording, Next first says what that means)
        if by > 0 && self.view.current() == Page::Access && self.view.access[0] == Access::Needs && !self.view.warn {
            self.view.warn = true;
            self.render();
            return Act::None;
        }
        let p = self.view.page as i32 + by;
        if p < 0 {
            Act::None
        } else if p as usize >= pages().len() {
            Act::Finish
        } else {
            Act::Go(p as usize)
        }
    }
}

pub fn is_open() -> bool {
    WIN.with(|w| w.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// Opens the welcome in the middle of the screen the pointer is on, on its first step (or on
/// `page`: after a restart for a permission, the permissions step). Open already, it comes to
/// the front.
pub fn open(page: usize) {
    super::settings::sync_motion();
    if is_open() {
        WIN.with(|c| {
            if let Ok(g) = c.try_borrow() {
                if let Some(w) = g.as_ref() {
                    w.surface.show(true);
                }
            }
        });
        return;
    }
    // (from here on the settings file exists: the welcome shows by itself only once)
    config::update(|_| {});
    anim::set_reduced(super::settings::reduce_motion());
    let (mx, my) = capture::mouse();
    let Some(screen) = capture::screen_at(mx, my) else { return };
    let (vx, vy, vw, vh) = screen.visible;
    let (x, y) = (vx + (vw - W as f64) / 2.0, vy + (vh - H as f64) / 2.0);
    let m = M as f64;
    let Some(surface) = Surface::new(Kind::Welcome, x - m, y - m, W as f64 + 2.0 * m, H as f64 + 2.0 * m, screen.scale, LEVEL_FLOAT, true, false) else { return };
    let mut view = View::new();
    view.page = page.min(pages().len() - 1);
    view.dot = view.page as f32;
    view.access = access_now();
    for i in 0..3 {
        view.pop[i] = if view.access[i] == Access::Needs { 0.0 } else { 1.0 };
    }
    let shown = if anim::reduced() { 1.0 } else { 0.0 };
    let mut w = Win { surface, bd: None, s: screen.scale as f32, view, last: Instant::now(), shown, risen: 0.0, old: None, cross: 1.0, dir: 1.0, ticking: false, trying: false, tried_open: false, try_at: Instant::now(), drag: None };
    w.take_backdrop();
    w.render();
    w.surface.show(true);
    let on_access = w.view.current() == Page::Access;
    WIN.with(|c| *c.borrow_mut() = Some(w));
    if on_access {
        probe();
    }
    // (the permissions, and whether a capture "Try it now" opened has ended)
    super::start_timer(super::Timer::Welcome, 1.0);
}

pub fn close() {
    super::stop_timer(super::Timer::Welcome);
    super::stop_timer(super::Timer::WelcomeFrame);
    if let Some(w) = WIN.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        // (its short way out: fade.rs)
        super::fade::fade_out(w.surface);
    }
}

/// Draws the window again, when it is open and not stepped aside.
pub fn refresh() {
    WIN.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(w) = g.as_mut().filter(|w| !w.trying) {
                w.render();
            }
        }
    });
}

/// The frame timer: draws while something moves.
pub fn frame() {
    refresh();
}

/// The slow timer: the permissions (and a fresh copy's view of them), the switches, and the
/// end of a capture "Try it now" opened.
pub fn watch() {
    let act = WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return Act::None };
        let Some(w) = g.as_mut() else { return Act::None };
        if w.trying {
            let busy = super::overlay::is_open() || super::rec::active() || super::scroll::active();
            if busy {
                w.tried_open = true;
                return Act::None;
            }
            // (back only once the capture was really there and is gone, or never came)
            let back = w.tried_open || w.try_at.elapsed().as_secs_f32() > 5.0;
            return if back { Act::Return } else { Act::None };
        }
        let a = access_now();
        // (a fresh copy is asked only while the permissions step shows)
        if w.view.current() == Page::Access && a.iter().any(|x| *x != Access::Granted) {
            probe();
        }
        if a != w.view.access || w.view.knobs != knob_targets() {
            if a[0] != Access::Needs {
                w.view.warn = false;
            }
            w.view.access = a;
            w.render();
        }
        Act::None
    });
    perform(act);
}

/// What a click or a key asks for; done after the window's state is let go (a folder picker
/// or the capture may open, and this window must be free to draw meanwhile).
enum Act {
    None,
    Close,
    Go(usize),
    /// Done on the last step: closes (Devices was opened when "Set up now" was clicked).
    Finish,
    Do(Item),
    /// The capture "Try it now" opened has ended: the window comes back on the next step.
    Return,
}

fn perform(act: Act) {
    match act {
        Act::None => {}
        Act::Close => close(),
        Act::Go(p) => WIN.with(|c| {
            if let Some(w) = c.borrow_mut().as_mut() {
                w.go(p);
            }
        }),
        Act::Finish => close(),
        Act::Return => WIN.with(|c| {
            if let Some(w) = c.borrow_mut().as_mut() {
                w.trying = false;
                w.take_backdrop();
                w.shown = if anim::reduced() { 1.0 } else { 0.0 };
                w.last = Instant::now();
                let next = (w.view.page + 1).min(pages().len() - 1);
                w.view.page = next;
                w.view.dot = next as f32;
                w.view.time = 0.0;
                w.view.focus = None;
                w.render();
                w.surface.show(true);
            }
        }),
        Act::Do(item) => {
            match item {
                Item::Try => {
                    WIN.with(|c| {
                        if let Some(w) = c.borrow_mut().as_mut() {
                            w.trying = true;
                            w.tried_open = false;
                            w.try_at = Instant::now();
                            super::stop_timer(super::Timer::WelcomeFrame);
                            w.ticking = false;
                            unsafe {
                                let _: () = msg_send![&*w.surface.win, orderOut: std::ptr::null::<objc2::runtime::AnyObject>()];
                            }
                        }
                    });
                    // (a moment, so that the welcome is not in the picture)
                    super::later(0.16, || super::overlay::open(false));
                }
                // (a folder picker is an ordinary window: this one steps down under it meanwhile)
                Item::P(p @ crate::ui::panel::Item::Change(_)) => {
                    set_level(0);
                    flyout::click(p);
                    set_level(LEVEL_FLOAT);
                }
                Item::P(p) => flyout::click(p),
                Item::Guides => config::update(|c| c.guides = !c.guides),
                // (the menu step's choices: saved at once, as Settings > Appearance saves them)
                Item::Menu(_) | Item::Look(_) | Item::See(_) | Item::Fav => {
                    pick(item);
                }
                // ("Set up now" opens Devices at once, above the welcome, which stays where it
                // was to be finished afterwards)
                Item::Devices(on) => {
                    WIN.with(|c| {
                        if let Some(w) = c.borrow_mut().as_mut() {
                            w.view.devices = on;
                        }
                    });
                    if on {
                        super::settings::open(Some(crate::ui::settings::DEVICES_TAB));
                    }
                }
                Item::OpenAccess(i) => open_access(i),
                Item::Restart(_) => restart_here(),
                _ => {}
            }
            refresh();
        }
    }
}

/// Puts Skyshot on the list of that permission's page (macOS lists an app only once it has
/// asked), and opens the page.
fn open_access(i: usize) {
    let page = match crate::ui::welcome::ACCESS.get(i).map(|a| a.0) {
        Some("Screen Recording") => {
            capture::ask();
            "Privacy_ScreenCapture"
        }
        Some("Accessibility") => {
            unsafe {
                CGRequestPostEventAccess();
            }
            "Privacy_Accessibility"
        }
        _ => "Privacy_Pasteboard",
    };
    let _ = std::process::Command::new("/usr/bin/open").arg(format!("x-apple.systempreferences:com.apple.preference.security?{page}")).spawn();
}

/// Starts Skyshot again, back on the permissions step.
fn restart_here() {
    let Some(me) = super::setup::bundle() else { return };
    let at = pages().iter().position(|p| *p == Page::Access).unwrap_or(0);
    close();
    if !super::start_successor(&me, &["--welcome", &at.to_string()]) {
        // (still this copy: the welcome comes back on the same step)
        open(at);
    }
}

fn set_level(level: isize) {
    WIN.with(|c| {
        if let Ok(g) = c.try_borrow() {
            if let Some(w) = g.as_ref() {
                unsafe {
                    let _: () = msg_send![&*w.surface.win, setLevel: level];
                }
            }
        }
    });
}

pub fn event(ev: Ev) {
    let act = WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return Act::None };
        let Some(w) = g.as_mut() else { return Act::None };
        match ev {
            Ev::Draw(dirty) => {
                w.surface.blit(dirty);
                Act::None
            }
            // (moved to a screen with another scaling: drawn anew at it, its glass too)
            Ev::Rescale(k) => {
                if w.surface.rescale(k) {
                    w.s = k as f32;
                    w.bd = w.surface.glass_behind(M as f64, W as f64, H as f64);
                    w.old = None;
                    w.render();
                }
                Act::None
            }
            Ev::MouseDown(x, y) => {
                // (the header moves the window; the × is left to its click)
                let (dx, dy) = (x as f32 / w.s - M, y as f32 / w.s - M);
                if (0.0..HEAD).contains(&dy) && (0.0..W - 60.0).contains(&dx) {
                    let frame: NSRect = unsafe { msg_send![&*w.surface.win, frame] };
                    w.drag = Some((capture::mouse(), frame.origin));
                }
                Act::None
            }
            Ev::MouseMove(_, _) if w.drag.is_some() => {
                if let Some(((mx, my), o)) = w.drag {
                    let (nx, ny) = capture::mouse();
                    let p = NSPoint::new(o.x + (nx - mx), o.y - (ny - my));
                    unsafe {
                        let _: () = msg_send![&*w.surface.win, setFrameOrigin: p];
                    }
                }
                Act::None
            }
            Ev::MouseUp(_, _) if w.drag.take().map(|((mx, my), _)| capture::mouse() != (mx, my)).unwrap_or(false) => Act::None,
            Ev::MouseMove(x, y) => {
                let h = w.item_at(x, y);
                if h != w.view.hover {
                    w.view.hover = h;
                    w.view.hover_a = 0.0;
                    w.render();
                }
                Act::None
            }
            Ev::Exited => {
                if w.view.hover.take().is_some() {
                    w.render();
                }
                Act::None
            }
            Ev::MouseUp(x, y) => match w.item_at(x, y) {
                Some(Item::Close) => Act::Close,
                Some(Item::Next) => w.step(1),
                // (Skip goes on without the warning)
                Some(Item::Skip) => {
                    w.view.warn = true;
                    w.step(1)
                }
                Some(Item::Back) => w.step(-1),
                Some(i) => Act::Do(i),
                None => Act::None,
            },
            // The keys as the shared welcome reads them: Esc closes (as skipping everything
            // would), Tab goes through the parts, Space or Return works the one reached, and
            // the arrows go through the steps or along a row of choices.
            Ev::Key(k) => {
                let kk = match k.code {
                    53 => Some(Key::Esc),
                    48 if k.cmd || k.opt => None,
                    48 if k.shift => Some(Key::BackTab),
                    48 => Some(Key::Tab),
                    123 => Some(Key::Left),
                    124 => Some(Key::Right),
                    36 | 76 => Some(Key::Enter),
                    49 => Some(Key::Space),
                    _ => None,
                };
                let before = w.view.focus;
                match kk.map(|kk| key(&mut w.view, w.s, kk)).unwrap_or(Press::Nothing) {
                    Press::Close => Act::Close,
                    // (Skip reached by the keyboard goes on without the warning, as its click)
                    Press::Step(by) => {
                        if by > 0 && before == Some(Item::Skip) {
                            w.view.warn = true;
                        }
                        w.step(by)
                    }
                    Press::Do(item) => Act::Do(item),
                    Press::Nothing => {
                        if w.view.focus != before {
                            w.render();
                        }
                        Act::None
                    }
                }
            }
            _ => Act::None,
        }
    });
    perform(act);
}

/// For the tests: as if that part of the open window was clicked.
pub fn test_click(item: Item) {
    let act = WIN.with(|c| {
        let mut g = c.borrow_mut();
        let w = g.as_mut()?;
        Some(match item {
            Item::Close => Act::Close,
            Item::Next => w.step(1),
            Item::Back => w.step(-1),
            i => Act::Do(i),
        })
    });
    if let Some(a) = act {
        perform(a);
    }
}

/// For the tests: as if that key was pressed in the open window (Shift with `shift`).
pub fn test_key(code: u16, shift: bool) {
    event(Ev::Key(super::surface::KeyEv { code, chars: String::new(), plain: String::new(), cmd: false, shift, ctrl: false, opt: false }));
}

/// For the tests: where the keyboard is, and whether frames are being given.
pub fn test_focus() -> Option<(Option<Item>, bool)> {
    WIN.with(|c| c.borrow().as_ref().map(|w| (w.view.focus, w.ticking)))
}

/// For the tests: which step is showing, and whether the warning line is.
pub fn test_state() -> Option<(usize, bool, [Access; 3])> {
    WIN.with(|c| c.borrow().as_ref().map(|w| (w.view.page, w.view.warn, w.view.access)))
}

/// For the live test: the window's buffer (px), its scale, and whether it has its glass.
/// For the live test: the window's top (points from the top of the main screen) and how
/// solid it is.
pub fn test_place() -> Option<(f64, f64)> {
    WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|w| (super::fly::frame_of(&w.surface)[1], unsafe { objc2::msg_send![&*w.surface.win, alphaValue] }))))
}

pub fn test_size() -> Option<(i32, i32, f32, bool)> {
    WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|w| (w.surface.w, w.surface.h, w.s, w.bd.is_some()))))
}
