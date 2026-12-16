//! A borderless window that shows a pixel buffer: what every Skyshot window on a Mac is. The
//! view passes the mouse and the keyboard on as plain events (in pixels of the buffer).

use super::ffi::*;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSEvent, NSPanel, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::cell::Cell;
use std::ffi::c_void;

/// Which part of Skyshot a window belongs to: its events go there (see `super::dispatch`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Overlay(usize),
    Panel,
    Note,
    Pill,
    Frame,
    Setup,
    Update,
    Devices,
    History,
    Settings,
    /// The live preview beside the Settings window (setside.rs): a child of it that never
    /// takes the keyboard.
    SettingsLive,
    Welcome,
    /// A pinned screenshot (its number: there can be several).
    Pinned(u32),
    /// The thumbnail of a capture, in a corner of the screen.
    Thumb,
    /// The capture's picture flying in to its thumbnail (thumb.rs `Fly`).
    Flight,
    /// The window that trims a recording.
    Trim,
    /// A short list to pick from (the computers to pin a picture on).
    Pick,
    /// Skyshot's print window.
    Print,
    /// The control of a whole page scrolled by hand.
    Hand,
    /// Persistent border highlighting the capture rectangle during manual scrolling.
    HandFrame,
    /// Live side stitched preview window shown during manual scrolling.
    HandPreview,
    /// The test's own page under Whole page (wholetest.rs).
    TestPage,
    /// A countdown's windows while the screen is live (count.rs): 0 its shape, 1 to 4 the thin
    /// ones along the area's edges.
    Count(u8),
}

/// What happened in a window. Positions are in pixels of its buffer, from the top-left.
pub enum Ev {
    Draw(NSRect),
    MouseDown(i32, i32),
    MouseMove(i32, i32),
    MouseUp(i32, i32),
    RightUp(i32, i32),
    /// The middle button went down (AppKit's button 2; a side button is not it).
    MiddleDown(i32, i32),
    /// The middle button was let go.
    MiddleUp(i32, i32),
    /// The wheel or two fingers: positive is up. `precise` is a trackpad's fine movement.
    Wheel(f64, bool),
    /// Two fingers pinched on a trackpad: how much larger (positive) or smaller, as a part.
    Magnify(f64),
    Key(KeyEv),
    /// The mouse left the window.
    Exited,
    /// The window is no longer the one that gets the keys.
    ResignKey,
    /// Shift (or another modifier) was pressed or let go; whether Shift is now held.
    Flags(bool),
    /// The window now has this many pixels to the point (another screen, or its scaling
    /// changed): `Surface::rescale` makes its buffer anew, and the owner draws it again.
    Rescale(f64),
}

/// Whether an "other" button's event is the middle button's (AppKit's button 2). The side
/// buttons (3 and on: back, forward) do nothing in Skyshot's windows.
fn middle(e: &NSEvent) -> bool {
    let n: isize = unsafe { msg_send![e, buttonNumber] };
    n == 2
}

pub struct KeyEv {
    /// The virtual key code.
    pub code: u16,
    /// What the key types, with the modifiers held.
    pub chars: String,
    /// The same without Cmd, Ctrl and Option.
    pub plain: String,
    pub cmd: bool,
    pub shift: bool,
    pub ctrl: bool,
    pub opt: bool,
}

pub struct ViewIvars {
    kind: Kind,
    scale: Cell<f64>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "SkyshotView"]
    #[ivars = ViewIvars]
    pub struct SkyView;

    impl SkyView {
        // (the buffer's first row is the top one)
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        // A click on a window that is not active counts as a click, not just as "come forward".
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }

        // (a drag that begins in a window, as of the corner card's picture: what it allows)
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn drag_mask(&self, _session: &AnyObject, _context: isize) -> usize {
            // NSDragOperationCopy
            1
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            self.send(Ev::Draw(dirty));
        }

        // The window went to a screen with another number of pixels to the point (or that
        // screen's scaling changed under it): its owner draws it anew at that scale.
        #[unsafe(method(viewDidChangeBackingProperties))]
        fn backing_changed(&self) {
            let k: f64 = unsafe {
                let win: Option<Retained<AnyObject>> = msg_send![self, window];
                match win {
                    Some(w) => msg_send![&*w, backingScaleFactor],
                    None => return,
                }
            };
            if k > 0.0 && (k - self.ivars().scale.get()).abs() > 0.01 {
                self.send(Ev::Rescale(k));
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            let (x, y) = self.at(e);
            self.send(Ev::MouseDown(x, y));
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            let (x, y) = self.at(e);
            self.send(Ev::MouseMove(x, y));
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, e: &NSEvent) {
            let (x, y) = self.at(e);
            self.send(Ev::MouseMove(x, y));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, e: &NSEvent) {
            let (x, y) = self.at(e);
            self.send(Ev::MouseUp(x, y));
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, e: &NSEvent) {
            let (x, y) = self.at(e);
            self.send(Ev::RightUp(x, y));
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, e: &NSEvent) {
            if !middle(e) {
                return;
            }
            let (x, y) = self.at(e);
            self.send(Ev::MiddleDown(x, y));
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, e: &NSEvent) {
            if !middle(e) {
                return;
            }
            let (x, y) = self.at(e);
            self.send(Ev::MouseMove(x, y));
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, e: &NSEvent) {
            if !middle(e) {
                return;
            }
            let (x, y) = self.at(e);
            self.send(Ev::MiddleUp(x, y));
        }

        // (taken here so the system does not show its own menu on a right click)
        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _e: &NSEvent) {}

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _e: &NSEvent) {
            self.send(Ev::Exited);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, e: &NSEvent) {
            let dy: f64 = unsafe { msg_send![e, scrollingDeltaY] };
            let precise: bool = unsafe { msg_send![e, hasPreciseScrollingDeltas] };
            if dy != 0.0 {
                self.send(Ev::Wheel(dy, precise));
            }
        }

        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, e: &NSEvent) {
            let m: f64 = unsafe { msg_send![e, magnification] };
            if m != 0.0 && m.is_finite() {
                self.send(Ev::Magnify(m));
            }
        }

        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, e: &NSEvent) {
            let flags: usize = unsafe { msg_send![e, modifierFlags] };
            self.send(Ev::Flags(flags & (1 << 17) != 0));
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            unsafe {
                let code: u16 = msg_send![e, keyCode];
                let flags: usize = msg_send![e, modifierFlags];
                let chars: Option<Retained<NSString>> = msg_send![e, characters];
                let plain: Option<Retained<NSString>> = msg_send![e, charactersIgnoringModifiers];
                self.send(Ev::Key(KeyEv {
                    code,
                    chars: chars.map(|s| s.to_string()).unwrap_or_default(),
                    plain: plain.map(|s| s.to_string()).unwrap_or_default(),
                    cmd: flags & (1 << 20) != 0,
                    shift: flags & (1 << 17) != 0,
                    ctrl: flags & (1 << 18) != 0,
                    opt: flags & (1 << 19) != 0,
                }));
            }
        }
    }
);

impl SkyView {
    fn new(mtm: MainThreadMarker, kind: Kind, frame: NSRect, scale: f64) -> Retained<SkyView> {
        let this = Self::alloc(mtm).set_ivars(ViewIvars { kind, scale: Cell::new(scale) });
        let view: Retained<SkyView> = unsafe { msg_send![super(this), initWithFrame: frame] };
        unsafe {
            // Mouse moves, in and out, whether or not the app is the active one.
            let opts: usize = 0x01 | 0x02 | 0x80 | 0x200;
            let area: Allocated<AnyObject> = msg_send![class!(NSTrackingArea), alloc];
            let area: Retained<AnyObject> = msg_send![area, initWithRect: frame, options: opts, owner: &*view, userInfo: std::ptr::null::<AnyObject>()];
            let _: () = msg_send![&*view, addTrackingArea: &*area];
        }
        view
    }

    /// Where an event happened, in pixels of the buffer.
    fn at(&self, e: &NSEvent) -> (i32, i32) {
        unsafe {
            let p: NSPoint = msg_send![e, locationInWindow];
            let p: NSPoint = msg_send![self, convertPoint: p, fromView: std::ptr::null::<AnyObject>()];
            let s = self.ivars().scale.get();
            ((p.x * s).floor() as i32, (p.y * s).floor() as i32)
        }
    }

    fn send(&self, ev: Ev) {
        super::dispatch(self.ivars().kind, ev);
    }
}

pub struct WindowIvars {
    kind: Kind,
    /// Whether the window takes the keyboard (it can change: see `Surface::set_kind`).
    key: std::cell::Cell<bool>,
}

// (a panel, so that a window can be one that a click does not bring Skyshot forward with:
// see `NONACTIVATING`; otherwise it behaves as a plain window)
define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "SkyshotWindow"]
    #[ivars = WindowIvars]
    pub struct SkyWindow;

    impl SkyWindow {
        // (a window without a title bar refuses the keyboard unless it says otherwise)
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            self.ivars().key.get()
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }

        #[unsafe(method(resignKeyWindow))]
        fn resign_key(&self) {
            let _: () = unsafe { msg_send![super(self), resignKeyWindow] };
            super::dispatch(self.ivars().kind, Ev::ResignKey);
        }
    }
);

/// A window and the buffer it shows: BGRA, premultiplied, `w` x `h` pixels.
pub struct Surface {
    pub win: Retained<SkyWindow>,
    pub view: Retained<SkyView>,
    pub buf: Vec<u8>,
    pub w: i32,
    pub h: i32,
    pub scale: f64,
    /// Whether the buffer has no see-through parts.
    opaque: bool,
    /// The buffer is shown stretched over the whole window (`stretch_to`), as it was drawn for
    /// another size: until the next `resize`.
    stretched: std::cell::Cell<bool>,
}

/// How high a window floats: over everything (the overlay), over ordinary windows and the
/// menu bar (panel, notes, the recording control).
pub const LEVEL_OVERLAY: isize = 1000;
pub const LEVEL_FLOAT: isize = 102;

/// A window style: clicks on the window leave the app that is in front, and its keyboard, as
/// they are (NSWindowStyleMaskNonactivatingPanel).
pub const NONACTIVATING: usize = 1 << 7;

impl Surface {
    /// A window at (x, y), `w` x `h` points, counted from the top-left of the main screen;
    /// its buffer has `scale` pixels to the point.
    pub fn new(kind: Kind, x: f64, y: f64, w: f64, h: f64, scale: f64, level: isize, key: bool, opaque: bool) -> Option<Surface> {
        Self::new_styled(kind, x, y, w, h, scale, level, key, opaque, 0)
    }

    /// As `new`, with a window style (`NONACTIVATING`: a click on it leaves the app in front
    /// where it is, with its keyboard).
    #[allow(clippy::too_many_arguments)]
    pub fn new_styled(kind: Kind, x: f64, y: f64, w: f64, h: f64, scale: f64, level: isize, key: bool, opaque: bool, style: usize) -> Option<Surface> {
        let mtm = MainThreadMarker::new()?;
        let main_h = super::capture::screens().first().map(|s| s.h).unwrap_or(0.0);
        // (AppKit counts from the bottom-left corner of the main screen)
        let frame = NSRect::new(NSPoint::new(x, main_h - (y + h)), NSSize::new(w, h));
        let (pw, ph) = ((w * scale).round() as i32, (h * scale).round() as i32);
        unsafe {
            let this = SkyWindow::alloc(mtm).set_ivars(WindowIvars { kind, key: std::cell::Cell::new(key) });
            let win: Retained<SkyWindow> = msg_send![super(this), initWithContentRect: frame, styleMask: style, backing: 2usize, defer: false];
            // (a panel would hide while Skyshot is not the active app: Skyshot's windows stay)
            let _: () = msg_send![&*win, setHidesOnDeactivate: false];
            let _: () = msg_send![&*win, setReleasedWhenClosed: false];
            let _: () = msg_send![&*win, setLevel: level];
            let _: () = msg_send![&*win, setHasShadow: false];
            let _: () = msg_send![&*win, setOpaque: opaque];
            if !opaque {
                let clear: Retained<AnyObject> = msg_send![class!(NSColor), clearColor];
                let _: () = msg_send![&*win, setBackgroundColor: &*clear];
            }
            // On every desktop, over full-screen apps, and left alone by Mission Control.
            let _: () = msg_send![&*win, setCollectionBehavior: (1usize << 0) | (1 << 4) | (1 << 6) | (1 << 8)];
            // (no slide or fade of the system's own when it shows and hides)
            let _: () = msg_send![&*win, setAnimationBehavior: 2isize];
            let view = SkyView::new(mtm, kind, NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h)), scale);
            let _: () = msg_send![&*win, setContentView: &*view];
            let _: () = msg_send![&*win, setFrame: frame, display: false];
            Some(Surface { win, view, buf: vec![0u8; (pw * ph * 4) as usize], w: pw, h: ph, scale, opaque, stretched: std::cell::Cell::new(false) })
        }
    }

    /// Turns the window, in place, into one that takes the keyboard (`key`) or one that never
    /// does and that a click does not bring Skyshot forward with (`NONACTIVATING`).
    /// False when this macOS cannot be told (the window is left as it is): the caller makes
    /// a new window of the other kind instead.
    pub fn set_kind(&self, key: bool) -> bool {
        if !unsafe { msg_send![&*self.win, respondsToSelector: objc2::sel!(_setPreventsActivation:)] } {
            return false;
        }
        self.win.ivars().key.set(key);
        unsafe {
            let _: () = msg_send![&*self.win, setStyleMask: if key { 0usize } else { NONACTIVATING }];
            // (AppKit reads the style only when the panel is made: the window server is told
            // the panel's new way too, where AppKit offers it)
            let _: () = msg_send![&*self.win, _setPreventsActivation: !key];
        }
        true
    }

    /// Lets a window that never takes the keyboard (a `NONACTIVATING` panel) take it now, or no
    /// longer (`on`): the pinned history's search field. A panel of that kind takes it without
    /// bringing Skyshot forward, so the app in front stays the one in front.
    pub fn take_keys(&self, on: bool) {
        self.win.ivars().key.set(on);
        if on {
            unsafe {
                let _: () = msg_send![&*self.win, makeKeyWindow];
                let _: bool = msg_send![&*self.win, makeFirstResponder: &*self.view];
            }
        }
    }

    /// The keyboard taken by `take_keys` goes back to the app in front: the window stops taking
    /// it, and is taken off the screen and put back at once, which is what makes macOS give the
    /// keys to the app's own window again (nothing is drawn in between).
    pub fn give_keys_back(&self) {
        self.win.ivars().key.set(false);
        unsafe {
            let key: bool = msg_send![&*self.win, isKeyWindow];
            if key {
                let _: () = msg_send![&*self.win, orderOut: std::ptr::null::<AnyObject>()];
                let _: () = msg_send![&*self.win, orderFrontRegardless];
            }
        }
    }

    /// Whether the window may take the keyboard from now on. It does not take it here, nor give
    /// it up: the overlay forbids it while the screen is live under a countdown or while it
    /// leaves, so that no click or `show` makes it key meanwhile.
    pub fn allow_keys(&self, on: bool) {
        self.win.ivars().key.set(on);
    }

    /// Puts the window on screen; with `key` it also takes the keyboard.
    pub fn show(&self, key: bool) {
        unsafe {
            if key {
                let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
                let _: () = msg_send![&*app, activateIgnoringOtherApps: true];
                let _: () = msg_send![&*self.win, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
                let _: bool = msg_send![&*self.win, makeFirstResponder: &*self.view];
            } else {
                let _: () = msg_send![&*self.win, orderFrontRegardless];
            }
        }
    }

    /// Puts the window on screen as `show` does, fading in over 160 ms while it rises 8 points
    /// into place (as on Windows). The system animates it (Core Animation): no timer here.
    /// With Reduce motion, it simply shows.
    pub fn appear(&self, key: bool) {
        if super::settings::reduce_motion() {
            self.show(key);
            return;
        }
        unsafe {
            let frame: NSRect = msg_send![&*self.win, frame];
            let mut low = frame;
            // (AppKit counts upwards: lower is less)
            low.origin.y -= 8.0;
            let _: () = msg_send![&*self.win, setAlphaValue: 0.0f64];
            let _: () = msg_send![&*self.win, setFrame: low, display: false];
            self.show(key);
            let _: () = msg_send![class!(NSAnimationContext), beginGrouping];
            let ctx: Retained<AnyObject> = msg_send![class!(NSAnimationContext), currentContext];
            let _: () = msg_send![&*ctx, setDuration: 0.16f64];
            let ease: Retained<AnyObject> = msg_send![class!(CAMediaTimingFunction), functionWithName: &*NSString::from_str("easeOut")];
            let _: () = msg_send![&*ctx, setTimingFunction: &*ease];
            let anim: Retained<AnyObject> = msg_send![&*self.win, animator];
            let _: () = msg_send![&*anim, setAlphaValue: 1.0f64];
            let _: () = msg_send![&*anim, setFrame: frame, display: true];
            let _: () = msg_send![class!(NSAnimationContext), endGrouping];
        }
    }

    /// A new number of pixels to the point (the window went to another screen).
    pub fn set_scale(&mut self, k: f64) {
        self.scale = k;
        self.view.ivars().scale.set(k);
    }

    /// The blurred screen behind this window's glass (its frame less a margin of `m` points
    /// all round, `w` x `h` points), at the window's scale; the window itself is left out.
    pub fn glass_behind(&self, m: f64, w: f64, h: f64) -> Option<tiny_skia::Pixmap> {
        if !super::capture::allowed() {
            return None;
        }
        let frame: NSRect = unsafe { msg_send![&*self.win, frame] };
        let main_h = super::capture::screens().first().map(|s| s.h).unwrap_or(0.0);
        let (x, y) = (frame.origin.x + m, main_h - (frame.origin.y + frame.size.height) + m);
        let (pw, ph) = ((w * self.scale) as i32, (h * self.scale) as i32);
        let (bw, bh, px) = super::capture::capture_points_behind(x, y, w, h, self.number() as u32)?;
        crate::glass::backdrop(&px, bw as usize, bh as usize, 0, 0, pw, ph)
    }

    /// A new number of pixels to the point, with a buffer of the window's size at it (what it
    /// shows is drawn again by the caller). True when the scale did change.
    pub fn rescale(&mut self, k: f64) -> bool {
        if (k - self.scale).abs() <= 0.01 {
            return false;
        }
        self.set_scale(k);
        let frame: NSRect = unsafe { msg_send![&*self.win, frame] };
        let (pw, ph) = ((frame.size.width * k).round() as i32, (frame.size.height * k).round() as i32);
        self.buf = vec![0u8; (pw.max(1) * ph.max(1) * 4) as usize];
        self.w = pw.max(1);
        self.h = ph.max(1);
        true
    }

    /// Moves the window by (dx, dy) points (dy down), wherever it is: a window that rises as it
    /// fades in, even one the user has dragged meanwhile.
    pub fn shift(&self, dx: f64, dy: f64) {
        unsafe {
            let f: NSRect = msg_send![&*self.win, frame];
            let _: () = msg_send![&*self.win, setFrameOrigin: NSPoint::new(f.origin.x + dx, f.origin.y - dy)];
        }
    }

    /// Puts the window at (x, y), `w` x `h` points (from the top-left of the main screen), with
    /// a buffer of that size; what it shows is drawn again by the caller.
    pub fn resize(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let main_h = super::capture::screens().first().map(|s| s.h).unwrap_or(0.0);
        let frame = NSRect::new(NSPoint::new(x, main_h - (y + h)), NSSize::new(w, h));
        self.stretched.set(false);
        let (pw, ph) = ((w * self.scale).round() as i32, (h * self.scale).round() as i32);
        if (pw, ph) != (self.w, self.h) {
            self.buf = vec![0u8; (pw * ph * 4) as usize];
            self.w = pw;
            self.h = ph;
        }
        unsafe {
            let _: () = msg_send![&*self.win, setFrame: frame, display: false];
            let _: () = msg_send![&*self.view, setFrameSize: NSSize::new(w, h)];
        }
    }

    /// Whether the buffer is shown stretched now (`stretch_to`, until the next `resize`).
    pub fn is_stretched(&self) -> bool {
        self.stretched.get()
    }

    /// Moves and sizes the window as `resize` does, but keeps the buffer as it is and shows it
    /// stretched over the window: quick enough to follow the fingers of a pinch, drawn again
    /// properly once the size stays.
    pub fn stretch_to(&self, x: f64, y: f64, w: f64, h: f64) {
        let main_h = super::capture::screens().first().map(|s| s.h).unwrap_or(0.0);
        let frame = NSRect::new(NSPoint::new(x, main_h - (y + h)), NSSize::new(w, h));
        self.stretched.set(true);
        unsafe {
            let _: () = msg_send![&*self.win, setFrame: frame, display: false];
            let _: () = msg_send![&*self.view, setFrameSize: NSSize::new(w, h)];
            let _: () = msg_send![&*self.view, setNeedsDisplay: true];
        }
    }

    pub fn close(&self) {
        super::capture::keep_out(self.number() as u32, false);
        unsafe {
            let _: () = msg_send![&*self.win, orderOut: std::ptr::null::<AnyObject>()];
            let _: () = msg_send![&*self.win, close];
        }
    }

    /// Marks a part of the buffer (pixels: left, top, right, bottom) as changed, or all of it.
    pub fn invalidate(&self, part: Option<(i32, i32, i32, i32)>) {
        unsafe {
            match part {
                Some((l, t, r, b)) => {
                    let s = self.scale;
                    let (x0, y0) = ((l as f64 / s).floor(), (t as f64 / s).floor());
                    let (x1, y1) = ((r as f64 / s).ceil(), (b as f64 / s).ceil());
                    let rect = NSRect::new(NSPoint::new(x0, y0), NSSize::new(x1 - x0, y1 - y0));
                    let _: () = msg_send![&*self.view, setNeedsDisplayInRect: rect];
                }
                None => {
                    let _: () = msg_send![&*self.view, setNeedsDisplay: true];
                }
            }
        }
    }

    /// Copies the part of the buffer under `dirty` (points) to the screen. For the view's
    /// draw event only.
    pub fn blit(&self, dirty: NSRect) {
        if self.stretched.get() {
            self.blit_stretched();
            return;
        }
        let s = self.scale;
        let l = ((dirty.origin.x * s).floor() as i32).clamp(0, self.w);
        let t = ((dirty.origin.y * s).floor() as i32).clamp(0, self.h);
        let r = (((dirty.origin.x + dirty.size.width) * s).ceil() as i32).clamp(0, self.w);
        let b = (((dirty.origin.y + dirty.size.height) * s).ceil() as i32).clamp(0, self.h);
        if r <= l || b <= t {
            return;
        }
        let (dw, dh) = ((r - l) as usize, (b - t) as usize);
        let row = self.w as usize * 4;
        unsafe {
            let gc: Option<Retained<AnyObject>> = msg_send![class!(NSGraphicsContext), currentContext];
            let Some(gc) = gc else { return };
            let ctx: *mut CGContext = msg_send![&*gc, CGContext];
            let ctx = ctx as Ref;
            // The picture is the buffer itself, from the first changed pixel on: nothing is copied.
            let start = self.buf.as_ptr().add(t as usize * row + l as usize * 4);
            let len = (dh - 1) * row + dw * 4;
            // (the provider lends the buffer without owning it: both it and the picture are
            // let go below, before this function returns and before the buffer can change)
            let provider = CGDataProviderCreateWithData(std::ptr::null_mut(), start as *const c_void, len, None);
            if provider.is_null() {
                return;
            }
            let info = if self.opaque { BGRX } else { BGRA_PREMUL };
            let image = CGImageCreate(dw, dh, 8, 32, row, srgb(), info, provider, std::ptr::null(), false, 0);
            if image.is_null() {
                CGDataProviderRelease(provider);
                return;
            }
            let (x, y, w, h) = (l as f64 / s, t as f64 / s, dw as f64 / s, dh as f64 / s);
            CGContextSaveGState(ctx);
            // (Core Graphics draws pictures bottom-up; the view counts from the top)
            CGContextTranslateCTM(ctx, 0.0, y + h);
            CGContextScaleCTM(ctx, 1.0, -1.0);
            CGContextSetInterpolationQuality(ctx, 1 /* none */);
            CGContextSetBlendMode(ctx, 17 /* copy: see-through pixels replace what was there */);
            CGContextDrawImage(ctx, NSRect::new(NSPoint::new(x, 0.0), NSSize::new(w, h)), image);
            CGContextRestoreGState(ctx);
            CGImageRelease(image);
            CGDataProviderRelease(provider);
        }
    }

    /// The whole buffer drawn over the whole view, smoothly scaled.
    fn blit_stretched(&self) {
        if self.w <= 0 || self.h <= 0 {
            return;
        }
        unsafe {
            let gc: Option<Retained<AnyObject>> = msg_send![class!(NSGraphicsContext), currentContext];
            let Some(gc) = gc else { return };
            let ctx: *mut CGContext = msg_send![&*gc, CGContext];
            let ctx = ctx as Ref;
            let bounds: NSRect = msg_send![&*self.view, bounds];
            let row = self.w as usize * 4;
            let provider = CGDataProviderCreateWithData(std::ptr::null_mut(), self.buf.as_ptr() as *const c_void, row * self.h as usize, None);
            if provider.is_null() {
                return;
            }
            let info = if self.opaque { BGRX } else { BGRA_PREMUL };
            let image = CGImageCreate(self.w as usize, self.h as usize, 8, 32, row, srgb(), info, provider, std::ptr::null(), false, 0);
            if image.is_null() {
                CGDataProviderRelease(provider);
                return;
            }
            CGContextSaveGState(ctx);
            CGContextTranslateCTM(ctx, 0.0, bounds.size.height);
            CGContextScaleCTM(ctx, 1.0, -1.0);
            CGContextSetInterpolationQuality(ctx, 2 /* low: quick, and smooth enough while it moves */);
            CGContextSetBlendMode(ctx, 17);
            CGContextDrawImage(ctx, NSRect::new(NSPoint::new(0.0, 0.0), bounds.size), image);
            CGContextRestoreGState(ctx);
            CGImageRelease(image);
            CGDataProviderRelease(provider);
        }
    }

    /// Fades the whole window (0 to 255).
    pub fn set_alpha(&self, a: u8) {
        unsafe {
            let _: () = msg_send![&*self.win, setAlphaValue: a as f64 / 255.0];
        }
    }

    /// Lets the mouse go through the window to what is under it.
    pub fn click_through(&self) {
        unsafe {
            let _: () = msg_send![&*self.win, setIgnoresMouseEvents: true];
        }
    }

    /// Keeps the window out of screenshots and recordings.
    pub fn hide_from_capture(&self) {
        // (the test switch lets a screen grab see them, to check their look)
        if super::test_env("SKYSHOT_SHOW_ALL").is_some() {
            return;
        }
        unsafe {
            let _: () = msg_send![&*self.win, setSharingType: 0usize];
        }
        // (the sharing type is an old way Apple says not to rely on: Skyshot's own captures
        // leave the window out by name too)
        super::capture::keep_out(self.number() as u32, true);
    }

    /// The window's number, as the window server knows it.
    pub fn number(&self) -> isize {
        unsafe { msg_send![&*self.win, windowNumber] }
    }
}

/// An NSImage of a premultiplied BGRA picture of w x h pixels, `scale` pixels to the point.
pub fn image(px: &[u8], w: usize, h: usize, scale: f64) -> Option<Retained<AnyObject>> {
    unsafe {
        let data: Retained<AnyObject> = msg_send![class!(NSData), dataWithBytes: px.as_ptr() as *const c_void, length: px.len()];
        let provider = CGDataProviderCreateWithCFData(Retained::as_ptr(&data) as Ref);
        if provider.is_null() {
            return None;
        }
        let cg = CGImageCreate(w, h, 8, 32, w * 4, srgb(), BGRA_PREMUL, provider, std::ptr::null(), true, 0);
        CGDataProviderRelease(provider);
        if cg.is_null() {
            return None;
        }
        let size = NSSize::new(w as f64 / scale, h as f64 / scale);
        let img: Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
        let img: Retained<AnyObject> = msg_send![img, initWithCGImage: cg as *const CGImage, size: size];
        CGImageRelease(cg);
        Some(img)
    }
}
