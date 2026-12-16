//! The thumbnail of a capture on a Mac (how it is drawn: ui/thumb.rs): in the bottom right
//! corner of the screen the pointer is on, for a few seconds, in place of the text note. It
//! never takes the keyboard nor brings Skyshot forward, and never shows in a capture. A click
//! on the picture pins it; its buttons copy it again, save it, and close it. It stays while
//! the pointer is over it. The same card shows after a PDF (its buttons: the file in its
//! folder, Close) and after a recording (its first picture; Trim, the folder, Close; a click
//! on the picture trims it too). A screenshot's card has Mark up: its picture opens in the
//! capture overlay (markup.rs), the card stepping aside meanwhile and going once it is open.
//! When the place its picture was taken from is known, the picture flies from there into the
//! card, which grows in around it (fly.rs); else the card fades in.

use super::capture;
use super::fly::{self, Fly};
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT, NONACTIVATING};
use crate::ui::anim;
use crate::output::{self, Image};
use crate::ui::note;
use crate::ui::thumb::{self, Item, Kind as Card, View, EDGE, H, M, W};
use std::path::{Path, PathBuf};
use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

struct Thumb {
    surface: Surface,
    /// (shared with whatever else holds this picture: the pasteboard's history, a pin)
    img: Arc<Image>,
    /// A freeform area: its outside is see-through, on the card and wherever it goes from it.
    clear: bool,
    /// Pixels to the point of the screen the picture was taken on.
    k: f64,
    small: Pixmap,
    bd: Option<Pixmap>,
    view: View,
    s: f32,
    /// The card's top left corner on the screen (points), without the shadow's room.
    x: f64,
    y: f64,
    start: Instant,
    /// What the card is of, and the file it names (a PDF, a recording).
    card: Card,
    file: Option<PathBuf>,
    /// The card was pressed: where the pointer was on the screen (points), and whether on the
    /// picture; what the move since has turned into (None while it is still a click).
    press: Option<(f64, f64, bool)>,
    gesture: Option<thumb::Gesture>,
    /// How far the card follows the pointer to the right (points), and the last two moments of
    /// it (for its speed when let go).
    dx: f32,
    track: (Instant, f32, f32),
    /// Let go: sliding off the screen (true) or back into place, from `dx`, since then.
    settle: Option<(f32, bool, Instant)>,
    /// Stepped aside while its picture opens in the overlay (`mark_up`): its time stands still.
    hidden: bool,
    /// The way in with a flight: when it began, and the flying picture until the card has
    /// grown in around it.
    enter: Option<Instant>,
    fly: Option<Fly>,
    /// How much of the card has grown in (0 to 1; 1 once it is there).
    grown: f32,
    /// The sign of what was just done (ui/signal.rs): a pulse on that button, or with None on
    /// the whole card, and since when.
    pulse: Option<(Option<Item>, Instant)>,
    /// A picture that came from another computer: "From <its name>" on it (`show_from`)...
    from: Option<String>,
    /// ...and it slides in from the screen's right edge: since when, and from how far to the
    /// right of its place (points).
    slide_in: Option<(Instant, f32)>,
    /// How lit its buttons are, eased (a hover in and out, a button held down: ui/pin.rs
    /// `Lit`), and whether that was still on its way at the last drawing. As on Windows
    /// (win/thumb.rs).
    lit: crate::ui::pin::Lit<Item>,
    easing: bool,
}

/// Where the pointer is (points); a test puts it somewhere of its own instead.
fn pointer() -> (f64, f64) {
    TEST_POINTER.with(|t| t.get()).unwrap_or_else(capture::mouse)
}

thread_local! {
    static TEST_POINTER: std::cell::Cell<Option<(f64, f64)>> = const { std::cell::Cell::new(None) };
    static THUMB: RefCell<Option<Thumb>> = const { RefCell::new(None) };
    /// How many times a card was shown (for the tests).
    static SHOWN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Shows the card for a picture taken at `k` pixels to the point; `label` says what was done
/// with it ("Copied", "Saved"). A card already there gives way.
pub fn show(img: impl Into<Arc<Image>>, k: f64, label: &str) {
    show_of(img, k, label, Card::Shot, None, false);
}

/// The same for a freeform area, whose outside stays see-through.
pub fn show_clear(img: impl Into<Arc<Image>>, k: f64, label: &str) {
    show_of(img, k, label, Card::Shot, None, true);
}

/// The card of a screenshot saved as a PDF at `path`.
pub fn show_pdf(img: impl Into<Arc<Image>>, k: f64, path: &Path) {
    show_of(img, k, "Saved as PDF", Card::Pdf, Some(path.to_path_buf()), false);
}

/// The card of a recording at `path` ("Recording saved", "Trimmed recording saved"), with its
/// first picture. When that cannot be read: the note with the Trim button.
pub fn show_film(label: &str, path: &Path) {
    match super::trim::first_frame(path) {
        Some(img) => show_of(img, 1.0, label, Card::Film, Some(path.to_path_buf()), false),
        None => {
            // (no card: where it would have flown from is for no other)
            let _ = fly::take_from();
            super::toast::show_trim(label, path)
        }
    }
}

fn show_of(img: impl Into<Arc<Image>>, k: f64, label: &str, card: Card, file: Option<PathBuf>, clear: bool) {
    let img: Arc<Image> = img.into();
    let made = Instant::now();
    super::settings::sync_motion();
    close();
    super::toast::close();
    // (said just before, for this card only)
    let from = fly::take_from();
    let preview_from = fly::take_preview_from();
    let (mx, my) = capture::mouse();
    let Some(screen) = capture::screen_at(mx, my) else { return };
    let s = screen.scale as f32;
    // (the picture as it is drawn: made small for the card, and kept for its flight)
    let Some(full) = (if clear { crate::ui::pin::prepare_clear(&img) } else { crate::ui::pin::prepare(&img) }) else { return };
    let Some(small) = thumb::small_from(&full, s) else { return };
    let (vx, vy, vw, vh) = screen.visible;
    let (x, y) = (vx + vw - W as f64 - EDGE as f64, vy + vh - H as f64 - EDGE as f64);
    let (pw, ph) = ((W * s).round() as i32, (H * s).round() as i32);
    let bd = capture::allowed()
        .then(|| capture::capture_points(x, y, W as f64, H as f64))
        .flatten()
        .and_then(|(bw, bh, px)| crate::glass::backdrop(&px, bw as usize, bh as usize, 0, 0, pw, ph));
    let m = M as f64;
    let Some(surface) = Surface::new_styled(Kind::Thumb, x - m, y - m, W as f64 + 2.0 * m, H as f64 + 2.0 * m, screen.scale, LEVEL_FLOAT, false, false, NONACTIVATING) else { return };
    surface.hide_from_capture();
    // The way in: the picture flies from where it was seen, when that is known, motion is not
    // turned down and its window is kept out of captures; else the card fades in.
    // (it lands where the card's window really is: macOS puts it on whole points, which may
    // not be where it was asked to be)
    let [wx, wy, _, _] = fly::frame_of(&surface);
    let (path, sprite_src) = if let Some(pfrom) = preview_from {
        let p = fly::flight_direct(pfrom, (wx, wy), (small.width(), small.height()), screen.scale, fly::reduced());
        let src = if full.height() as f32 > full.width() as f32 * 1.6 {
            let aspect = (pfrom[3] / pfrom[2].max(1.0)) as f32;
            let ch = ((full.width() as f32 * aspect).round() as u32).clamp(1, full.height());
            let mut sub = Pixmap::new(full.width(), ch);
            if let Some(sub_pm) = sub.as_mut() {
                let bytes = (full.width() * ch * 4) as usize;
                sub_pm.data_mut().copy_from_slice(&full.data()[..bytes]);
            }
            sub.unwrap_or(full)
        } else {
            full
        };
        (p, src)
    } else {
        // (a large area sets off from the pointer: `fly::flight_of`)
        (fly::flight_of(from, (img.w, img.h), (wx, wy), (small.width(), small.height()), screen.scale, fly::reduced(), Some((mx, my))), full)
    };
    let flying = path.and_then(|p| Fly::new(p, thumb::Sprite::new(sprite_src, small.width(), clear), screen.scale));
    let grown = if flying.is_some() { 0.0 } else { 1.0 };
    let mut t = Thumb { surface, img, clear, k, small, bd, view: View { label: label.into(), hover: None }, s, x, y, start: Instant::now(), card, file, press: None, gesture: None, dx: 0.0, track: (Instant::now(), 0.0, 0.0), settle: None, hidden: false, enter: None, fly: flying, grown, pulse: None, from: None, slide_in: None, lit: crate::ui::pin::Lit::still(true, None), easing: false };
    t.render();
    t.surface.set_alpha(0);
    t.surface.show(false);
    if let Some(f) = t.fly.as_mut() {
        // (its first frame lies exactly on what it is a picture of; then it sets off)
        f.frame(0.0, &t.small);
        f.surface.show(false);
        t.enter = Some(anim::now());
    }
    super::log(&format!("thumb: shown ({}), {}; made in {} ms", label, if t.fly.is_some() { "flying in" } else { "fading in" }, made.elapsed().as_millis()));
    THUMB.with(|c| {
        *c.borrow_mut() = Some(t);
        // (drawn again now that its events find it: had the window drawn itself as it came on
        // the screen, it found nothing to show)
        if let Some(f) = c.borrow().as_ref().and_then(|t| t.fly.as_ref()) {
            f.surface.invalidate(None);
        }
    });
    SHOWN.with(|n| n.set(n.get() + 1));
    super::start_timer(super::Timer::Thumb, 1.0 / 60.0);
}

/// The card of a screenshot that came from another computer of the group and is on the
/// pasteboard now: it slides in from the screen's right edge, says where it is from, and
/// pulses once it is in. (With less motion it is simply there.) As on Windows.
pub fn show_from(img: impl Into<Arc<Image>>, from: &str) {
    // (it flies from nowhere: a capture made a moment ago is not where it comes from)
    let _ = fly::take_from();
    show(img, 2.0, "Received");
    THUMB.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return };
        let Some(t) = g.as_mut() else { return };
        t.from = Some(thumb::from_words(from));
        // (from just past the edge of its screen: its window's left side on that edge)
        let screen = capture::screen_at(t.x + 1.0, t.y + 1.0);
        let dist = screen.map(|s| (s.x + s.w - (t.x - M as f64)).max(0.0) as f32).unwrap_or(0.0);
        t.slide_in = (!anim::reduced()).then(|| (anim::now(), dist));
        t.render();
    });
}

/// For the live test: the card's pulse (on which button, how long since), what it says it is
/// from, and whether it is still sliding in.
pub fn test_sign() -> Option<(Option<(Option<Item>, f32)>, Option<String>, bool)> {
    THUMB.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|t| (t.pulse.map(|(o, at)| (o, anim::since(at).as_secs_f32())), t.from.clone(), t.slide_in.is_some()))))
}

pub fn is_open() -> bool {
    THUMB.with(|c| c.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

pub fn close() {
    if let Some(t) = THUMB.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        super::stop_timer(super::Timer::Thumb);
        t.surface.close();
    }
}

/// The user closed the card with its X: it takes no clicks from now on and fades from as it
/// shows now to nothing in 110 ms (fade.rs `fade_out`, as Windows' win/fade.rs: taken away
/// before any screenshot, at once with less motion), as an idle card fades and a swiped one
/// slides away (audit C03). A card that is replaced, or goes for anything else, still goes at
/// once (`close`).
fn close_by_user() {
    let Some(mut t) = THUMB.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) else { return };
    super::stop_timer(super::Timer::Thumb);
    // (a picture still flying in goes with its card)
    t.fly = None;
    super::fade::fade_out(t.surface);
}

impl Thumb {
    fn render(&mut self) {
        let (lw, lh) = (self.surface.w, self.surface.h);
        self.easing = self.lit.step(true, self.view.hover);
        thumb::draw_lit(&mut self.surface.buf, lw, lh, self.s, &self.view, self.card, self.bd.as_ref(), &self.small, &self.lit);
        // (on its way in, only what has grown in around the picture so far)
        if self.grown < 1.0 {
            let (x, y) = thumb::slot(self.small.width(), self.small.height(), self.s);
            let feather = 12.0 * self.s;
            let r = thumb::reveal(self.grown, lw, lh, [x as f32, y as f32, self.small.width() as f32, self.small.height() as f32], feather);
            thumb::mask(&mut self.surface.buf, lw, lh, r, feather);
        }
        if let Some(words) = &self.from {
            thumb::draw_from(&mut self.surface.buf, lw, lh, self.s, words);
        }
        if let Some((on, at)) = self.pulse {
            thumb::draw_signal(&mut self.surface.buf, lw, lh, self.s, self.card, on, anim::since(at).as_secs_f32());
        }
        self.surface.invalidate(None);
    }

    /// A frame of the way in: the picture flies on, and the card grows in around it once it
    /// is all but there.
    fn arrive(&mut self) {
        let Some(t0) = self.enter else { return };
        let e = anim::since(t0).as_secs_f32() * 1000.0;
        if e >= thumb::ENTER_MS as f32 {
            self.arrived();
            return;
        }
        if let Some(f) = self.fly.as_mut() {
            f.frame(e, &self.small);
        }
        let k = thumb::grown(e);
        if k > 0.0 {
            self.grown = k;
            self.render();
            self.surface.set_alpha(((k * 2.0).min(1.0) * 255.0).round() as u8);
        }
    }

    /// The way in is over, or cut short: the flying picture goes (the card under it shows the
    /// same pixels), the card is all there, and its time starts.
    fn arrived(&mut self) {
        self.fly = None;
        if self.enter.take().is_some() || self.grown < 1.0 {
            self.grown = 1.0;
            self.render();
            self.surface.set_alpha(255);
            self.start = Instant::now() - Duration::from_millis(note::FADE_IN as u64);
        }
    }

    fn pointer_over(&self) -> bool {
        let (mx, my) = capture::mouse();
        mx >= self.x && mx < self.x + W as f64 && my >= self.y && my < self.y + H as f64
    }

    fn item_at(&self, x: i32, y: i32) -> Option<Item> {
        thumb::item_at_of(self.card, x as f32 / self.s - M, y as f32 / self.s - M)
    }

    /// The card `dx` points to the right of its place, fainter the further it is.
    fn slide(&mut self, dx: f32) {
        self.dx = dx;
        let m = M as f64;
        self.surface.resize(self.x - m + dx as f64, self.y - m, W as f64 + 2.0 * m, H as f64 + 2.0 * m);
    }

    /// A button held down is let go of without a click (a swipe, a drag, the pointer gone): it
    /// eases back.
    fn let_go(&mut self) {
        if self.lit.press.held().is_some() {
            self.lit.press.release();
            self.render();
        }
    }

    /// Shown fully again, for the whole time (after a click, or while the pointer is over it).
    fn hold(&mut self) {
        if self.start.elapsed().as_millis() > note::FADE_IN {
            self.start = Instant::now() - Duration::from_millis(note::FADE_IN as u64);
        }
    }
}

/// The timer of the fade.
pub fn tick() {
    let over = THUMB.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return false };
        let Some(t) = g.as_mut() else { return false };
        // (stepped aside for Mark up: nothing fades nor goes until it is back, or gone)
        if t.hidden {
            return false;
        }
        // (on its way in: nothing else moves until it is there)
        if t.enter.is_some() {
            t.arrive();
            return false;
        }
        // (let go after a swipe: it slides off the screen, or back into place)
        if let Some((from, gone, at)) = t.settle {
            match thumb::settle_at(from, gone, at.elapsed().as_millis()) {
                Some(dx) => t.slide(dx),
                None if gone => return true,
                None => {
                    t.settle = None;
                    t.slide(0.0);
                }
            }
            t.hold();
        }
        if t.pointer_over() || t.press.is_some() {
            t.hold();
        }
        // (a card from another computer slides in from the screen's edge, and pulses once in)
        let mut slid = 1.0;
        if let Some((at, dist)) = t.slide_in {
            let ms = anim::since(at).as_secs_f32() * 1000.0;
            match thumb::slide_at(ms, dist, anim::reduced()) {
                Some(d) => {
                    t.slide(d);
                    slid = thumb::slide_alpha(ms);
                    t.hold();
                }
                None => {
                    t.slide_in = None;
                    t.slide(0.0);
                    if super::signal::may_show() {
                        t.pulse = Some((None, anim::now()));
                    }
                }
            }
        }
        // (the frames of the pulse; once over, drawn without it)
        if let Some((_, at)) = t.pulse {
            if anim::since(at).as_secs_f32() >= crate::ui::signal::PULSE_S || anim::reduced() {
                t.pulse = None;
            }
            t.render();
        } else if t.easing {
            // (a button's hover or press still easing)
            t.render();
        }
        match note::alpha_at(t.start.elapsed().as_millis(), thumb::hold_ms(t.card)) {
            Some(a) => {
                t.surface.set_alpha((a as f32 * thumb::swipe_alpha(t.dx) * slid).round() as u8);
                false
            }
            None => true,
        }
    });
    if over {
        close();
    }
}

pub fn event(ev: Ev) {
    let act = THUMB.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return None };
        let t = g.as_mut()?;
        // (pressed while it is still on its way in: it is there at once)
        if matches!(ev, Ev::MouseDown(..)) {
            t.arrived();
        }
        match ev {
            Ev::Draw(dirty) => {
                t.surface.blit(dirty);
                None
            }
            Ev::MouseDown(x, y) => {
                if t.settle.is_some() {
                    return None;
                }
                let (mx, my) = pointer();
                let on = t.item_at(x, y);
                t.press = Some((mx, my, on == Some(Item::Picture)));
                t.gesture = None;
                t.track = (Instant::now(), 0.0, 0.0);
                // (a button held down shows it at once, firmer than its hover)
                if let Some(b) = on.filter(|i| *i != Item::Picture) {
                    t.lit.press.down(Some(b));
                    t.render();
                }
                None
            }
            Ev::MouseMove(x, y) => {
                // The card held and moved on: to the right it follows the pointer (a swipe,
                // from anywhere on it); any other way from the picture, the picture is dragged
                // out as a file. Neither is a click any more.
                if let Some((px, py, on_picture)) = t.press {
                    let (mx, my) = pointer();
                    let (dx, dy) = ((mx - px) as f32, (my - py) as f32);
                    if t.gesture.is_none() {
                        t.gesture = thumb::gesture(dx, dy, on_picture);
                        // (no click any more: a button held down eases back; a swipe takes
                        // the hover off the card, as on Windows)
                        if t.gesture.is_some() {
                            t.let_go();
                        }
                        if t.gesture == Some(thumb::Gesture::Swipe) && t.view.hover.take().is_some() {
                            t.render();
                        }
                    }
                    match t.gesture {
                        Some(thumb::Gesture::Swipe) => {
                            let (_, _, last) = t.track;
                            t.track = (Instant::now(), last, dx.max(0.0));
                            t.slide(dx.max(0.0));
                            t.hold();
                            return None;
                        }
                        Some(thumb::Gesture::Drag) => {
                            t.press = None;
                            t.gesture = None;
                            DRAG.with(|d| d.set(true));
                            return None;
                        }
                        _ => {}
                    }
                }
                let h = t.item_at(x, y);
                if h != t.view.hover {
                    t.view.hover = h;
                    t.render();
                }
                None
            }
            Ev::Exited => {
                if t.lit.press.held().is_some() {
                    t.lit.press.release();
                    t.view.hover = None;
                    t.render();
                } else if t.view.hover.take().is_some() {
                    t.render();
                }
                None
            }
            Ev::MouseUp(x, y) => {
                t.press = None;
                if t.lit.press.held().is_some() {
                    t.lit.press.release();
                    t.render();
                }
                // (let go after a swipe: it goes when far or fast enough, else back; never a click)
                if t.gesture.take() == Some(thumb::Gesture::Swipe) {
                    let (at, before, now) = t.track;
                    let ms = at.elapsed().as_secs_f32() * 1000.0 + 16.0;
                    let speed = (now - before).max(0.0) / ms;
                    let gone = thumb::swipe_away(t.dx, speed);
                    t.settle = Some((t.dx, gone, Instant::now()));
                    return None;
                }
                t.item_at(x, y)
            }
            _ => None,
        }
    });
    if DRAG.with(|d| d.replace(false)) {
        drag_out();
    }
    if let Some(item) = act {
        perform(item);
    }
}

/// The events of the flying picture's window: it only draws (the mouse goes through it).
pub fn fly_event(ev: Ev) {
    if let Ev::Draw(dirty) = ev {
        THUMB.with(|c| {
            if let Some(f) = c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).and_then(|t| t.fly.as_ref()) {
                f.surface.blit(dirty);
            }
        });
    }
}

thread_local! {
    /// A drag of the picture is to begin (asked while the card was held).
    static DRAG: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The file a drag of the card carries: the one the card names (a PDF, a recording), or, for a
/// screenshot, a PNG written for it into Skyshot's own temporary folder (anything there older
/// than a day goes).
fn drag_file(file: Option<PathBuf>, img: &Image, k: f64, clear: bool) -> Option<PathBuf> {
    if let Some(f) = file.filter(|f| f.exists()) {
        return Some(f);
    }
    let dir = std::env::temp_dir().join("Skyshot drag");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(list) = std::fs::read_dir(&dir) {
        for e in list.flatten() {
            let old = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).map(|d| d.as_secs() > 86_400).unwrap_or(false);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let path = dir.join(format!("Screenshot {stamp}.png"));
    let png = output::encode_cut_at(img, "png", clear, (k * 100.0).round() as u32)?;
    super::overlay::write_beside(&path, &png).then_some(path)
}

/// The card's picture dragged into another program, as its file (macOS runs the drag from
/// the mouse event under way; the card stays, and its time starts again).
fn drag_out() {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
    let Some((file, img, k, clear)) = THUMB.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|t| (t.file.clone(), t.img.clone(), t.k, t.clear)))) else { return };
    let Some(path) = drag_file(file, &img, k, clear) else { return };
    super::log(&format!("thumb: dragging {}", path.display()));
    THUMB.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return };
        let Some(t) = g.as_mut() else { return };
        t.hold();
        unsafe {
            let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let ev: Option<Retained<AnyObject>> = msg_send![&*app, currentEvent];
            let Some(ev) = ev else { return };
            let url: Retained<AnyObject> = msg_send![class!(NSURL), fileURLWithPath: &*NSString::from_str(&path.to_string_lossy())];
            let item: objc2::rc::Allocated<AnyObject> = msg_send![class!(NSDraggingItem), alloc];
            let item: Retained<AnyObject> = msg_send![item, initWithPasteboardWriter: &*url];
            // (the picture itself is what follows the pointer, as large as on the card)
            let png = output::encode_cut(&img, "png", clear).unwrap_or_default();
            let data: Retained<AnyObject> = msg_send![class!(NSData), dataWithBytes: png.as_ptr() as *const std::ffi::c_void, length: png.len()];
            let image: objc2::rc::Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
            let image: Option<Retained<AnyObject>> = msg_send![image, initWithData: &*data];
            let (pw, ph) = thumb::fit(img.w, img.h, 1.0);
            let m = M as f64;
            let frame = NSRect::new(NSPoint::new(m + (W as f64 - pw as f64) / 2.0, m + (thumb::PIC_H as f64 - ph as f64) / 2.0), NSSize::new(pw as f64, ph as f64));
            let _: () = msg_send![&*item, setDraggingFrame: frame, contents: image.as_deref()];
            let items: Retained<AnyObject> = msg_send![class!(NSArray), arrayWithObject: &*item];
            let view = &t.surface.view;
            let _: Option<Retained<AnyObject>> = msg_send![&**view, beginDraggingSessionWithItems: &*items, event: &*ev, source: &**view];
        }
    });
}

/// For the tests: the file a drag of the card would carry now.
pub fn test_drag_file() -> Option<PathBuf> {
    let (file, img, k, clear) = THUMB.with(|c| c.borrow().as_ref().map(|t| (t.file.clone(), t.img.clone(), t.k, t.clear)))?;
    drag_file(file, &img, k, clear)
}

fn perform(item: Item) {
    let (card, file) = THUMB.with(|c| c.borrow().as_ref().map(|t| (t.card, t.file.clone()))).unwrap_or((Card::Shot, None));
    match item {
        Item::Close => close_by_user(),
        // (a recording's picture trims it, as its Trim button does)
        Item::Picture | Item::Trim if card == Card::Film => {
            close();
            if let Some(f) = file {
                super::trim::open(&f);
            }
        }
        Item::Trim => {}
        // The overlay opens on the picture, as "Mark up" in the history does, and the card
        // goes; or it stays, as it was, with one note why.
        Item::MarkUp if card == Card::Shot => {
            if let Err(why) = mark_up() {
                crate::notify("Skyshot", why.words());
            }
        }
        Item::MarkUp => {}
        Item::Print => {
            // (the card goes; Skyshot's print window opens on the picture)
            let Some((img, clear)) = THUMB.with(|c| c.borrow().as_ref().map(|t| (t.img.clone(), t.clear))) else { return };
            close();
            // (the card is gone: its picture is taken as it is, copied only if still shared)
            let img = if clear { output::on_white(&img) } else { Arc::unwrap_or_clone(img) };
            if !super::print::open(img) {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The print window could not be opened.");
            }
        }
        Item::Folder => {
            close();
            if let Some(f) = file {
                super::files::reveal(&f);
            }
        }
        Item::Picture => {
            // Pinned where the card is: its bottom right corner at the card's, on the screen.
            let Some((img, x, y, k, clear)) = THUMB.with(|c| {
                let g = c.borrow();
                let t = g.as_ref()?;
                let (w, h) = (t.img.w as f64 / t.k, t.img.h as f64 / t.k);
                let (sx, sy) = (t.x + W as f64, t.y + H as f64);
                let screen = capture::screen_at(t.x + 1.0, t.y + 1.0)?;
                let (vx, vy, _, _) = screen.visible;
                Some((t.img.clone(), (sx - w).max(vx), (sy - h).max(vy), t.k, t.clear))
            }) else {
                return;
            };
            close();
            if super::pin::count() >= crate::ui::pin::MAX {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "Pin limit reached. Close a pinned picture and try again.");
            } else if super::pin::open_with(Arc::unwrap_or_clone(img), x, y, k, clear) {
                // (the card is gone: the picture it became says so)
                super::pin::sign_newest("Pinned", true, true);
            } else {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The picture could not be pinned.");
            }
        }
        Item::Copy | Item::Save => {
            let Some((img, k, clear)) = THUMB.with(|c| c.borrow().as_ref().map(|t| (t.img.clone(), t.k, t.clear))) else { return };
            // (the PNG says the density the picture was taken at)
            let said = if item == Item::Copy {
                let copied = if clear { super::overlay::copy_clear(&img, k) } else { super::overlay::copy_out(img, k) };
                if copied {
                    "Copied"
                } else {
                    "Could not copy"
                }
            } else {
                // (as any save: into the folder chosen in Settings, or where the save dialog
                // says when "Ask where to save each file" is on; cancelled there, nothing)
                let Some(path) = output::target(false, "Screenshot", "png", 0) else { return };
                let ok = output::encode_cut_at(&img, "png", clear, (k * 100.0).round() as u32).map(|d| super::overlay::write_beside(&path, &d)).unwrap_or(false);
                // (the capture was counted when it was taken: saving it again from its card is
                // no new one, as on Windows)
                if ok {
                    "Saved"
                } else {
                    if std::fs::metadata(&path).map(|m| m.len() == 0).unwrap_or(false) {
                        let _ = std::fs::remove_file(&path);
                    }
                    "Could not save"
                }
            };
            // (done: that button pulses and the quiet click is heard, as on Windows'
            // `said_on`)
            let done = matches!(said, "Copied" | "Saved");
            let shown = THUMB.with(|c| {
                let mut g = c.borrow_mut();
                let Some(t) = g.as_mut() else { return false };
                t.view.label = said.into();
                // (what was done shows, until the pointer moves)
                t.view.hover = None;
                t.hold();
                if done && super::signal::may_show() {
                    t.pulse = Some((Some(item), anim::now()));
                }
                t.render();
                true
            });
            if shown && done {
                crate::sound::play(crate::sound::Sound::TextCopied);
            }
        }
    }
}

/// Mark up from the card: the card steps aside (it is never in a capture, but it is in the
/// way), the overlay opens on its picture, and once it is open the card goes. When it does not
/// open, or cannot now (asked first, so nothing even flickers), the card is back as it was, with
/// its picture and the time it had left; the reason comes back, to be said once.
fn mark_up() -> Result<(), super::markup::Refused> {
    use super::markup::Refused;
    super::overlay::can_open()?;
    let img = THUMB.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let t = g.as_mut()?;
        // (a picture still flying in goes; the card is all there for when it is back)
        t.arrived();
        t.hidden = true;
        Some(Arc::unwrap_or_clone(std::mem::replace(&mut t.img, Arc::new(Image { w: 0, h: 0, px: Vec::new() }))))
    });
    let Some(img) = img else { return Err(Refused::Empty) };
    let began = Instant::now();
    let hide = || {
        THUMB.with(|c| {
            if let Some(t) = c.borrow().as_ref() {
                super::markup::step_aside(&t.surface);
            }
        })
    };
    let back = |img: Image| {
        THUMB.with(|c| {
            if let Some(t) = c.borrow_mut().as_mut() {
                if img.w > 0 && img.h > 0 {
                    t.img = Arc::new(img);
                }
                t.hidden = false;
                // (the time it was away is not counted from what it had left)
                t.start += began.elapsed();
                super::markup::step_back(&t.surface, false, true);
            }
        })
    };
    super::markup::mark_up(img, hide, super::overlay::try_open_picture, close, back)
}

/// For the live tests: whether the card is on the screen now.
pub fn test_shown() -> bool {
    use objc2::msg_send;
    THUMB.with(|c| c.borrow().as_ref().map(|t| unsafe { msg_send![&*t.surface.win, isVisible] }).unwrap_or(false))
}

/// For the tests: what kind of card shows, and the file it names.
pub fn test_card() -> Option<(Card, Option<PathBuf>)> {
    THUMB.with(|c| c.borrow().as_ref().map(|t| (t.card, t.file.clone())))
}

/// For the tests: how many cards were shown, whether one is open, and what it says.
pub fn test_state() -> (u32, bool, String) {
    (SHOWN.with(|n| n.get()), is_open(), THUMB.with(|c| c.borrow().as_ref().map(|t| t.view.label.clone()).unwrap_or_default()))
}

/// For the tests: as if that part of the card was clicked.
pub fn test_click(item: Item) {
    perform(item);
}

/// For the tests: the card as drawn (with its shadow's room), as a PNG at `path`.
pub fn test_save(path: &std::path::Path) {
    THUMB.with(|c| {
        if let Some(t) = c.borrow().as_ref() {
            // (premultiplied BGRA into a plain picture over white, to be looked at)
            let mut px = t.surface.buf.clone();
            for p in px.chunks_exact_mut(4) {
                let a = p[3] as u32;
                for ch in &mut p[..3] {
                    *ch = (*ch as u32 + (255 - a)).min(255) as u8;
                }
                p[3] = 255;
            }
            let img = Image { w: t.surface.w as u32, h: t.surface.h as u32, px };
            let _ = std::fs::write(path, output::encode_png(&img).unwrap_or_default());
        }
    });
}

/// For the tests: where the card is on the screen (points, without the shadow's room).
pub fn test_rect() -> Option<(f64, f64, f64, f64)> {
    THUMB.with(|c| c.borrow().as_ref().map(|t| (t.x, t.y, W as f64, H as f64)))
}

/// For the tests (`SKYSHOT_THUMB_SWIPE=1`): the card pressed and moved with a pointer of the
/// test's own, as a hand would: a short slow swipe (it comes back), a move to the left from the
/// strip (nothing), a far swipe from the picture (it goes, and pins nothing). Each step is
/// logged.
pub fn test_swipe() {
    let Some((x, y, s)) = THUMB.with(|c| c.borrow().as_ref().map(|t| (t.x, t.y, t.s))) else {
        super::log("thumb swipe test: no card");
        return;
    };
    let px = move |ux: f32, uy: f32| (((M + ux) * s) as i32, ((M + uy) * s) as i32);
    let at = move |dx: f64, dy: f64| TEST_POINTER.with(|t| t.set(Some((x + W as f64 / 2.0 + dx, y + 40.0 + dy))));
    let state = || THUMB.with(|c| c.borrow().as_ref().map(|t| (t.dx, t.settle.is_some())));
    // 1: a short slow swipe from the picture
    at(0.0, 0.0);
    event(Ev::MouseDown(px(W / 2.0, 40.0).0, px(W / 2.0, 40.0).1));
    for i in 1..=6 {
        at(i as f64 * 6.0, 1.0);
        event(Ev::MouseMove(0, 0));
    }
    super::log(&format!("thumb swipe test: a short swipe: {:?}", state()));
    super::later(0.3, move || {
        event(Ev::MouseUp(px(W / 2.0, 40.0).0, px(W / 2.0, 40.0).1));
        super::later(0.4, move || {
            super::log(&format!("thumb swipe test: let go slowly at 36: back {:?}; open {}", state(), is_open()));
            // 2: from the strip to the left
            let strip = px(30.0, thumb::PIC_H + 20.0);
            TEST_POINTER.with(|t| t.set(Some((x + 30.0, y + thumb::PIC_H as f64 + 20.0))));
            event(Ev::MouseDown(strip.0, strip.1));
            TEST_POINTER.with(|t| t.set(Some((x - 10.0, y + thumb::PIC_H as f64 + 22.0))));
            event(Ev::MouseMove(0, 0));
            super::log(&format!("thumb swipe test: to the left from the strip: {:?}", state()));
            event(Ev::MouseUp(strip.0, strip.1));
            // 3: far, from the picture
            super::later(0.3, move || {
                let pins = super::pin::count();
                at(0.0, 0.0);
                event(Ev::MouseDown(px(W / 2.0, 40.0).0, px(W / 2.0, 40.0).1));
                for i in 1..=5 {
                    at(i as f64 * 24.0, 0.0);
                    event(Ev::MouseMove(0, 0));
                }
                event(Ev::MouseUp(px(W / 2.0, 40.0).0, px(W / 2.0, 40.0).1));
                super::log(&format!("thumb swipe test: a far swipe let go: {:?}", state()));
                super::later(0.5, move || {
                    TEST_POINTER.with(|t| t.set(None));
                    super::log(&format!("thumb swipe test: after it: open {}; pinned {} -> {}", is_open(), pins, super::pin::count()));
                });
            });
        });
    });
}

/// For the live test of the flight: the flying window's frame (points), its sharing type,
/// and whether Skyshot's captures leave it out. None when the card did not fly.
pub fn test_fly() -> Option<([f64; 4], usize, bool)> {
    THUMB.with(|c| c.borrow().as_ref().and_then(|t| t.fly.as_ref()).map(|f| (fly::frame_of(&f.surface), fly::sharing(&f.surface), fly::kept_out(&f.surface))))
}

/// For the live test of the flight: where the card's picture lies on the screen (points).
pub fn test_slot() -> Option<[f64; 4]> {
    THUMB.with(|c| {
        c.borrow().as_ref().map(|t| {
            let k = t.surface.scale;
            let (sx, sy) = thumb::slot(t.small.width(), t.small.height(), t.s);
            let win = fly::frame_of(&t.surface);
            [win[0] + sx as f64 / k, win[1] + sy as f64 / k, t.small.width() as f64 / k, t.small.height() as f64 / k]
        })
    })
}

/// For the live test of the flight: whether the flying window is gone, the way in over, how
/// much of the card has grown in, and how much of it shows (0 to 1).
pub fn test_arrival() -> Option<(bool, bool, f32, f64)> {
    THUMB.with(|c| c.borrow().as_ref().map(|t| (t.fly.is_none(), t.enter.is_none(), t.grown, unsafe { objc2::msg_send![&*t.surface.win, alphaValue] })))
}

/// For the tests: the picture the card shows.
pub fn test_image() -> Option<Image> {
    THUMB.with(|c| c.borrow().as_ref().map(|t| (*t.img).clone()))
}
