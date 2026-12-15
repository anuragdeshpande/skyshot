//! Whole page "By hand" on a Mac: the user scrolls the page (the wheel, two fingers, the
//! scroll bar, the keys), the chosen area is photographed again and again, and what passes is
//! joined into one picture (the joining, the session and the control are the shared
//! ui/hand.rs; this is what they need of macOS, as src/win/scroll.rs is on Windows).
//!
//! Nothing is sent to the page and the pointer is left alone. A small glass capsule beside the
//! area shows how tall the picture has become, and Done. It is left out of every picture: its
//! window shares nothing with captures (`sharingType` none), and Skyshot's own captures leave
//! it out by its number besides, or take no picture at all (capture.rs `Lens`). Its window
//! never takes the keyboard and lets the mouse through. Two event taps see the mouse and the
//! keys before the page does (they need the Accessibility permission): a click anywhere or
//! Enter ends it, Esc cancels it, and neither reaches the page; a drag, the wheel and every
//! other key are the page's. It begins only once all of that is there, and ends by itself
//! should the control stop being drawn.

use super::capture::{self, Lens};
use super::ffi::*;
use super::scroll::{ACTIVE, CUT, MAX_BYTES, MAX_HEIGHT, PART};
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT, NONACTIVATING};
use crate::output::{self, Image};
use crate::ui::hand::{self, Clicks, End, Keys, Need, Outcome, Pass, Says, Spot};
use objc2::msg_send;
use objc2_foundation::NSPoint;
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How it is to end: 0 while it runs, 1 done (a click, Enter), 2 cancelled (Esc).
static HAND_END: AtomicU8 = AtomicU8::new(0);
/// How tall the joined picture is so far, for the control.
static HAND_ROWS: AtomicUsize = AtomicUsize::new(0);
/// What the control is to say: 0 the height, 1 not lined up, 2 at the height limit, 3 the
/// first picture of the page is not taken yet.
static HAND_STATE: AtomicU8 = AtomicU8::new(0);
/// When the control last drew (`ms_now`): as long as it does, the user can end the capture.
static HAND_BEAT: AtomicU64 = AtomicU64::new(0);
/// The capture ends by itself when the control has not drawn for this long (ms): whatever
/// could end it is gone.
const OWNER_MS: u64 = 3000;
/// For how long after the overlay was closed the screen is taken to be without it (ms): the
/// window server shows the change with its next frame or two.
const CLEAR_MS: u64 = 250;
/// Marks the press Skyshot itself hands to the page, so that its own tap lets it through.
const OURS: i64 = 0x534b_5948;

// Core Graphics' numbers for what an event is, and for its fields.
const LEFT_DOWN: u32 = 1;
const LEFT_UP: u32 = 2;
const MOVED: u32 = 5;
const LEFT_DRAGGED: u32 = 6;
const KEY_DOWN: u32 = 10;
const KEY_UP: u32 = 11;
const SCROLL: u32 = 22;
/// The tap was switched off by macOS: it answered too slowly, or the user's input did it.
const TAP_OFF: [u32; 2] = [0xFFFF_FFFE, 0xFFFF_FFFF];
const FIELD_CLICKS: u32 = 1;
const FIELD_KEY: u32 = 9;
const FIELD_USER: u32 = 42;
/// Command, Control and Option in an event's flags: with one of them Enter and Esc are the
/// system's or the page's own shortcuts.
const MODS: u64 = (1 << 20) | (1 << 18) | (1 << 19);
const KEY_RETURN: u16 = 36;
const KEY_ENTER: u16 = 76;
const KEY_ESC: u16 = 53;

/// A tap on the session's events, on the main run loop; taken away when dropped.
struct Tap {
    port: Ref,
    src: Ref,
}

impl Tap {
    /// A tap that sees the events in `mask` before the programs do, and may keep one back.
    fn new(mask: u64, call: extern "C" fn(Ref, u32, Ref, *mut c_void) -> Ref) -> Option<Tap> {
        unsafe {
            let port = CGEventTapCreate(1, 0, 0, mask, call, std::ptr::null_mut());
            if port.is_null() {
                return None;
            }
            let src = CFMachPortCreateRunLoopSource(std::ptr::null(), port, 0);
            if src.is_null() {
                CFMachPortInvalidate(port);
                CFRelease(port);
                return None;
            }
            CFRunLoopAddSource(CFRunLoopGetMain(), src, kCFRunLoopCommonModes);
            CGEventTapEnable(port, true);
            Some(Tap { port, src })
        }
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        unsafe {
            CGEventTapEnable(self.port, false);
            CFRunLoopRemoveSource(CFRunLoopGetMain(), self.src, kCFRunLoopCommonModes);
            CFMachPortInvalidate(self.port);
            CFRelease(self.src);
            CFRelease(self.port);
        }
    }
}

/// The control beside the area and the watch on the mouse and the keys, on the main thread.
struct Hand {
    pane: Surface,
    /// Where the control stands (points, from the top-left of the main screen) and its size.
    pos: (f64, f64),
    size: (f64, f64),
    spot: Spot,
    scale: f64,
    reduced: bool,
    since: Instant,
    drawn: Option<(Says, u8)>,
    /// How lit Done is, eased in 90 ms and out in 120 (`anim::HOVER_IN`, `HOVER_OUT`), and
    /// when that was last eased. As on Windows.
    hot: f32,
    eased: Instant,
    /// How it shows now, on its way in: how strong, and how far below its place (points).
    shown: (u8, f64),
    lost_since: Option<Instant>,
    ended: Option<Instant>,
    mouse: Option<Tap>,
    keys: Option<Tap>,
    clicks: Clicks,
    kb: Keys,
    /// Enter and Esc as the keyboard itself tells them when asked, should a tap ever be
    /// switched off by macOS: what they mean, and whether each was down.
    asked: Keys,
    was_down: [bool; 2],
}

thread_local! {
    static HAND: RefCell<Option<Hand>> = const { RefCell::new(None) };
}

/// The time in ms, from the first time it is asked for.
fn ms_now() -> u64 {
    static BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    BASE.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn key_down(code: u16) -> bool {
    unsafe { CGEventSourceKeyState(0, code) }
}

/// Command, Control or Option held, as the keyboard tells it when asked.
fn mods_down() -> bool {
    [55, 54, 59, 62, 58, 61].into_iter().any(key_down)
}

/// Getting it going: what it needs is got piece by piece (`hand::set_up`), and only with all
/// of it there is the capture launched.
trait Start: hand::Setup {
    fn launch(&mut self);
}

/// Begins scrolling by hand, if nothing else is being captured. None: something is. Else
/// whether it began, or what could not be had: then everything got until there was given
/// back, nothing was launched, and nothing is being captured.
fn start_with(s: &mut impl Start) -> Option<Result<(), Need>> {
    if ACTIVE.swap(true, Ordering::SeqCst) {
        return None;
    }
    super::scroll::reset();
    HAND_END.store(0, Ordering::SeqCst);
    HAND_STATE.store(3, Ordering::SeqCst);
    let got = hand::set_up(s);
    match got {
        Ok(()) => s.launch(),
        Err(_) => ACTIVE.store(false, Ordering::SeqCst),
    }
    Some(got)
}

/// What scrolling by hand needs, on a Mac, while it is being got.
struct Parts {
    /// The area, in points from the top-left of the main screen, and its screen's pixels to
    /// the point.
    area: (f64, f64, f64, f64),
    scale: f64,
    pane: Option<Surface>,
    pos: (f64, f64),
    size: (f64, f64),
    spot: Spot,
    since: Instant,
    mouse: Option<Tap>,
    keys: Option<Tap>,
}

impl hand::Setup for Parts {
    fn get(&mut self, need: Need) -> bool {
        match need {
            Need::Window => {
                let (x, y, w, h) = self.area;
                let Some(screen) = capture::screen_at(x + w / 2.0, y + h / 2.0) else { return false };
                let (ww, wh) = hand::size(1.0);
                let (ww, wh) = (ww as f64, wh as f64);
                let Some(pane) = Surface::new_styled(Kind::Hand, x, y + h, ww, wh, self.scale, LEVEL_FLOAT, false, false, NONACTIVATING) else { return false };
                // (the mouse goes through it: the wheel over it still scrolls the page, and a
                // click on Done is a click anywhere)
                pane.click_through();
                pane.hide_from_capture();
                // (and kept out of Skyshot's own captures by its number even with the test
                // switch that shows Skyshot's windows in them: in the page it would be joined)
                let n = pane.number() as u32;
                capture::keep_out(n, true);
                let left_out = capture::kept_out_of_captures(n);
                let m = (screen.x, screen.y, screen.x + screen.w, screen.y + screen.h);
                let r = |v: f64| v.round() as i32;
                let (px, py, spot) = hand::place((r(x), r(y), r(x + w), r(y + h)), (r(m.0), r(m.1), r(m.2), r(m.3)), ww as i32, wh as i32, left_out);
                (self.pos, self.size, self.spot) = ((px as f64, py as f64), (ww, wh), spot);
                self.pane = Some(pane);
                true
            }
            Need::Surface => {
                // (its first picture: "Preparing…", still see-through, on its way in)
                let s = self.scale;
                let (alpha, dy) = hand::arrive(0.0, s as f32, super::settings::reduce_motion());
                let Some(pane) = self.pane.as_mut() else { return false };
                pane.resize(self.pos.0, self.pos.1 + dy as f64 / s, self.size.0, self.size.1);
                let (lw, lh) = (pane.w, pane.h);
                hand::render(&mut pane.buf, lw, lh, s as f32, Says::Preparing, false);
                pane.set_alpha(alpha);
                pane.show(false);
                pane.invalidate(None);
                self.since = Instant::now();
                true
            }
            Need::Timer => {
                super::start_timer(super::Timer::Hand, 1.0 / 60.0);
                super::timer_on(super::Timer::Hand)
            }
            Need::Mouse => {
                // (the left button, the pointer, and the wheel: held back until the first picture)
                let mask = [LEFT_DOWN, LEFT_UP, MOVED, LEFT_DRAGGED, SCROLL].iter().fold(0u64, |m, k| m | 1 << k);
                self.mouse = Tap::new(mask, mouse_tapped);
                self.mouse.is_some()
            }
            Need::Keys => {
                self.keys = Tap::new((1 << KEY_DOWN) | (1 << KEY_UP), key_tapped);
                self.keys.is_some()
            }
        }
    }

    fn free(&mut self, need: Need) {
        match need {
            // (the window goes with its picture)
            Need::Window => {
                if let Some(pane) = self.pane.take() {
                    pane.close();
                }
            }
            Need::Surface => {}
            Need::Timer => super::stop_timer(super::Timer::Hand),
            Need::Mouse => self.mouse = None,
            Need::Keys => self.keys = None,
        }
    }
}

impl Start for Parts {
    fn launch(&mut self) {
        let Some(pane) = self.pane.take() else { return };
        let (x, y, w, h) = self.area;
        let scale = self.scale;
        let (pw, ph) = ((w * scale).round() as usize, (h * scale).round() as usize);
        HAND_ROWS.store(ph, Ordering::SeqCst);
        HAND_BEAT.store(ms_now(), Ordering::SeqCst);
        // (the Enter that chose "By hand" may still be down)
        let down = [key_down(KEY_RETURN) || key_down(KEY_ENTER), key_down(KEY_ESC)];
        let reduced = super::settings::reduce_motion();
        let hand = Hand {
            pane,
            pos: self.pos,
            size: self.size,
            spot: self.spot,
            scale,
            reduced,
            since: self.since,
            drawn: Some((Says::Preparing, 0)),
            hot: 0.0,
            eased: Instant::now(),
            shown: (0, -1.0),
            lost_since: None,
            ended: None,
            mouse: self.mouse.take(),
            keys: self.keys.take(),
            clicks: Clicks::default(),
            kb: Keys::new(down[0], down[1]),
            asked: Keys::new(down[0], down[1]),
            was_down: down,
        };
        HAND.with(|c| *c.borrow_mut() = Some(hand));
        super::log(&format!("scroll by hand: begun on {pw} x {ph} px; the control stands {}", spot_name(self.spot)));
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let max_rows = ((MAX_HEIGHT * scale) as usize).min(MAX_BYTES / (pw * 4).max(1));
            // (the lens is made here: what it holds stays on this thread)
            let mut rig = Live { lens: Lens::new(x, y, w, h), began: Instant::now() };
            let done = match hand::session(&mut rig, pw, ph, scale as f32, max_rows) {
                Outcome::Page { px, rows, part, cut } => {
                    // (at the height limit, or it ends before the user's last look: a part)
                    CUT.store(cut, Ordering::SeqCst);
                    PART.store(part, Ordering::SeqCst);
                    let img = Image { w: pw as u32, h: rows as u32, px };
                    super::log(&format!("scroll by hand: {} x {} px in {:.1} s{}", img.w, img.h, t0.elapsed().as_secs_f64(), if part { " (a part)" } else { "" }));
                    super::scroll::pack(img, scale)
                }
                Outcome::Cancelled => {
                    super::log("scroll by hand: cancelled");
                    None
                }
                Outcome::Failed => {
                    super::log("scroll by hand: no first picture of the page");
                    None
                }
            };
            super::scroll_done(done.map(|d| Box::into_raw(Box::new(d)) as usize).unwrap_or(0));
        });
    }
}

/// Where the control stands, in words, for the log.
pub fn spot_name(spot: Spot) -> &'static str {
    match spot {
        Spot::Below => "below the area",
        Spot::Above => "above the area",
        Spot::Inside => "inside the area, at its bottom edge",
        Spot::Beside => "beside the area",
        Spot::Aside => "over the area, taken away for every look",
    }
}

/// Starts a whole page scrolled by the user, of the rectangle (points on the screen).
pub fn start(x: f64, y: f64, w: f64, h: f64, scale: f64) {
    if w < 60.0 || h < 120.0 {
        crate::notify("Skyshot", "Select a taller area of the page to scroll through.");
        return;
    }
    // (the taps need it; made without it, macOS would put its question in the middle)
    if !super::scroll::trusted_or_ask() {
        return;
    }
    output::PNG_SCALE.store((scale * 100.0).round() as u32, Ordering::Relaxed);
    let mut parts = Parts { area: (x, y, w, h), scale, pane: None, pos: (0.0, 0.0), size: (0.0, 0.0), spot: Spot::Below, since: Instant::now(), mouse: None, keys: None };
    // (without its control, its clock or its watch on the mouse and the keys there would be
    // no way to end it: then it does not begin, and says so)
    if let Some(Err(need)) = start_with(&mut parts) {
        super::log(&format!("scroll by hand: not begun, {} could not be had", ["the window", "its picture", "the clock", "the watch on the mouse", "the watch on the keys"][need as usize]));
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Couldn't start By hand", "Nothing was captured. Please try again.");
    }
}

/// The screen and the user, for `hand::session`, on the capture's own thread.
struct Live {
    lens: Lens,
    began: Instant,
}

impl hand::Rig for Live {
    fn now(&mut self) -> u64 {
        ms_now()
    }

    fn wait(&mut self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    fn clear(&mut self) -> bool {
        self.began.elapsed() >= Duration::from_millis(CLEAR_MS)
    }

    fn grab(&mut self) -> Option<Vec<u8>> {
        let untried = self.lens.depth() == capture::Depth::Untried;
        let got = self.lens.shoot().map(|(_, _, px)| px);
        if untried && got.is_some() {
            super::log(&format!("scroll by hand: the area is looked at {}", self.lens.depth().words()));
        }
        got
    }

    fn end(&mut self) -> Option<End> {
        match HAND_END.load(Ordering::SeqCst) {
            0 => None,
            1 => Some(End::Done),
            _ => Some(End::Cancel),
        }
    }

    fn owned(&mut self) -> bool {
        ms_now().saturating_sub(HAND_BEAT.load(Ordering::SeqCst)) < OWNER_MS
    }

    fn tell(&mut self, says: Says) {
        HAND_STATE.store(
            match says {
                Says::Height(rows) => {
                    HAND_ROWS.store(rows, Ordering::SeqCst);
                    0
                }
                Says::Lost => 1,
                Says::Full => 2,
                _ => 3,
            },
            Ordering::SeqCst,
        );
    }
}

/// Ends scrolling by hand (once); whether this ended it.
fn hand_end(end: End) -> bool {
    HAND_END.compare_exchange(0, if end == End::Done { 1 } else { 2 }, Ordering::SeqCst, Ordering::SeqCst).is_ok()
}

/// One frame of the control (`Timer::Hand`): what it says now, whether Done is pointed at,
/// and its way in.
pub fn frame() {
    HAND.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return };
        let Some(hd) = g.as_mut() else { return };
        // (it is alive: the capture ends by itself when this stops coming)
        HAND_BEAT.store(ms_now(), Ordering::SeqCst);
        // Enter and Esc as the keyboard tells them when asked: the tap on the keys takes them
        // first while it is there, and this ends it should macOS have switched the tap off.
        if HAND_END.load(Ordering::SeqCst) == 0 {
            let mods = mods_down();
            for (k, down) in [key_down(KEY_RETURN) || key_down(KEY_ENTER), key_down(KEY_ESC)].into_iter().enumerate() {
                if down != std::mem::replace(&mut hd.was_down[k], down) {
                    if let (_, Some(end)) = hd.asked.key(k == 1, down, mods) {
                        let _ = hand_end(end);
                    }
                }
            }
        }
        let end = HAND_END.load(Ordering::SeqCst);
        if end != 0 && hd.ended.is_none() {
            hd.ended = Some(Instant::now());
            // (the click that ended it is over: the mouse is the page's again)
            hd.mouse = None;
        }
        // (and the keys, once the Enter or Esc that ended it has had time to be let go: its
        // release is kept from the page too)
        if hd.keys.is_some() && hd.ended.map(|e| e.elapsed() > Duration::from_millis(400)).unwrap_or(false) {
            hd.keys = None;
        }
        if end == 2 {
            if hd.shown.0 != 0 {
                hd.pane.set_alpha(0);
                hd.shown.0 = 0;
            }
            return;
        }
        // (not lined up for a moment is nothing: the page is on its way)
        let state = HAND_STATE.load(Ordering::SeqCst);
        if state != 1 {
            hd.lost_since = None;
        } else if hd.lost_since.is_none() {
            hd.lost_since = Some(Instant::now());
        }
        let says = if end == 1 {
            Says::Saving
        } else if state == 3 {
            Says::Preparing
        } else if state == 2 {
            Says::Full
        } else if hd.lost_since.map(|s| s.elapsed().as_secs_f32() > 0.7).unwrap_or(false) {
            Says::Lost
        } else {
            Says::Height(HAND_ROWS.load(Ordering::SeqCst))
        };
        let s = hd.scale;
        let (mx, my) = capture::mouse();
        let hover = end == 0 && hand::on_done(((mx - hd.pos.0) * s).floor() as i32, ((my - hd.pos.1) * s).floor() as i32, s as f32);
        // (Done lights up and goes out eased, on this frame clock; the words change at once)
        let dt = hd.eased.elapsed().as_secs_f32().min(0.05);
        hd.eased = Instant::now();
        let (want, time) = if hover { (1.0, crate::ui::anim::HOVER_IN) } else { (0.0, crate::ui::anim::HOVER_OUT) };
        crate::ui::anim::approach(&mut hd.hot, want, dt, time);
        let lit = (hd.hot * 100.0).round() as u8;
        if hd.drawn != Some((says, lit)) {
            hd.drawn = Some((says, lit));
            let (lw, lh) = (hd.pane.w, hd.pane.h);
            hand::render_with(&mut hd.pane.buf, lw, lh, s as f32, says, hd.hot);
            hd.pane.invalidate(None);
        }
        // (on its way in only its place and its strength change)
        let (alpha, dy) = hand::arrive(hd.since.elapsed().as_secs_f32(), s as f32, hd.reduced);
        let dy = dy as f64 / s;
        if (alpha, dy) != hd.shown {
            hd.shown = (alpha, dy);
            let ((x, y), (w, h)) = (hd.pos, hd.size);
            hd.pane.resize(x, y + dy, w, h);
            hd.pane.set_alpha(alpha);
        }
    });
}

/// What the control's window asks: only to be drawn (the mouse goes through it).
pub fn event(ev: Ev) {
    if let Ev::Draw(dirty) = ev {
        HAND.with(|c| {
            if let Ok(g) = c.try_borrow() {
                if let Some(hd) = g.as_ref() {
                    hd.pane.blit(dirty);
                }
            }
        });
    }
}

/// Scrolling by hand is over: the control and the watch go. Whether it was cancelled (Esc),
/// when nothing is kept and nothing is said; false too when it was not scrolled by hand.
///
/// The control of a page that was put together (Done, not Esc) fades out over `hand::LEAVE`
/// as the card comes in, as on Windows: its last picture, "Saving…", only fading, and ended
/// before any capture (fade.rs). At once after Esc, with less motion, or when it was not
/// showing.
pub fn close() -> bool {
    let Some(hd) = HAND.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) else { return false };
    super::stop_timer(super::Timer::Hand);
    let done = HAND_END.load(Ordering::SeqCst) == 1;
    let shown = hd.shown.0 > 0;
    let Hand { pane, .. } = hd;
    if done && shown && hand::leave(0.0, crate::ui::anim::reduced()).is_some() {
        let win = objc2::rc::Retained::as_ptr(&pane.win) as *const objc2::runtime::AnyObject;
        super::fade::fade_window_over(win, hand::LEAVE, move || pane.close());
    } else {
        pane.close();
    }
    // (the taps went with the rest of it)
    HAND_END.load(Ordering::SeqCst) == 2
}

/// Hands the page a press of the left button at (x, y) (points), just before the event under
/// way: a press that was held back turned out to begin a drag (the scroll bar's thumb).
fn press_at(proxy: Ref, x: f64, y: f64) {
    unsafe {
        let e = CGEventCreateMouseEvent(std::ptr::null(), LEFT_DOWN, NSPoint::new(x, y), 0);
        if e.is_null() {
            return;
        }
        CGEventSetIntegerValueField(e, FIELD_CLICKS, 1);
        CGEventSetIntegerValueField(e, FIELD_USER, OURS);
        // (into the stream right after this tap: it reaches the page before the drag does)
        CGEventTapPostEvent(proxy, e);
        CFRelease(e);
    }
}

/// Switches a tap that macOS switched off on again.
fn tap_on(mouse: bool) {
    HAND.with(|c| {
        if let Ok(g) = c.try_borrow() {
            if let Some(tap) = g.as_ref().and_then(|hd| if mouse { hd.mouse.as_ref() } else { hd.keys.as_ref() }) {
                unsafe { CGEventTapEnable(tap.port, true) };
            }
        }
    });
}

/// (main thread, from the run loop) The mouse, seen before the page sees it: a click ends the
/// capture and is kept from the page; a drag and everything else are the page's. Only the
/// wheel is kept from the page until the first picture is taken.
extern "C" fn mouse_tapped(proxy: Ref, kind: u32, ev: Ref, _user: *mut c_void) -> Ref {
    if TAP_OFF.contains(&kind) {
        tap_on(true);
        return ev;
    }
    if ev.is_null() || HAND_END.load(Ordering::SeqCst) != 0 || unsafe { CGEventGetIntegerValueField(ev, FIELD_USER) } == OURS {
        return ev;
    }
    let p = unsafe { CGEventGetLocation(ev) };
    let got = HAND.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let hd = g.as_mut()?;
        let s = hd.scale;
        let (x, y) = ((p.x * s).round() as i32, (p.y * s).round() as i32);
        let pass = match kind {
            LEFT_DOWN => hd.clicks.down(x, y),
            MOVED | LEFT_DRAGGED => hd.clicks.moved(x, y, (5.0 * s).round() as i32),
            LEFT_UP => hd.clicks.up(),
            SCROLL => hd.clicks.wheel(HAND_STATE.load(Ordering::SeqCst) != 3),
            _ => Pass::Through,
        };
        Some((pass, s))
    });
    match got {
        Some((Pass::Swallow, _)) => std::ptr::null(),
        Some((Pass::Finish, _)) => {
            let _ = hand_end(End::Done);
            std::ptr::null()
        }
        Some((Pass::Press(px, py), s)) => {
            press_at(proxy, px as f64 / s, py as f64 / s);
            ev
        }
        _ => ev,
    }
}

/// (main thread, from the run loop) Enter and Esc, seen before the page sees them (the page
/// keeps the keyboard, so that its keys scroll it): Enter ends the capture, Esc cancels it,
/// and neither reaches the page.
extern "C" fn key_tapped(_proxy: Ref, kind: u32, ev: Ref, _user: *mut c_void) -> Ref {
    if TAP_OFF.contains(&kind) {
        tap_on(false);
        return ev;
    }
    if ev.is_null() || !(kind == KEY_DOWN || kind == KEY_UP) {
        return ev;
    }
    let code = unsafe { CGEventGetIntegerValueField(ev, FIELD_KEY) } as u16;
    let esc = code == KEY_ESC;
    if !esc && code != KEY_RETURN && code != KEY_ENTER {
        return ev;
    }
    let mods = unsafe { CGEventGetFlags(ev) } & MODS != 0;
    let took = HAND.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(|hd| hd.kb.key(esc, kind == KEY_DOWN, mods))));
    if let Some((take, end)) = took {
        if let Some(end) = end {
            let _ = hand_end(end);
        }
        if take {
            return std::ptr::null();
        }
    }
    ev
}

/// For the test (wholetest.rs): what the control is, while it runs: its window's sharing type
/// (0: none, left out of every capture), whether Skyshot's own captures leave it out by its
/// number, where it stands against the area, and what it says.
pub fn test_state() -> Option<(usize, bool, Spot, Option<Says>)> {
    HAND.with(|c| {
        let g = c.try_borrow().ok()?;
        let hd = g.as_ref()?;
        let sharing: usize = unsafe { msg_send![&*hd.pane.win, sharingType] };
        Some((sharing, capture::kept_out_of_captures(hd.pane.number() as u32), hd.spot, hd.drawn.map(|d| d.0)))
    })
}

/// For the test: ends it as a click or Enter would (`Done`), or Esc (`Cancel`); whether this
/// ended it (false: something else did first).
pub fn test_end(end: End) -> bool {
    hand_end(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What scrolling by hand needs, made up: `fails` is not to be had. What it holds, and
    /// whether the capture was launched.
    struct Shop {
        fails: Option<Need>,
        held: Vec<Need>,
        launched: bool,
    }

    impl hand::Setup for Shop {
        fn get(&mut self, need: Need) -> bool {
            let ok = self.fails != Some(need);
            if ok {
                self.held.push(need);
            }
            ok
        }
        fn free(&mut self, need: Need) {
            self.held.retain(|n| *n != need);
        }
    }

    impl Start for Shop {
        fn launch(&mut self) {
            self.launched = true;
        }
    }

    #[test]
    fn by_hand_on_a_mac_does_not_begin_without_a_way_to_end_it() {
        // (nothing is captured while this runs: the made-up parts touch no screen)
        assert!(!super::super::scroll::active());
        for need in hand::NEEDS {
            let mut shop = Shop { fails: Some(need), held: vec![], launched: false };
            assert_eq!(start_with(&mut shop), Some(Err(need)));
            assert!(!shop.launched, "without {need:?} no capture is launched");
            assert!(shop.held.is_empty(), "without {need:?} no window, clock or tap is left behind");
            assert!(!super::super::scroll::active(), "and the next capture can begin");
        }
        // with everything there it begins, once
        let mut shop = Shop { fails: None, held: vec![], launched: false };
        assert_eq!(start_with(&mut shop), Some(Ok(())));
        assert!(shop.launched && shop.held == hand::NEEDS && super::super::scroll::active());
        assert_eq!(HAND_STATE.load(Ordering::SeqCst), 3, "it says Preparing until the first picture is taken");
        let mut again = Shop { fails: None, held: vec![], launched: false };
        assert_eq!(start_with(&mut again), None);
        assert!(!again.launched && again.held.is_empty(), "nothing is got while another capture runs");
        ACTIVE.store(false, Ordering::SeqCst);
    }
}
