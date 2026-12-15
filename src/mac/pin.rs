//! The windows of pinned screenshots on a Mac (how one is drawn: ui/pin.rs). A pinned picture
//! stays above the other windows, where it was taken, and never takes the keyboard nor brings
//! Skyshot forward. Dragged, it moves; the wheel or a pinch makes it larger or smaller about
//! the pointer; a double click or the middle button closes it; its buttons copy it, save it and
//! close it. Its pen (Mark up) opens the picture in the capture overlay (markup.rs): the pin
//! steps aside meanwhile and goes once the overlay is open.

use super::capture;
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT, NONACTIVATING};
use crate::config;
use crate::output::{self, Image};
use crate::ui::pin::{self, Item, View, M};
use std::cell::{Cell, RefCell};
use std::time::Instant;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use tiny_skia::Pixmap;

struct Pin {
    id: u32,
    surface: Surface,
    img: Image,
    pm: Pixmap,
    zoom: f32,
    /// The picture's top-left corner on the screen (points, from the top-left of the main one).
    x: f64,
    y: f64,
    /// Pixels to the point of the screen it is on.
    k: f64,
    /// A freeform area: what lies outside its shape is see-through, on the screen and when it
    /// is copied, saved or sent (`ui::pin::prepare_clear`).
    clear: bool,
    /// How much of the window the last fade asked for (None: whole, never faded).
    fading_to: Cell<Option<f32>>,
    /// Counts the steps of a pinch: the picture is drawn again properly after the last one.
    pinch_gen: Cell<u32>,
    /// Pixels to the point of the screen it was taken on: what a copy or a file of it says
    /// (a later capture on another screen does not change it).
    density: f64,
    over: bool,
    hover: Option<Item>,
    /// The button the mouse went down on.
    press: Option<Item>,
    /// Being dragged: where the pointer holds the picture (points from its corner), and whether
    /// it has moved yet.
    drag: Option<((f64, f64), bool)>,
    /// When and where the last click was let go (a second one soon after closes the picture).
    last_up: Option<(Instant, i32, i32)>,
    /// The wheel's fine movement not yet a whole step.
    wheel: f64,
    /// Being made larger or smaller by a corner: which one, and where the picture stood and how
    /// large it was (points; pixels) when the button went down, and how far from that corner
    /// the pointer took hold of it (points).
    resize: Option<(pin::Corner, f64, f64, i32, i32, (f64, f64))>,
    /// Another computer of the group can show it: the button that pins it there shows.
    send: bool,
    /// The computers it was sent to be pinned on (as `sync::pin_targets` names them).
    sent: Vec<String>,
    /// The sign of what was just done (ui/signal.rs: the picture pulses, a chip with the word
    /// on it), and since when; with the drawing under it, which each of its frames starts from
    /// (a large picture is slow to draw again). As on Windows (win/pin.rs).
    sign: Option<(&'static str, Instant)>,
    base: Option<Vec<u8>>,
    /// How lit the buttons are, eased (ui/pin.rs `Lit`: they fade in and out with the pointer,
    /// a hover eases in and out, a button held down is firmer at once), and the parts of the
    /// drawing under them as they were before the buttons were drawn (`pin::tools_rects`), with
    /// the buffer's and the picture's size then, for their frames (`tools_frame`). As on
    /// Windows (win/pin.rs).
    lit: pin::Lit<Item>,
    bare: Vec<([i32; 4], Vec<u8>)>,
    drawn: (i32, i32, i32, i32),
}

enum Act {
    None,
    Copy,
    Save,
    Close,
    /// Pinned on another computer of the group too.
    Send,
    /// Skyshot's print window opens on it; it stays pinned.
    Print,
    /// Opened in the capture overlay to be marked up; the pin goes once it is open.
    MarkUp,
}

/// Where the pointer is (points); a test puts it somewhere of its own instead.
fn pointer() -> (f64, f64) {
    TEST_POINTER.with(|t| t.get()).unwrap_or_else(capture::mouse)
}

thread_local! {
    static TEST_POINTER: Cell<Option<(f64, f64)>> = const { Cell::new(None) };
    static PINS: RefCell<Vec<Pin>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u32> = const { Cell::new(1) };
    /// A pinch heard but not shown yet: the pin and how much larger, all its steps together.
    static PINCHED: Cell<Option<(u32, f64)>> = const { Cell::new(None) };
    /// The frames of the signs and the buttons are being drawn now (`sign_frames`, on the
    /// timer itself): no need to ask for it again.
    static IN_FRAMES: Cell<bool> = const { Cell::new(false) };
}

/// Asks for frames (`Timer::Signal`, which `sign_frames` serves) while a pin's buttons are still
/// on their way (`moving`).
fn want_frames(moving: bool) {
    if moving && !IN_FRAMES.with(|f| f.get()) {
        super::start_timer(super::Timer::Signal, 1.0 / 60.0);
    }
}

impl Pin {
    /// Fades the whole window to `to` (`pin::REST` while the pointer is elsewhere, 1 on it), in
    /// `pin::FADE_MS` and eased out as on Windows; at once when motion is to be reduced.
    fn fade(&self, to: f32) {
        unsafe {
            let now: f64 = msg_send![&*self.surface.win, alphaValue];
            // (a fade already going there is left to finish)
            if self.fading_to.get() == Some(to) || (self.fading_to.get().is_none() && (now - to as f64).abs() < 0.001) {
                return;
            }
            self.fading_to.set(Some(to));
            super::log(&format!("pin: fading from {now:.2} to {to:.2}"));
            if super::settings::reduce_motion() {
                let _: () = msg_send![&*self.surface.win, setAlphaValue: to as f64];
                return;
            }
            let _: () = msg_send![class!(NSAnimationContext), beginGrouping];
            let ctx: Retained<AnyObject> = msg_send![class!(NSAnimationContext), currentContext];
            let _: () = msg_send![&*ctx, setDuration: pin::FADE_MS as f64 / 1000.0];
            let ease: Retained<AnyObject> = msg_send![class!(CAMediaTimingFunction), functionWithName: &*objc2_foundation::NSString::from_str("easeOut")];
            let _: () = msg_send![&*ctx, setTimingFunction: &*ease];
            let anim: Retained<AnyObject> = msg_send![&*self.surface.win, animator];
            let _: () = msg_send![&*anim, setAlphaValue: to as f64];
            let _: () = msg_send![class!(NSAnimationContext), endGrouping];
        }
    }

    /// Zoomed to `zoom` about the point under the pointer, quickly: while the wheel or the
    /// fingers move, the picture as it was last drawn is only stretched to the new size, and it
    /// is drawn again properly once they have rested `pin::SETTLE_MS`.
    fn zoom_quick(&mut self, zoom: f32) {
        if zoom == self.zoom {
            return;
        }
        let (pw, ph) = self.size();
        // (at a zoom's first step the drawing loses its buttons and grip, so that they are not
        // stretched with the picture; they come back with the proper drawing after it)
        if !self.surface.is_stretched() && self.over {
            let v = View { pm: &self.pm, zoom: self.zoom, over: false, hover: None, send: self.send };
            let (bw, bh) = (self.surface.w, self.surface.h);
            pin::draw_with(&mut self.surface.buf, bw, bh, self.k as f32, pw, ph, &v, self.clear);
            // (they come back with the proper drawing, as they were: no fading in then)
            self.lit = pin::Lit::still(self.over, self.hover);
            self.bare.clear();
        }
        let (mx, my) = pointer();
        let (fx, fy) = ((mx - self.x) * self.k / pw as f64, (my - self.y) * self.k / ph as f64);
        self.zoom = zoom;
        let (nw, nh) = self.size();
        self.x = mx - fx * nw as f64 / self.k;
        self.y = my - fy * nh as f64 / self.k;
        // (the buffer's picture and room, as drawn, made as much larger as the picture)
        let mm = self.m();
        let r = nw as f64 / (self.surface.w - 2 * mm).max(1) as f64;
        let k = self.k;
        self.surface.stretch_to(self.x - mm as f64 * r / k, self.y - mm as f64 * r / k, self.surface.w as f64 * r / k, self.surface.h as f64 * r / k);
        let gen = self.pinch_gen.get() + 1;
        self.pinch_gen.set(gen);
        let id = self.id;
        super::later(pin::SETTLE_MS as f64 / 1000.0, move || {
            PINS.with(|pins| {
                if let Ok(mut pins) = pins.try_borrow_mut() {
                    if let Some(p) = pins.iter_mut().find(|p| p.id == id && p.pinch_gen.get() == gen) {
                        p.show();
                        p.recheck_over();
                    }
                }
            });
        });
    }

    /// Zoomed to `zoom` about the point under the pointer; (pw, ph) is the size before.
    fn zoom_to(&mut self, zoom: f32, pw: i32, ph: i32) {
        if zoom == self.zoom {
            return;
        }
        let (mx, my) = pointer();
        let (fx, fy) = ((mx - self.x) * self.k / pw as f64, (my - self.y) * self.k / ph as f64);
        self.zoom = zoom;
        let (nw, nh) = self.size();
        self.x = mx - fx * nw as f64 / self.k;
        self.y = my - fy * nh as f64 / self.k;
        self.show();
        self.recheck_over();
    }

    /// The picture's size on the screen, in pixels.
    fn size(&self) -> (i32, i32) {
        pin::size(self.img.w, self.img.h, self.zoom)
    }

    /// The room around the picture, in pixels.
    fn m(&self) -> i32 {
        (M * self.k as f32).round() as i32
    }

    /// Draws the picture and puts the window where it stands, at its size. True while its
    /// buttons are still on their way (frames are asked for then).
    fn show(&mut self) -> bool {
        let (pw, ph) = self.size();
        let m = self.m();
        let (lw, lh) = (pw + 2 * m, ph + 2 * m);
        let k = self.k;
        self.surface.resize(self.x - m as f64 / k, self.y - m as f64 / k, lw as f64 / k, lh as f64 / k);
        let moving = self.lit.step(self.over, self.hover);
        let v = View { pm: &self.pm, zoom: self.zoom, over: self.over, hover: self.hover, send: self.send };
        let (bw, bh) = (self.surface.w, self.surface.h);
        pin::draw_bare(&mut self.surface.buf, bw, bh, k as f32, pw, ph, &v, self.clear);
        // (what lies under the buttons is kept: their frames start from it)
        self.bare = pin::tools_rects(bw, bh, k as f32, pw, ph, self.send).into_iter().map(|r| (r, pin::part_of(&self.surface.buf, bw, r))).collect();
        self.drawn = (bw, bh, pw, ph);
        pin::draw_tools(&mut self.surface.buf, bw, bh, k as f32, pw, ph, &v, &self.lit);
        want_frames(moving);
        // (the sign over it: the drawing is kept, for its next frames to start from)
        self.base = None;
        if let Some((word, at)) = self.sign {
            self.base = Some(self.surface.buf.clone());
            pin::draw_signal(&mut self.surface.buf, bw, bh, k as f32, pw, ph, word, crate::ui::anim::since(at).as_secs_f32());
        }
        self.surface.invalidate(None);
        moving
    }

    /// A frame of the buttons alone (they fade in or out, a hover or a press eases): only the
    /// parts of the drawing they lie in are drawn again, from what lay under them, and shown;
    /// the picture is not drawn again. (Under a sign its kept drawing is changed, which the
    /// sign's next frame shows.) True while they are still on their way. As win/pin.rs.
    fn tools_frame(&mut self) -> bool {
        let moving = self.lit.step(self.over, self.hover);
        // (while a zoom goes on, its stretched drawing shows: the proper one comes after it)
        if self.surface.is_stretched() {
            return moving;
        }
        let (pw, ph) = self.size();
        let (bw, bh, k) = (self.surface.w, self.surface.h, self.k as f32);
        // (nothing kept to start from, or the buttons are not where they were: drawn whole)
        let same = self.drawn == (bw, bh, pw, ph) && self.bare.iter().map(|(r, _)| *r).eq(pin::tools_rects(bw, bh, k, pw, ph, self.send));
        if self.bare.is_empty() || !same {
            return self.show();
        }
        let v = View { pm: &self.pm, zoom: self.zoom, over: self.over, hover: self.hover, send: self.send };
        let signed = self.base.as_ref().is_some_and(|b| b.len() == self.surface.buf.len());
        let buf: &mut [u8] = match self.base.as_mut() {
            Some(b) if signed => b,
            _ => &mut self.surface.buf,
        };
        for (r, part) in &self.bare {
            pin::put_part(buf, bw, *r, part);
        }
        pin::draw_tools(buf, bw, bh, k, pw, ph, &v, &self.lit);
        if !signed {
            // (only the rows of the buttons and the grip are shown again)
            let (top, bottom) = self.bare.iter().fold((bh, 0), |(t, b), (r, _)| (t.min(r[1]), b.max(r[3])));
            self.surface.invalidate(Some((0, top, bw, bottom)));
        }
        moving
    }

    /// Stops the fade between whole and resting where it stands now (the way out goes on from
    /// there: fade.rs).
    fn hold_alpha(&self) {
        unsafe {
            let now: f64 = msg_send![&*self.surface.win, alphaValue];
            let _: () = msg_send![class!(NSAnimationContext), beginGrouping];
            let ctx: Retained<AnyObject> = msg_send![class!(NSAnimationContext), currentContext];
            let _: () = msg_send![&*ctx, setDuration: 0.0f64];
            let anim: Retained<AnyObject> = msg_send![&*self.surface.win, animator];
            let _: () = msg_send![&*anim, setAlphaValue: now];
            let _: () = msg_send![class!(NSAnimationContext), endGrouping];
            let _: () = msg_send![&*self.surface.win, setAlphaValue: now];
        }
        self.fading_to.set(None);
    }

    /// Shows the sign of what was just done (`word`: "Copied", "Pinned") on the picture.
    fn sign(&mut self, word: &'static str) {
        // (no pulse with less motion: its word is by the pointer, where it is said)
        if crate::ui::anim::reduced() {
            return;
        }
        self.sign = Some((word, crate::ui::anim::now()));
        self.show();
        super::start_timer(super::Timer::Signal, 1.0 / 60.0);
    }

    /// A frame of the sign: the drawing under it, and the sign as it is now; once over, the
    /// drawing alone. True while it goes on.
    fn sign_frame(&mut self) -> bool {
        let Some((word, at)) = self.sign else { return false };
        let t = crate::ui::anim::since(at).as_secs_f32();
        // (the picture only pulses: over with the pulse)
        let over = t >= crate::ui::signal::PULSE_S;
        if over {
            self.sign = None;
        }
        // (while a zoom goes on, its stretched drawing shows: the proper one comes after it)
        if self.surface.is_stretched() {
            return !over;
        }
        let (pw, ph) = self.size();
        let (bw, bh, k) = (self.surface.w, self.surface.h, self.k as f32);
        match self.base.as_ref().filter(|b| b.len() == self.surface.buf.len()) {
            Some(base) => {
                self.surface.buf.copy_from_slice(base);
                if over {
                    self.base = None;
                } else {
                    pin::draw_signal(&mut self.surface.buf, bw, bh, k, pw, ph, word, t);
                }
                self.surface.invalidate(None);
            }
            None => {
                self.show();
            }
        }
        !over
    }

    /// Only puts the window where the picture stands, as it is drawn: while it is dragged the
    /// picture is not drawn again, so it keeps up with the mouse.
    fn place(&mut self) {
        let (pw, ph) = self.size();
        let m = self.m();
        let k = self.k;
        self.surface.resize(self.x - m as f64 / k, self.y - m as f64 / k, (pw + 2 * m) as f64 / k, (ph + 2 * m) as f64 / k);
    }

    /// The button at a point of the window (pixels of its buffer).
    fn item_at(&self, cx: i32, cy: i32) -> Option<Item> {
        let (pw, ph) = self.size();
        let (x, y) = ((cx - self.m()) as f32, (cy - self.m()) as f32);
        pin::items_with(pw, ph, self.k as f32, self.send).into_iter().find(|(_, [bx, by, bw, bh])| x >= *bx && x < bx + bw && y >= *by && y < by + bh).map(|(it, _)| it)
    }

    /// The corner under a point of the window, where no button is.
    fn corner_at(&self, cx: i32, cy: i32) -> Option<pin::Corner> {
        if self.item_at(cx, cy).is_some() {
            return None;
        }
        let (pw, ph) = self.size();
        pin::corner_at((cx - self.m()) as f32, (cy - self.m()) as f32, pw, ph, self.k as f32)
    }

    /// The pointer for what is under it: the diagonal arrows over a corner.
    fn set_cursor(&self, corner: Option<pin::Corner>) {
        unsafe {
            let cur: Retained<AnyObject> = match corner {
                // (from a corner of a frame, both ways)
                Some(pin::Corner::TopLeft | pin::Corner::BottomRight) => msg_send![class!(NSCursor), frameResizeCursorFromPosition: 3usize, inDirections: 3usize],
                Some(_) => msg_send![class!(NSCursor), frameResizeCursorFromPosition: 9usize, inDirections: 3usize],
                None => msg_send![class!(NSCursor), arrowCursor],
            };
            let _: () = msg_send![&*cur, set];
        }
    }

    /// Whether a point of the window is on the picture itself (not its shadow).
    fn on_picture(&self, cx: i32, cy: i32) -> bool {
        let (pw, ph) = self.size();
        let m = self.m();
        cx >= m && cx < m + pw && cy >= m && cy < m + ph
    }

    /// Whether the pointer is on the picture now, as the screen has it: within the picture's
    /// place, and this window the top one there. (Not from the window's own events: while a
    /// zoom stretches the window those are off by the stretch, and a window resized under the
    /// pointer can be told the pointer left it when it did not.)
    fn pointer_on(&self) -> bool {
        let (mx, my) = pointer();
        let (pw, ph) = self.size();
        if !(mx >= self.x && mx < self.x + pw as f64 / self.k && my >= self.y && my < self.y + ph as f64 / self.k) {
            return false;
        }
        // (a test's pointer is on whatever it says)
        if TEST_POINTER.with(|t| t.get()).is_some() {
            return true;
        }
        let top: isize = unsafe {
            let screens: Option<Retained<AnyObject>> = msg_send![class!(NSScreen), screens];
            let main: Option<Retained<AnyObject>> = screens.and_then(|s| msg_send![&*s, firstObject]);
            let Some(main) = main else { return true };
            let f: objc2_foundation::NSRect = msg_send![&*main, frame];
            msg_send![class!(NSWindow), windowNumberAtPoint: objc2_foundation::NSPoint::new(mx, f.size.height - my), belowWindowWithWindowNumber: 0isize]
        };
        top == self.surface.number()
    }

    /// After a zoom, or a fade that waited: whole while the pointer is on the picture, a little
    /// see-through while it is not, and the buttons with it.
    fn recheck_over(&mut self) {
        if self.drag.is_some() || self.resize.is_some() {
            return;
        }
        let on = self.pointer_on();
        self.fade(if on { 1.0 } else { pin::REST });
        if on != self.over {
            self.over = on;
            if !on {
                self.hover = None;
            }
            self.show();
        }
    }
}

/// How many pictures are pinned.
pub fn count() -> usize {
    PINS.with(|p| p.try_borrow().map(|p| p.len()).unwrap_or(0))
}

/// The pinned picture under a point of the screen (points from the top-left of the main one):
/// the point is on the picture itself, not its shadow, and the picture's window is the top one
/// there (not under another pinned picture, nor under another program's window or menu). None
/// while the pictures are being worked on.
pub fn at(x: f64, y: f64) -> Option<u32> {
    PINS.with(|pins| {
        let pins = pins.try_borrow().ok()?;
        let on = |p: &Pin| {
            let (pw, ph) = p.size();
            x >= p.x && x < p.x + pw as f64 / p.k && y >= p.y && y < p.y + ph as f64 / p.k
        };
        if !pins.iter().any(on) {
            return None;
        }
        // (AppKit counts from the bottom-left of the main screen)
        let top: isize = unsafe {
            let screens: Option<Retained<AnyObject>> = msg_send![class!(NSScreen), screens];
            let main: Option<Retained<AnyObject>> = msg_send![&*screens?, firstObject];
            let f: objc2_foundation::NSRect = msg_send![&*main?, frame];
            msg_send![class!(NSWindow), windowNumberAtPoint: objc2_foundation::NSPoint::new(x, f.size.height - y), belowWindowWithWindowNumber: 0isize]
        };
        pins.iter().find(|p| on(p) && p.surface.number() == top).map(|p| p.id)
    })
}

/// (main thread) Pins a picture (pixels of the screen it was taken on, `k` to the point) with
/// its top-left corner at (x, y) in points. False when it could not be (too many are pinned
/// already, or no window could be made).
/// Does `f` with the pin `id`, when it is there and free.
fn with_pin(id: u32, f: impl FnOnce(&mut Pin)) {
    PINS.with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            if let Some(x) = p.iter_mut().find(|x| x.id == id) {
                f(x);
            }
        }
    });
}

/// The picture pinned last shows the sign of what was done (`word`: "Pinned"): it pulses; its
/// word by the pointer (`by_pointer`), with the quiet click (`click`). One confirmation for a
/// new pin from anywhere, as on Windows: from the card (by the pointer, with the click), from
/// the capture (by the pointer, the shutter its one sound), from another computer (only the
/// pulse, its note says the rest).
pub fn sign_newest(word: &'static str, by_pointer: bool, click: bool) {
    if click {
        crate::sound::play(crate::sound::Sound::TextCopied);
    }
    if !super::signal::may_show() {
        return;
    }
    PINS.with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            if let Some(x) = p.last_mut() {
                x.sign(word);
            }
        }
    });
    if by_pointer {
        super::signal::chip_by_pointer(word);
    }
}

/// The frames of the signs on pinned pictures and of their buttons while those fade in or out,
/// or a hover or a press eases (signal.rs `frame`, on `Timer::Signal`); true while one goes on.
pub fn sign_frames() -> bool {
    IN_FRAMES.with(|f| f.set(true));
    let any = PINS.with(|p| {
        let Ok(mut p) = p.try_borrow_mut() else { return true };
        let mut any = false;
        for x in p.iter_mut() {
            // (the buttons first: under a sign they change its kept drawing, which its frame shows)
            if x.lit.busy() {
                any |= x.tools_frame();
            }
            any |= x.sign_frame();
        }
        any
    });
    IN_FRAMES.with(|f| f.set(false));
    any
}

/// (before the screen is taken) Every sign on a pinned picture goes at once: it is never in a
/// screenshot. True when there was one.
pub fn hush() -> bool {
    PINS.with(|p| {
        let Ok(mut p) = p.try_borrow_mut() else { return false };
        let mut any = false;
        for x in p.iter_mut().filter(|x| x.sign.is_some()) {
            x.sign = None;
            x.show();
            unsafe {
                let _: () = msg_send![&*x.surface.win, display];
            }
            any = true;
        }
        any
    })
}

/// For the live test: the sign on the pinned picture made last (its word), if one shows.
pub fn test_sign() -> Option<&'static str> {
    PINS.with(|p| p.try_borrow().ok().and_then(|p| p.last().and_then(|x| x.sign.map(|s| s.0))))
}

pub fn open(img: Image, x: f64, y: f64, k: f64) -> bool {
    open_with(img, x, y, k, false)
}

/// The same; `clear` for a freeform area, whose outside stays see-through.
pub fn open_with(img: Image, x: f64, y: f64, k: f64, clear: bool) -> bool {
    if count() >= pin::MAX {
        return false;
    }
    let Some(pm) = (if clear { pin::prepare_clear(&img) } else { pin::prepare(&img) }) else { return false };
    let id = NEXT.with(|n| n.replace(n.get() + 1));
    let m = (M as f64 * k).round() / k;
    // (a picture larger than most of the screen, a long page above all, is pinned at a size
    // that fits on it, in its middle: at its own size it went far off the screen)
    let mut zoom = 1.0f32;
    let (mut x, mut y) = (x, y);
    if let Some(screen) = capture::screen_at(x + 1.0, y + 1.0).or_else(|| capture::screens().into_iter().next()) {
        let (vx, vy, vw, vh) = screen.visible;
        let (w0, h0) = (img.w as f64 / k, img.h as f64 / k);
        let fit = (vw * 0.8 / w0).min(vh * 0.8 / h0);
        if fit < 1.0 {
            zoom = (fit as f32).max(pin::least_zoom(img.w, img.h));
            x = vx + (vw - w0 * zoom as f64) / 2.0;
            y = vy + (vh - h0 * zoom as f64) / 2.0;
        }
    }
    let (w, h) = (img.w as f64 * zoom as f64 / k, img.h as f64 * zoom as f64 / k);
    // (a panel that never takes the keyboard nor brings Skyshot forward)
    let Some(surface) = Surface::new_styled(Kind::Pinned(id), x - m, y - m, w + 2.0 * m, h + 2.0 * m, k, LEVEL_FLOAT, false, false, NONACTIVATING) else { return false };
    let mut p = Pin { id, surface, img, pm, zoom, x, y, k, density: k, over: false, hover: None, press: None, drag: None, last_up: None, wheel: 0.0, resize: None, send: false, sent: Vec::new(), clear, fading_to: Cell::new(None), pinch_gen: Cell::new(0), sign: None, base: None, lit: pin::Lit::still(false, None), bare: Vec::new(), drawn: (0, 0, 0, 0) };
    p.show();
    p.surface.show(false);
    PINS.with(|pins| pins.borrow_mut().push(p));
    super::log(&format!("pin: a picture pinned at {x:.0}, {y:.0} ({} now)", count()));
    // (whole for a moment, then a little see-through unless the pointer is on it)
    super::later(pin::REST_AFTER_MS as f64 / 1000.0, move || {
        // (from where the pointer really is: a pin made under a still pointer has heard no move)
        PINS.with(|pins| {
            if let Ok(mut pins) = pins.try_borrow_mut() {
                if let Some(p) = pins.iter_mut().find(|p| p.id == id) {
                    p.recheck_over();
                }
            }
        });
    });
    // (pinches for it, when the tap could not be made before)
    super::watch_pinches();
    true
}

/// Sends the picture to be pinned on every computer it can be pinned on, and says how it went.
fn send_all(pin: u32, img: Image, k: f64, clear: bool, targets: Vec<(String, String)>) {
    let Some(png) = output::encode_cut_at(&img, "png", clear, (k * 100.0).round() as u32) else { return };
    let went: Vec<String> = targets.iter().filter(|(id, _)| crate::sync::send_pin(id, png.clone())).map(|(id, _)| id.clone()).collect();
    PINS.with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            if let Some(x) = p.iter_mut().find(|x| x.id == pin) {
                for id in &went {
                    if !x.sent.contains(id) {
                        x.sent.push(id.clone());
                    }
                }
            }
        }
    });
    match went.len() {
        0 => crate::notify("Skyshot", "The picture could not be sent. Are the other computers still connected?"),
        n if n == targets.len() => crate::notify(&format!("Pinned on {n} computers"), ""),
        n => crate::notify(&format!("Pinned on {n} of {} computers", targets.len()), "Not every computer could be reached."),
    }
}

/// Sends the picture to be pinned on that computer (with the density it was taken at), and
/// says how it went. (Sent there a second time it is not pinned twice: that computer keeps
/// the one it has, see `arrived`.)
fn send_to(pin: u32, img: Image, k: f64, clear: bool, (id, name): (String, String)) {
    let sent = output::encode_cut_at(&img, "png", clear, (k * 100.0).round() as u32).map(|png| crate::sync::send_pin(&id, png)).unwrap_or(false);
    if sent {
        // (remembered: the list shows a tick beside this computer from now on)
        PINS.with(|p| {
            if let Ok(mut p) = p.try_borrow_mut() {
                if let Some(x) = p.iter_mut().find(|x| x.id == pin) {
                    if !x.sent.contains(&id) {
                        x.sent.push(id.clone());
                    }
                }
            }
        });
        crate::notify(&format!("Pinned on {name}"), "");
    } else {
        crate::notify("Skyshot", "The picture could not be sent. Is that computer still connected?");
    }
}

/// The pictures other computers of the group asked this one to pin, on their way to the main
/// thread.
static ARRIVED: std::sync::Mutex<Vec<(Vec<u8>, String)>> = std::sync::Mutex::new(Vec::new());

/// (a connection's thread) A picture to pin came: it is handed to the main thread.
pub fn arrived_elsewhere(png: Vec<u8>, from: String) {
    let first = ARRIVED.lock().map(|mut a| {
        a.push((png, from));
        a.len() == 1
    });
    if first.unwrap_or(false) {
        super::pin_arrived(0);
    }
}

/// (main thread) The pictures that came to be pinned: each at its own size (a pixel of it to a
/// pixel of the screen) in the middle of the screen the pointer is on, with a note that says
/// where it is from. Never into the clipboard nor the history.
pub fn arrived(_ptr: usize) {
    let came: Vec<(Vec<u8>, String)> = ARRIVED.lock().map(|mut a| std::mem::take(&mut *a)).unwrap_or_default();
    for (png, from) in came {
        // (the switch may have been turned off while it was on its way)
        // (also when "Show pictures pinned from my other computers" was turned off meanwhile)
        if !config::get().share_pins || !crate::sync::active() {
            continue;
        }
        // (a freeform area keeps its see-through outside here too)
        let Some((img, clear)) = output::decode_png_clear(&png) else { continue };
        let (mx, my) = capture::mouse();
        let Some(screen) = capture::screen_at(mx, my) else { continue };
        let k = screen.scale;
        let (vx, vy, vw, vh) = screen.visible;
        let (w, h) = (img.w as f64 / k, img.h as f64 / k);
        let x = (vx + (vw - w) / 2.0).max(vx + 20.0);
        let y = (vy + (vh - h) / 2.0).max(vy + 20.0);
        let name = if from.is_empty() { "another computer".to_string() } else { from };
        // (the very picture is pinned here already: it is not pinned a second time)
        let here = PINS.with(|p| p.try_borrow().map(|p| p.iter().any(|x| x.img.w == img.w && x.img.h == img.h && x.img.px == img.px)).unwrap_or(false));
        if here {
            super::log(&format!("pin: the picture from {name} is pinned here already"));
            crate::notify(&format!("Already pinned here, from {name}"), "");
            continue;
        }
        super::log(&format!("pin: a picture of {} x {} px came from {name} to be pinned", img.w, img.h));
        if open_with(img, x, y, k, clear) {
            // (it pulses once there; the note says where it came from)
            sign_newest("Pinned", false, false);
            crate::notify(&format!("Pinned from {name}"), "");
        } else {
            crate::notify("Skyshot", &format!("A picture came from {name} to be pinned, but too many are pinned here already."));
        }
    }
}

fn close(id: u32) {
    let gone = PINS.with(|p| {
        let mut p = p.try_borrow_mut().ok()?;
        let i = p.iter().position(|x| x.id == id)?;
        Some(p.remove(i))
    });
    if let Some(p) = gone {
        p.surface.close();
    }
}

/// The user closed the pin (its X, a double click, the middle button): it takes no clicks from
/// now on and fades from as it shows now to nothing in 110 ms (fade.rs `fade_out`, as Windows'
/// win/fade.rs: never in a screenshot, taken away before one); at once with less motion (audit
/// P08). Mark up and the tests still close it at once (`close`).
fn close_by_user(id: u32) {
    let gone = PINS.with(|p| {
        let mut p = p.try_borrow_mut().ok()?;
        let i = p.iter().position(|x| x.id == id)?;
        Some(p.remove(i))
    });
    let Some(p) = gone else { return };
    p.hold_alpha();
    super::fade::fade_out(p.surface);
}

/// Mark up from a pin: it steps aside (out of the screen the overlay is opened over), the
/// overlay opens on a copy of its picture, and once that is open the pin goes. When it does not
/// open, or cannot now (asked first, so nothing even flickers), the pin is back exactly as it
/// was: its picture, its place, its size. The reason comes back, to be said once.
fn mark_up(id: u32) -> Result<(), super::markup::Refused> {
    use super::markup::Refused;
    super::overlay::can_open()?;
    let Some(img) = PINS.with(|p| p.try_borrow().ok()?.iter().find(|x| x.id == id).map(|x| x.img.clone())) else { return Err(Refused::Empty) };
    let with = |f: &dyn Fn(&Surface)| {
        PINS.with(|p| {
            if let Some(x) = p.borrow().iter().find(|x| x.id == id) {
                f(&x.surface);
            }
        })
    };
    super::markup::mark_up(img, || with(&super::markup::step_aside), super::overlay::try_open_picture, || close(id), |_| with(&|s| super::markup::step_back(s, false, false)))
}

fn perform(id: u32, act: Act) {
    // (with the density it was taken at: the PNG says it, whatever the last capture was)
    let copy = || {
        PINS.with(|p| {
            let p = p.try_borrow().ok()?;
            let x = p.iter().find(|x| x.id == id)?;
            Some((Image { w: x.img.w, h: x.img.h, px: x.img.px.clone() }, x.density))
        })
    };
    let clear = PINS.with(|p| p.try_borrow().ok().and_then(|p| p.iter().find(|x| x.id == id).map(|x| x.clear))).unwrap_or(false);
    match act {
        Act::None => {}
        Act::Close => close_by_user(id),
        Act::MarkUp => {
            if let Err(why) = mark_up(id) {
                crate::notify("Skyshot", why.words());
            }
        }
        Act::Print => {
            let Some((img, _)) = copy() else { return };
            // (a freeform area on white)
            let img = if clear { output::on_white(&img) } else { img };
            if !super::print::open(img) {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The print window could not be opened.");
            }
        }
        Act::Send => {
            let Some((img, k)) = copy() else { return };
            let targets = crate::sync::pin_targets();
            let sent = PINS.with(|p| p.try_borrow().ok().and_then(|p| p.iter().find(|x| x.id == id).map(|x| x.sent.clone()))).unwrap_or_default();
            match targets.len() {
                0 => crate::notify("No computer to pin on", "Another computer of your group has to be connected, with a Skyshot that knows this."),
                1 => send_to(id, img, k, clear, targets[0].clone()),
                _ => {
                    // (more than one: a short list at the pointer, to pick the computer from;
                    // a tick stands beside each one the picture went to already; "All
                    // computers" first: one click pins it on every one)
                    let names: Vec<String> = std::iter::once("All computers".to_string()).chain(targets.iter().map(|t| t.1.clone())).collect();
                    let all = targets.iter().all(|t| sent.contains(&t.0));
                    let marks: Vec<bool> = std::iter::once(all).chain(targets.iter().map(|t| sent.contains(&t.0))).collect();
                    super::pick::open("Pin on", &names, &marks, move |i| {
                        if i == 0 {
                            send_all(id, img, k, clear, targets);
                        } else if let Some(t) = targets.get(i - 1) {
                            send_to(id, img, k, clear, t.clone());
                        }
                    });
                }
            }
        }
        Act::Copy => {
            let Some((img, k)) = copy() else { return };
            let copied = if clear { super::overlay::copy_clear(&img, k) } else { super::overlay::copy_out(img, k) };
            if copied {
                // (said on the picture itself: it pulses, "Copied" on it, and the quiet click)
                crate::sound::play(crate::sound::Sound::TextCopied);
                if super::signal::may_show() {
                    with_pin(id, |p| p.sign("Copied"));
                    // (the word beside the pointer: the picture itself only pulses)
                    super::signal::chip_by_pointer("Copied");
                }
            } else {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The picture could not be copied. It is still pinned: try again.");
            }
        }
        Act::Save => {
            let Some((img, k)) = copy() else { return };
            let Some(path) = output::target(false, "Screenshot", "png", 0) else { return };
            let ok = output::encode_cut_at(&img, "png", clear, (k * 100.0).round() as u32).map(|d| super::overlay::write_beside(&path, &d)).unwrap_or(false);
            if !ok {
                if std::fs::metadata(&path).map(|m| m.len() == 0).unwrap_or(false) {
                    let _ = std::fs::remove_file(&path);
                }
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The picture could not be saved. It is still pinned: try again, or copy it.");
                return;
            }
            config::count(config::Counted::Shot);
            crate::sound::play(crate::sound::Sound::Shutter);
            // (the picture pulses and "Saved" shows by the pointer; the note of the file stays)
            if super::signal::may_show() {
                with_pin(id, |p| p.sign("Saved"));
                super::signal::chip_by_pointer("Saved");
            }
            if config::get().toasts {
                crate::notify("Screenshot saved", &path.to_string_lossy());
            }
        }
    }
}

pub fn event(id: u32, ev: Ev) {
    let act = PINS.with(|pins| {
        let Ok(mut pins) = pins.try_borrow_mut() else { return Act::None };
        let Some(p) = pins.iter_mut().find(|p| p.id == id) else { return Act::None };
        match ev {
            Ev::Draw(dirty) => {
                p.surface.blit(dirty);
                Act::None
            }
            Ev::MouseMove(cx, cy) => {
                // Resizing: the box from the corner across to the pointer, the shape kept, that
                // corner staying where it is.
                if let Some((corner, x0, y0, pw0, ph0, hold)) = p.resize {
                    let k = p.k;
                    let (ax, ay) = match corner {
                        pin::Corner::BottomRight => (x0, y0),
                        pin::Corner::BottomLeft => (x0 + pw0 as f64 / k, y0),
                        pin::Corner::TopRight => (x0, y0 + ph0 as f64 / k),
                        pin::Corner::TopLeft => (x0 + pw0 as f64 / k, y0 + ph0 as f64 / k),
                    };
                    // (the corner follows the pointer from where it was taken hold of: taken a
                    // little inside, the picture does not jump smaller at the first move)
                    let (mx, my) = pointer();
                    let (mx, my) = (mx - hold.0, my - hold.1);
                    let zoom = pin::zoom_for(((mx - ax).abs() * k) as f32, ((my - ay).abs() * k) as f32, p.img.w, p.img.h);
                    if zoom != p.zoom {
                        p.zoom = zoom;
                        let (nw, nh) = p.size();
                        let (nx, ny) = pin::anchored(corner, (x0 * k).round() as i32, (y0 * k).round() as i32, pw0, ph0, nw, nh);
                        (p.x, p.y) = (nx as f64 / k, ny as f64 / k);
                        p.show();
                    }
                    return Act::None;
                }
                if let Some(((dx, dy), _)) = p.drag {
                    let (mx, my) = pointer();
                    (p.x, p.y) = (mx - dx, my - dy);
                    p.drag = Some(((dx, dy), true));
                    p.place();
                    return Act::None;
                }
                // (from where the pointer is on the screen: while a zoom stretches the window, the
                // window's own numbers are off by the stretch)
                let over = if p.surface.is_stretched() { p.pointer_on() } else { p.on_picture(cx, cy) };
                // (the pointer came onto the picture: whether another computer can show it)
                if over && !p.over {
                    p.send = !crate::sync::pin_targets().is_empty();
                }
                let hover = if over { p.item_at(cx, cy) } else { None };
                p.set_cursor(if over { p.corner_at(cx, cy) } else { None });
                if over != p.over {
                    p.fade(if over { 1.0 } else { pin::REST });
                }
                if over != p.over || hover != p.hover {
                    let came = over != p.over;
                    p.over = over;
                    p.hover = hover;
                    // (onto the picture or off it: drawn whole, its hairline lit or not; from
                    // button to button only the buttons are drawn again, as their hover eases)
                    let moving = if came { p.show() } else { p.tools_frame() };
                    want_frames(moving);
                }
                Act::None
            }
            // (a window resized under the pointer, by a zoom, can be told the pointer left when it
            // is still on the picture: that is not a leaving)
            Ev::Exited if p.pointer_on() => Act::None,
            Ev::Exited => {
                if p.drag.is_none() && p.resize.is_none() {
                    p.fade(pin::REST);
                }
                if p.drag.is_none() && (p.over || p.hover.is_some()) {
                    p.over = false;
                    p.hover = None;
                    p.press = None;
                    p.lit.press.release();
                    p.show();
                }
                Act::None
            }
            Ev::MouseDown(cx, cy) => {
                if !p.on_picture(cx, cy) {
                    return Act::None;
                }
                p.press = p.item_at(cx, cy);
                // (a button held down shows it at once: firmer than its hover)
                if p.press.is_some() {
                    p.lit.press.down(p.press);
                    let moving = p.tools_frame();
                    want_frames(moving);
                }
                if let (None, Some(corner)) = (p.press, p.corner_at(cx, cy)) {
                    let (pw, ph) = p.size();
                    let (w, h) = (pw as f64 / p.k, ph as f64 / p.k);
                    let (gx, gy) = match corner {
                        pin::Corner::BottomRight => (p.x + w, p.y + h),
                        pin::Corner::BottomLeft => (p.x, p.y + h),
                        pin::Corner::TopRight => (p.x + w, p.y),
                        pin::Corner::TopLeft => (p.x, p.y),
                    };
                    let (mx, my) = pointer();
                    p.resize = Some((corner, p.x, p.y, pw, ph, (mx - gx, my - gy)));
                    return Act::None;
                }
                if p.press.is_none() {
                    let (mx, my) = pointer();
                    p.drag = Some(((mx - p.x, my - p.y), false));
                }
                Act::None
            }
            Ev::MouseUp(cx, cy) => {
                // (the end of a resize: never the first click of a double click that closes)
                if p.resize.take().is_some() {
                    p.last_up = None;
                    return Act::None;
                }
                if let Some((_, moved)) = p.drag.take() {
                    if moved {
                        // (it may have been dropped on a screen with another scaling)
                        let (pw, ph) = p.size();
                        if let Some(sc) = capture::screen_at(p.x + pw as f64 / p.k / 2.0, p.y + ph as f64 / p.k / 2.0) {
                            if (sc.scale - p.k).abs() > 0.01 {
                                p.zoom *= (sc.scale / p.k) as f32;
                                p.k = sc.scale;
                                p.surface.set_scale(sc.scale);
                            }
                        }
                        p.show();
                        p.last_up = None;
                        return Act::None;
                    }
                    // A second click soon after the first one, about where it was: closed.
                    let twice = p.last_up.map(|(t, x, y)| t.elapsed().as_millis() < 450 && (x - cx).abs() < 8 && (y - cy).abs() < 8).unwrap_or(false);
                    p.last_up = Some((Instant::now(), cx, cy));
                    return if twice { Act::Close } else { Act::None };
                }
                if p.lit.press.held().is_some() {
                    p.lit.press.release();
                    let moving = p.tools_frame();
                    want_frames(moving);
                }
                match p.press.take().filter(|it| p.item_at(cx, cy) == Some(*it)) {
                    Some(Item::Copy) => Act::Copy,
                    Some(Item::Save) => Act::Save,
                    Some(Item::Close) => Act::Close,
                    Some(Item::Send) => Act::Send,
                    Some(Item::Print) => Act::Print,
                    Some(Item::MarkUp) => Act::MarkUp,
                    None => Act::None,
                }
            }
            Ev::MiddleUp(..) => Act::Close,
            Ev::Wheel(dy, precise) => {
                // Larger or smaller, about the point under the pointer (stretched while it turns).
                p.wheel += if precise { dy / 10.0 } else { dy.signum() };
                while p.wheel.abs() >= 1.0 {
                    let up = p.wheel > 0.0;
                    p.wheel -= p.wheel.signum();
                    let zoom = pin::zoomed(p.zoom, up, p.img.w, p.img.h);
                    p.zoom_quick(zoom);
                }
                Act::None
            }
            Ev::Magnify(m) => {
                // A pinch: larger or smaller by as much as the fingers moved, about the pointer,
                // within the wheel's limits.
                // (as small and as large as the wheel takes it: `least_zoom`, `most_zoom`)
                let zoom = (p.zoom * (1.0 + m.max(-0.9)) as f32).clamp(pin::least_zoom(p.img.w, p.img.h), pin::most_zoom(p.img.w, p.img.h));
                p.zoom_quick(zoom);
                Act::None
            }
            _ => Act::None,
        }
    });
    perform(id, act);
}

/// A step of a pinch on a pinned picture. The trackpad sends many small steps, more than a large
/// picture can be drawn again: they are added up and shown together once the run loop is free,
/// so the picture keeps up with the fingers and the pinch never waits on a drawing.
pub fn pinch(id: u32, m: f64) {
    let (was, f) = match PINCHED.with(|p| p.get()) {
        Some((to, f)) if to == id => (true, f),
        _ => (false, 1.0),
    };
    PINCHED.with(|p| p.set(Some((id, f * (1.0 + m.clamp(-0.5, 1.0))))));
    if !was {
        super::later(0.0, || {
            if let Some((id, f)) = PINCHED.with(|p| p.take()) {
                event(id, Ev::Magnify(f - 1.0));
            }
        });
    }
}

/// For the tests (`SKYSHOT_PIN_SEND_TEST=file.png`): that picture pinned, the pointer as if on
/// it (whether the button to pin it elsewhere shows), and its button pressed.
pub fn test_send() {
    let Some(img) = super::test_env("SKYSHOT_PIN_SEND_TEST").and_then(|p| std::fs::read(p).ok()).and_then(|d| output::decode_png(&d)) else { return };
    let k = capture::screen_at(200.0, 200.0).map(|s| s.scale).unwrap_or(2.0);
    open(img, 200.0, 200.0, k);
    let Some(id) = PINS.with(|p| p.borrow().last().map(|p| p.id)) else { return };
    let shows = PINS.with(|p| {
        let mut p = p.borrow_mut();
        let p = p.iter_mut().find(|p| p.id == id)?;
        p.send = !crate::sync::pin_targets().is_empty();
        p.over = true;
        p.show();
        let (pw, ph) = p.size();
        Some((p.send, pin::items_with(pw, ph, p.k as f32, p.send).iter().any(|(it, _)| *it == Item::Send)))
    });
    super::log(&format!("pin send test: computers to pin on {:?}; the button shows {shows:?}", crate::sync::pin_targets().iter().map(|t| t.1.clone()).collect::<Vec<_>>()));
    perform(id, Act::Send);
}

/// For the tests: `SKYSHOT_PIN_TEST=file.png` pins that picture at (200, 200) points, makes it
/// larger by three turns of the wheel, and writes how it stands into the log.
/// For the tests: `SKYSHOT_PIN_HOVER_TEST=file.png` pins that picture with the test's own
/// pointer in its middle and never moved, zooms it in and out with the wheel and a pinch, adds
/// a leaving the window is told of while the pointer is still on it, then takes the pointer
/// away: how see-through the window is after each (1 whole, 0.8 resting).
pub fn test_hover() {
    let Some(img) = super::test_env("SKYSHOT_PIN_HOVER_TEST").and_then(|p| std::fs::read(p).ok()).and_then(|d| output::decode_png(&d)) else { return };
    let k = capture::screen_at(200.0, 200.0).map(|s| s.scale).unwrap_or(2.0);
    // (the pointer is on the picture from the start, as after a click on the card)
    TEST_POINTER.with(|t| t.set(Some((200.0 + img.w as f64 / k / 3.0, 200.0 + img.h as f64 / k / 3.0))));
    if !open(img, 200.0, 200.0, k) {
        return;
    }
    let Some(id) = PINS.with(|p| p.borrow().last().map(|p| p.id)) else { return };
    let alpha = move || PINS.with(|p| p.borrow().iter().find(|p| p.id == id).map(|p| -> (f64, bool) { (unsafe { objc2::msg_send![&*p.surface.win, alphaValue] }, p.over) }));
    super::later(1.8, move || {
        super::log(&format!("pin hover test: 1.8 s after pinning under a still pointer: {:?}", alpha()));
        for _ in 0..4 {
            event(id, Ev::Wheel(1.0, false));
        }
        for _ in 0..7 {
            event(id, Ev::Wheel(-1.0, false));
        }
        for _ in 0..10 {
            pinch(id, 0.03);
        }
        for _ in 0..10 {
            pinch(id, -0.03);
        }
        // (the window is told the pointer left, though it is still on the picture)
        event(id, Ev::Exited);
        super::later(0.6, move || {
            super::log(&format!("pin hover test: after zooming in and out and a leaving told while still on it: {:?}", alpha()));
            // (the pointer really goes away)
            TEST_POINTER.with(|t| t.set(Some((5000.0, 5000.0))));
            event(id, Ev::Exited);
            super::later(0.6, move || {
                super::log(&format!("pin hover test: after the pointer went away: {:?}", alpha()));
                TEST_POINTER.with(|t| t.set(None));
            });
        });
    });
}

pub fn test_drive() {
    let Some(img) = super::test_env("SKYSHOT_PIN_TEST").and_then(|p| std::fs::read(p).ok()).and_then(|d| output::decode_png(&d)) else { return };
    let k = capture::screen_at(200.0, 200.0).map(|s| s.scale).unwrap_or(2.0);
    let ok = open(img, 200.0, 200.0, k);
    let key = PINS.with(|p| p.borrow().last().map(|p| unsafe { objc2::msg_send![&*p.surface.win, isKeyWindow] }).unwrap_or(false));
    super::log(&format!("pin test: pinned {ok}; it has the keyboard: {key}"));
    super::later(1.4, || {
        let a: Option<f64> = PINS.with(|p| p.borrow().last().map(|p| unsafe { objc2::msg_send![&*p.surface.win, alphaValue] }));
        super::log(&format!("pin test: after 1.4 s the window shows {a:?}"));
    });
    // (`SKYSHOT_PIN_QUICK_SHOTS=folder`: the drawing with the pointer on the picture (its
    // buttons), and as it is stretched at a zoom's first step (without them), as PNGs)
    if let Some(dir) = super::test_env("SKYSHOT_PIN_QUICK_SHOTS") {
        super::later(1.45, move || {
            let dir = std::path::PathBuf::from(dir);
            let save = |p: &Pin, name: &str| {
                let img = Image { w: p.surface.w as u32, h: p.surface.h as u32, px: p.surface.buf.clone() };
                let _ = std::fs::write(dir.join(name), output::encode_png(&img).unwrap_or_default());
            };
            PINS.with(|pins| {
                if let Some(p) = pins.borrow_mut().last_mut() {
                    p.over = true;
                    p.show();
                    save(p, "pin-over.png");
                    let z = pin::zoomed(p.zoom, true, p.img.w, p.img.h);
                    p.zoom_quick(z);
                    save(p, "pin-quick.png");
                    super::log(&format!("pin test: a quick zoom's first step, stretched {}", p.surface.is_stretched()));
                }
            });
        });
    }
    super::later(1.5, || {
        let id = PINS.with(|p| p.borrow().last().map(|p| p.id));
        if let Some(id) = id {
            for _ in 0..3 {
                event(id, Ev::Wheel(1.0, false));
            }
            // (and a pinch: out by half, then in by a quarter, as the trackpad sends it in steps)
            let z0 = PINS.with(|p| p.borrow().iter().find(|p| p.id == id).map(|p| p.zoom));
            for _ in 0..5 {
                event(id, Ev::Magnify(0.1));
            }
            let z1 = PINS.with(|p| p.borrow().iter().find(|p| p.id == id).map(|p| p.zoom));
            for _ in 0..5 {
                event(id, Ev::Magnify(-0.05));
            }
            let z2 = PINS.with(|p| p.borrow().iter().find(|p| p.id == id).map(|p| p.zoom));
            for _ in 0..80 {
                event(id, Ev::Magnify(0.2));
            }
            let z3 = PINS.with(|p| p.borrow().iter().find(|p| p.id == id).map(|p| p.zoom));
            for _ in 0..80 {
                event(id, Ev::Magnify(-0.2));
            }
            let z4 = PINS.with(|p| p.borrow().iter().find(|p| p.id == id).map(|p| p.zoom));
            super::log(&format!("pin test: pinched from {z0:?} out to {z1:?}, in to {z2:?}; far out {z3:?}, far in {z4:?}"));
            // (which picture a pinch would go to: in its middle, on its shadow, and far away)
            let place = PINS.with(|p| p.borrow().iter().find(|p| p.id == id).map(|p| (p.x, p.y, p.size(), p.k)));
            if let Some((x, y, (pw, ph), k)) = place {
                let mid = at(x + pw as f64 / k / 2.0, y + ph as f64 / k / 2.0);
                super::log(&format!("pin test: the picture {id} at its middle: {mid:?}, on its shadow: {:?}, far away: {:?}", at(x - 2.0, y - 2.0), at(x - 4000.0, y - 4000.0)));
            }
            // (back as the wheel left it, for what follows)
            PINS.with(|p| {
                if let (Some(p), Some(z)) = (p.borrow_mut().iter_mut().find(|p| p.id == id), z0) {
                    let (pw, ph) = p.size();
                    p.zoom_to(z, pw, ph);
                }
            });
            // (the pinch as the trackpad sends it: twenty small steps added up and shown once)
            let zoom = || PINS.with(|p| p.borrow().iter().find(|p| p.id == id).map(|p| p.zoom));
            for _ in 0..20 {
                pinch(id, 0.01);
            }
            let held = zoom();
            super::later(0.05, move || {
                let zoom = PINS.with(|p| p.borrow().iter().find(|p| p.id == id).map(|p| p.zoom));
                super::log(&format!("pin test: twenty steps of a pinch: right away {held:?}, then {zoom:?}"));
                if let (Some(z), Some(p)) = (z0, zoom) {
                    let _ = p;
                    PINS.with(|ps| {
                        if let Some(p) = ps.borrow_mut().iter_mut().find(|p| p.id == id) {
                            let (pw, ph) = p.size();
                            p.zoom_to(z, pw, ph);
                        }
                    });
                }
            });
            PINS.with(|p| {
                if let Some(p) = p.borrow_mut().iter_mut().find(|p| p.id == id) {
                    super::log(&format!("pin test: zoom {:.2}, window {} x {} px", p.zoom, p.surface.w, p.surface.h));
                    // (what a step of dragging costs: drawn again before, only moved now)
                    let t0 = Instant::now();
                    p.show();
                    let drawn = t0.elapsed().as_secs_f64() * 1000.0;
                    let (x0, y0) = (p.x, p.y);
                    let t0 = Instant::now();
                    for i in 0..10 {
                        p.x = x0 + i as f64 * 3.0;
                        p.y = y0 + i as f64 * 2.0;
                        p.place();
                    }
                    let moved = t0.elapsed().as_secs_f64() * 1000.0 / 10.0;
                    let f: objc2_foundation::NSRect = unsafe { objc2::msg_send![&*p.surface.win, frame] };
                    super::log(&format!("pin test: a step of dragging: drawing again {drawn:.1} ms, only moving {moved:.2} ms; window now at x {:.0} (moved {:.0} points)", f.origin.x, p.x - x0));
                }
            });
        }
    });
    // (its bottom right corner taken and pulled 120 points right and down, then its top left
    // corner pulled back in: the corner across stays where it is, the shape stays)
    super::later(3.0, || {
        let Some(id) = PINS.with(|p| p.borrow().last().map(|p| p.id)) else { return };
        let at = |id: u32| PINS.with(|p| p.borrow().iter().find(|p| p.id == id).map(|p| (p.x, p.y, p.size(), p.m(), p.k)));
        let Some((x, y, (pw, ph), m, k)) = at(id) else { return };
        // (the pointer is where the press is, 3 pixels inside the corner, and is then moved by
        // that much: the corner follows it from where it was taken hold of)
        TEST_POINTER.with(|t| t.set(Some((x + (pw - 3) as f64 / k, y + (ph - 3) as f64 / k))));
        event(id, Ev::MouseDown(m + pw - 3, m + ph - 3));
        TEST_POINTER.with(|t| t.set(Some((x + (pw - 3) as f64 / k + 120.0, y + (ph - 3) as f64 / k + 120.0))));
        event(id, Ev::MouseMove(0, 0));
        event(id, Ev::MouseUp(0, 0));
        let Some((x1, y1, (pw1, ph1), m1, _)) = at(id) else { return };
        super::log(&format!("pin test: bottom right pulled: {pw} x {ph} -> {pw1} x {ph1} px; top left stayed {}; shape kept {}; the corner under the pointer {}", (x1 - x).abs() < 0.6 && (y1 - y).abs() < 0.6, ((pw1 as f64 / ph1 as f64) - (pw as f64 / ph as f64)).abs() < 0.02, ((x1 + (pw1 - 3) as f64 / k) - (x + (pw - 3) as f64 / k + 120.0)).abs() < 2.0 || ((y1 + (ph1 - 3) as f64 / k) - (y + (ph - 3) as f64 / k + 120.0)).abs() < 2.0));
        let (right, bottom) = (x1 + pw1 as f64 / k, y1 + ph1 as f64 / k);
        TEST_POINTER.with(|t| t.set(Some((x1 + 2.0 / k, y1 + 2.0 / k))));
        event(id, Ev::MouseDown(m1 + 2, m1 + 2));
        TEST_POINTER.with(|t| t.set(Some((x1 + 2.0 / k + 150.0, y1 + 2.0 / k + 150.0))));
        event(id, Ev::MouseMove(0, 0));
        event(id, Ev::MouseUp(0, 0));
        TEST_POINTER.with(|t| t.set(None));
        if let Some((x2, y2, (pw2, ph2), _, _)) = at(id) {
            super::log(&format!("pin test: top left pulled in: {pw1} x {ph1} -> {pw2} x {ph2} px; bottom right stayed {}; still pinned {}", ((x2 + pw2 as f64 / k) - right).abs() < 0.6 && ((y2 + ph2 as f64 / k) - bottom).abs() < 0.6, count()));
        }
    });
    super::later(4.0, || {
        let id = PINS.with(|p| p.borrow().last().map(|p| p.id));
        if let Some(id) = id {
            event(id, Ev::MiddleUp(0, 0));
        }
        super::log(&format!("pin test: after the middle button, pinned {}", count()));
    });
}

/// For the tests: the last picture pinned: whether it is a freeform one, where it stands
/// (points), and its size (pixels); `save` gets the window as drawn, over white.
pub fn test_last(save: Option<&std::path::Path>) -> Option<(bool, f64, f64, u32, u32)> {
    PINS.with(|p| {
        let p = p.borrow();
        let x = p.last()?;
        if let Some(path) = save {
            let mut px = x.surface.buf.clone();
            for q in px.chunks_exact_mut(4) {
                let a = q[3] as u32;
                for ch in &mut q[..3] {
                    *ch = (*ch as u32 + (255 - a)).min(255) as u8;
                }
                q[3] = 255;
            }
            let img = Image { w: x.surface.w as u32, h: x.surface.h as u32, px };
            let _ = std::fs::write(path, output::encode_png(&img).unwrap_or_default());
        }
        // (how many pixels of the window are all but invisible, alpha 1 to 3, and how many are 0)
        let mut faint = 0usize;
        let mut none = 0usize;
        for q in x.surface.buf.chunks_exact(4) {
            match q[3] {
                0 => none += 1,
                1..=3 => faint += 1,
                _ => {}
            }
        }
        super::log(&format!("pin test: alpha 1-3 {faint} px, alpha 0 {none} px of {} x {}", x.surface.w, x.surface.h));
        Some((x.clear, x.x, x.y, x.img.w, x.img.h))
    })
}

/// For the tests: the last pinned picture copied (`true`) or saved, as its buttons do.
pub fn test_copy_save(copy: bool) {
    if let Some(id) = PINS.with(|p| p.borrow().last().map(|x| x.id)) {
        perform(id, if copy { Act::Copy } else { Act::Save });
    }
}

/// For the live tests (markup.rs): a click on the pen of the last picture pinned. False when
/// none is pinned.
pub fn test_mark_up() -> bool {
    let Some(id) = PINS.with(|p| p.borrow().last().map(|p| p.id)) else { return false };
    perform(id, Act::MarkUp);
    true
}

/// For the live tests: whether the last picture pinned is on the screen now.
pub fn test_shown() -> bool {
    PINS.with(|p| p.borrow().last().map(|p| unsafe { objc2::msg_send![&*p.surface.win, isVisible] }).unwrap_or(false))
}

/// For the live tests: every pinned picture closes.
pub fn close_all() {
    let ids: Vec<u32> = PINS.with(|p| p.borrow().iter().map(|p| p.id).collect());
    for id in ids {
        close(id);
    }
}
