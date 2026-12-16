//! Screen capture on a Mac, into a plain BGRA buffer in sRGB.
//!
//! Places on screen are in points, counted from the top-left corner of the main screen (as
//! Core Graphics counts them). A Retina screen has two pixels to the point, so a picture of
//! it is twice as large as its rectangle.

use super::ffi::*;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize};
use std::ffi::c_void;
use std::sync::mpsc;
use std::time::Duration;

#[link(name = "ScreenCaptureKit", kind = "framework")]
extern "C" {}

/// One screen: where it is (points, from the top-left of the main screen) and how many
/// pixels it has to the point.
#[derive(Clone, Copy)]
pub struct Screen {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub scale: f64,
    /// The display's number, as Core Graphics knows it.
    pub id: u32,
    /// Its visible part (without the menu bar and the Dock), in the same coordinates.
    pub visible: (f64, f64, f64, f64),
}

/// Every screen, the main one first.
pub fn screens() -> Vec<Screen> {
    unsafe {
        let list: Retained<NSArray<AnyObject>> = msg_send![class!(NSScreen), screens];
        let mut main_h = 0.0;
        let mut out = Vec::new();
        for (i, s) in list.iter().enumerate() {
            let f: NSRect = msg_send![&*s, frame];
            let v: NSRect = msg_send![&*s, visibleFrame];
            let scale: f64 = msg_send![&*s, backingScaleFactor];
            if i == 0 {
                main_h = f.size.height;
            }
            let desc: Retained<AnyObject> = msg_send![&*s, deviceDescription];
            let num: Option<Retained<AnyObject>> = msg_send![&*desc, objectForKey: &*objc2_foundation::NSString::from_str("NSScreenNumber")];
            let id: u32 = num.map(|n| msg_send![&*n, unsignedIntValue]).unwrap_or(0);
            // (AppKit counts from the bottom-left corner of the main screen)
            let top = |r: NSRect| main_h - (r.origin.y + r.size.height);
            out.push(Screen { x: f.origin.x, y: top(f), w: f.size.width, h: f.size.height, scale, id, visible: (v.origin.x, top(v), v.size.width, v.size.height) });
        }
        out
    }
}

/// Where the mouse is, in points from the top-left of the main screen.
pub fn mouse() -> (f64, f64) {
    unsafe {
        let e = CGEventCreate(std::ptr::null());
        // (no event could be made: the middle of the main screen, rather than a crash)
        if e.is_null() {
            return screens().first().map(|s| (s.x + s.w / 2.0, s.y + s.h / 2.0)).unwrap_or((0.0, 0.0));
        }
        let p = CGEventGetLocation(e);
        CFRelease(e);
        (p.x, p.y)
    }
}

/// The screen a point is on (the main one when it is on none).
pub fn screen_at(x: f64, y: f64) -> Option<Screen> {
    let all = screens();
    all.iter().copied().find(|s| x >= s.x && x < s.x + s.w && y >= s.y && y < s.y + s.h).or(all.first().copied())
}

/// Whether macOS lets Skyshot see the screen (Screen Recording, in Privacy & Security).
pub fn allowed() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// Asks macOS for it: the first time this shows the system's own question.
pub fn ask() -> bool {
    unsafe { CGRequestScreenCaptureAccess() }
}

/// Skyshot's own windows that never show in a capture (the thumbnail, a note, the recording's
/// control): their numbers, as the window server knows them.
static KEPT_OUT: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

/// Leaves a window out of every capture from now on (`false`: lets it in again).
pub fn keep_out(window: u32, out: bool) {
    let mut l = KEPT_OUT.lock().unwrap_or_else(|e| e.into_inner());
    l.retain(|&n| n != window);
    if out {
        l.push(window);
    }
}

fn kept_out() -> Vec<u32> {
    KEPT_OUT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// What ScreenCaptureKit can capture now: the displays and the windows on screen.
fn shareable() -> Option<Retained<AnyObject>> {
    // (`SKYSHOT_NO_FILTER=1`, for the tests: as if ScreenCaptureKit could not say, so that the
    // way without a filter is taken)
    if super::test_env("SKYSHOT_NO_FILTER").is_some() {
        return None;
    }
    let (tx, rx) = mpsc::channel::<Option<SendObj>>();
    let done = RcBlock::new(move |content: *mut AnyObject, _err: *mut AnyObject| {
        let _ = tx.send(unsafe { Retained::retain(content) }.map(SendObj));
    });
    unsafe {
        let _: () = msg_send![class!(SCShareableContent), getShareableContentExcludingDesktopWindows: false, onScreenWindowsOnly: true, completionHandler: &*done];
    }
    Some(rx.recv_timeout(Duration::from_secs(3)).ok()??.0)
}

/// The windows of `content` whose numbers are in `ids`.
fn windows_of(content: &AnyObject, ids: &[u32]) -> Retained<NSArray<AnyObject>> {
    unsafe {
        let all: Retained<NSArray<AnyObject>> = msg_send![content, windows];
        let found: Vec<Retained<AnyObject>> = all
            .iter()
            .filter(|w| {
                let id: u32 = msg_send![&**w, windowID];
                ids.contains(&id)
            })
            .collect();
        NSArray::from_retained_slice(&found)
    }
}

/// Takes a picture through a filter and a configuration (waits up to three seconds).
fn shoot(filter: &AnyObject, cfg: &AnyObject) -> Option<(i32, i32, Vec<u8>)> {
    let t = std::time::Instant::now();
    let img = shoot_image(filter, cfg)?;
    let t_shot = t.elapsed();
    let got = to_bgra(img);
    bench(&format!("capture points: shot {:.1} ms, pixels {:.1} ms", t_shot.as_secs_f64() * 1000.0, (t.elapsed() - t_shot).as_secs_f64() * 1000.0));
    got
}

/// The same, as the system's image.
fn shoot_image(filter: &AnyObject, cfg: &AnyObject) -> Option<Owned> {
    let (tx, rx) = mpsc::channel::<Option<Owned>>();
    let done = RcBlock::new(move |image: *mut c_void, _err: *mut AnyObject| {
        let _ = tx.send(Owned::retain(image as Ref));
    });
    unsafe {
        let _: () = msg_send![&*cfg, setPixelFormat: u32::from_be_bytes(*b"BGRA")];
        let _: () = msg_send![&*cfg, setColorSpaceName: kCGColorSpaceSRGB as *const CFString];
        let _: () = msg_send![class!(SCScreenshotManager), captureImageWithFilter: filter, configuration: cfg, completionHandler: &*done];
    }
    rx.recv_timeout(Duration::from_secs(3)).ok()?
}

/// A rectangle of one screen (points) without the windows kept out of captures.
fn capture_points_without(x: f64, y: f64, w: f64, h: f64, out: &[u32]) -> Option<(i32, i32, Vec<u8>)> {
    let (filter, cfg, _) = filter_without(x, y, w, h, out, false)?;
    shoot(&filter, &cfg)
}

/// The filter and the settings that photograph a rectangle of one screen (points) without the
/// windows `out`, and whether every one of them could be named (one not on the screen yet
/// cannot be).
/// `deep`: settings for a picture in more than eight bits a colour, as the screen holds it
/// (see `Lens`); None where this macOS has none.
fn filter_without(x: f64, y: f64, w: f64, h: f64, out: &[u32], deep: bool) -> Option<(Retained<AnyObject>, Retained<AnyObject>, bool)> {
    let screen = screen_at(x + w / 2.0, y + h / 2.0)?;
    let content = content_for(out, Some(screen.id))?;
    unsafe {
        let displays: Retained<NSArray<AnyObject>> = msg_send![&*content, displays];
        let display = displays.iter().find(|d| {
            let id: u32 = msg_send![&**d, displayID];
            id == screen.id
        })?;
        let skip = windows_of(&content, out);
        let all = skip.count() >= out.len();
        let filter: objc2::rc::Allocated<AnyObject> = msg_send![class!(SCContentFilter), alloc];
        let filter: Retained<AnyObject> = msg_send![filter, initWithDisplay: &*display, excludingWindows: &*skip];
        let cfg: Retained<AnyObject> = if deep {
            // (SCStreamConfigurationPresetCaptureHDRScreenshotLocalDisplay, macOS 15)
            if !msg_send![class!(SCStreamConfiguration), respondsToSelector: objc2::sel!(streamConfigurationWithPreset:)] {
                return None;
            }
            msg_send![class!(SCStreamConfiguration), streamConfigurationWithPreset: 2isize]
        } else {
            let cfg: Retained<AnyObject> = msg_send![class!(SCStreamConfiguration), new];
            // (in sRGB, as the plain rectangle comes: without it the picture is in the
            // display's own colours, and comes out other than the same screen taken plainly)
            let _: () = msg_send![&*cfg, setPixelFormat: u32::from_be_bytes(*b"BGRA")];
            let _: () = msg_send![&*cfg, setColorSpaceName: kCGColorSpaceSRGB as *const CFString];
            cfg
        };
        let _: () = msg_send![&*cfg, setSourceRect: NSRect::new(NSPoint::new(x - screen.x, y - screen.y), NSSize::new(w, h))];
        let _: () = msg_send![&*cfg, setWidth: (w * screen.scale).round() as usize];
        let _: () = msg_send![&*cfg, setHeight: (h * screen.scale).round() as usize];
        let _: () = msg_send![&*cfg, setShowsCursor: false];
        Some((filter, cfg, all))
    }
}

/// One rectangle of the screen photographed again and again (a whole page, about thirty
/// times a second while it is scrolled by hand). Asking the system which windows there are
/// takes long, so the filter that leaves Skyshot's own windows out is made once and kept, and
/// made again only when those windows change, or for every picture while one of them could
/// not be named (not on the screen yet: it might be by the next picture). Like
/// `capture_points`, it never gives a picture with one of those windows in it: off the main
/// thread, where they cannot be hidden for a moment, no filter means no picture.
///
/// The pictures are joined where rows that moved are the very same bytes, so the same thing on
/// the screen must come out the same wherever it lies. A picture asked for in eight bits a
/// colour does not: macOS brings the screen down to eight bits with a pattern of steps 32
/// pixels square that stays where it is on the screen (seen in the pictures of a live trial:
/// most pixels of a grey page one step off, the same step at the same place of the screen
/// whatever was there), so rows that moved by anything but 32 pixels never match again. So
/// the lens asks for the picture as the screen holds it, in half floats (`Depth::Deep`), and
/// brings it to eight bits itself, every pixel by itself; where that cannot be had, or does
/// not look like the eight-bit picture, it takes the eight-bit one (`Depth::Plain`).
pub struct Lens {
    rect: (f64, f64, f64, f64),
    out: Vec<u32>,
    made: Option<(Retained<AnyObject>, Retained<AnyObject>)>,
    depth: Depth,
}

/// How a lens takes its pictures (see `Lens`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Depth {
    /// Not yet known: the first picture is taken both ways.
    Untried,
    /// As the screen holds it, brought to eight bits here.
    Deep,
    /// In eight bits, as macOS gives it.
    Plain,
}

impl Depth {
    /// In words, for the log.
    pub fn words(self) -> &'static str {
        match self {
            Depth::Untried => "not yet",
            Depth::Deep => "as the screen holds it, brought to eight bits here",
            Depth::Plain => "in eight bits as macOS gives it",
        }
    }
}

impl Lens {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Lens {
        Lens { rect: (x, y, w, h), out: Vec::new(), made: None, depth: Depth::Untried }
    }

    /// Whether pictures are taken through the filter kept (else, for now, as `capture_points`
    /// takes them).
    pub fn filtered(&self) -> bool {
        self.made.is_some()
    }

    /// How the pictures are taken.
    pub fn depth(&self) -> Depth {
        self.depth
    }

    /// A picture of the rectangle, as `capture_points` gives it.
    pub fn shoot(&mut self) -> Option<(i32, i32, Vec<u8>)> {
        let (x, y, w, h) = self.rect;
        let out = kept_out();
        if self.made.is_none() || out != self.out {
            self.out = out.clone();
            let deep = self.depth != Depth::Plain;
            match filter_without(x, y, w, h, &out, deep) {
                Some((filter, cfg, true)) => self.made = Some((filter, cfg)),
                // (not every window could be named: this one picture only)
                Some((filter, cfg, false)) => {
                    self.made = None;
                    return self.take(&filter, &cfg);
                }
                // (no deep settings on this macOS: eight bits from now on)
                None if deep => {
                    self.depth = Depth::Plain;
                    return self.shoot();
                }
                None => return capture_points(x, y, w, h),
            }
        }
        let (filter, cfg) = self.made.clone()?;
        self.take(&filter, &cfg)
    }

    /// One picture through `filter` and `cfg` (made for `self.depth`). The first deep one is
    /// held against an eight-bit one of the same moment: kept only when it looks the same
    /// but for those steps (the same colours, the same brightness), else eight bits from now
    /// on.
    fn take(&mut self, filter: &AnyObject, cfg: &AnyObject) -> Option<(i32, i32, Vec<u8>)> {
        match self.depth {
            Depth::Plain => shoot(filter, cfg),
            Depth::Deep => to_bgra_exact(shoot_as_set(filter, cfg)?),
            Depth::Untried => {
                let deep = shoot_as_set(filter, cfg).and_then(to_bgra_exact);
                let (x, y, w, h) = self.rect;
                self.depth = Depth::Plain;
                self.made = None;
                let (pw, ph, plain) = {
                    let (f, c, _) = filter_without(x, y, w, h, &self.out, false)?;
                    let got = shoot(&f, &c)?;
                    self.made = Some((f, c));
                    got
                };
                if let Some((dw, dh, px)) = deep {
                    if (dw, dh) == (pw, ph) && alike(&px, &plain) {
                        self.depth = Depth::Deep;
                        // (the deep settings again, kept)
                        self.made = None;
                        return Some((dw, dh, px));
                    }
                }
                Some((pw, ph, plain))
            }
        }
    }
}

/// Whether two pictures of the same moment are the same but for steps of eight-bit rounding:
/// the mean difference of a colour, every 7th pixel, at most 2 of 255.
fn alike(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let (mut sum, mut n) = (0u64, 0u64);
    for (p, q) in a.chunks_exact(4).zip(b.chunks_exact(4)).step_by(7) {
        sum += (0..3).map(|c| p[c].abs_diff(q[c]) as u64).sum::<u64>();
        n += 3;
    }
    sum <= 2 * n
}

/// Takes a picture through a filter and settings as they were made (the deep ones: no pixel
/// format or colours of its own are asked for).
fn shoot_as_set(filter: &AnyObject, cfg: &AnyObject) -> Option<Owned> {
    let (tx, rx) = mpsc::channel::<Option<Owned>>();
    let done = RcBlock::new(move |image: *mut c_void, _err: *mut AnyObject| {
        let _ = tx.send(Owned::retain(image as Ref));
    });
    unsafe {
        let _: () = msg_send![class!(SCScreenshotManager), captureImageWithFilter: filter, configuration: cfg, completionHandler: &*done];
    }
    rx.recv_timeout(Duration::from_secs(3)).ok()?
}

/// A picture of any depth to BGRA in sRGB, every pixel brought to eight bits by itself, the
/// same everywhere (rounded, never stepped by a pattern): it is drawn into floats in sRGB
/// first (as far beyond 0 to 1 as the screen goes), then each colour rounded.
fn to_bgra_exact(held: Owned) -> Option<(i32, i32, Vec<u8>)> {
    let image = held.0;
    unsafe {
        let (pw, ph) = (CGImageGetWidth(image), CGImageGetHeight(image));
        let mut f = vec![0f32; pw.checked_mul(ph)?.checked_mul(4)?];
        let space = CGColorSpaceCreateWithName(kCGColorSpaceExtendedSRGB);
        if space.is_null() {
            return None;
        }
        // (RGBA, 32-bit floats, premultiplied, in the machine's own order)
        let ctx = CGBitmapContextCreate(f.as_mut_ptr() as *mut c_void, pw, ph, 32, pw * 16, space, 1 | (1 << 8) | (2 << 12));
        CGColorSpaceRelease(space);
        if ctx.is_null() {
            return None;
        }
        CGContextSetBlendMode(ctx, 17 /* copy */);
        CGContextDrawImage(ctx, NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(pw as f64, ph as f64)), image);
        CGContextRelease(ctx);
        drop(held);
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let mut px = Vec::with_capacity(pw * ph * 4);
        for p in f.chunks_exact(4) {
            px.extend_from_slice(&[byte(p[2]), byte(p[1]), byte(p[0]), 255]);
        }
        Some((pw as i32, ph as i32, px))
    }
}

/// For the tests: whether the system lists a window among those it can capture now (None:
/// it could not say).
pub fn listed(window: u32) -> Option<bool> {
    let content = shareable()?;
    Some(windows_of(&content, &[window]).count() > 0)
}

/// Whether a window is left out of every capture (`keep_out`).
pub fn kept_out_of_captures(window: u32) -> bool {
    kept_out().contains(&window)
}

/// One window, whole, wherever it lies (across screens, or under others), at `scale` pixels
/// to the point, with the pointer in it when `cursor`. `window` is its number.
pub fn capture_window(window: u32, scale: f64, cursor: bool) -> Option<(i32, i32, Vec<u8>)> {
    super::signal::hush();
    to_bgra(window_image(window, scale, cursor)?)
}

/// How much of each pixel of one window is the window itself (its alpha, one byte to the
/// pixel, row by row from the top), alone and without its shadow, at `scale` pixels to the
/// point: where its corners are round they are see-through. `window` is its number.
pub fn window_alpha(window: u32, scale: f64) -> Option<(usize, usize, Vec<u8>)> {
    let held = window_image(window, scale, false)?;
    unsafe {
        let (pw, ph) = (CGImageGetWidth(held.0), CGImageGetHeight(held.0));
        let mut a = vec![0u8; pw * ph];
        let ctx = CGBitmapContextCreate(a.as_mut_ptr() as *mut c_void, pw, ph, 8, pw, std::ptr::null(), ALPHA_ONLY);
        if ctx.is_null() {
            return None;
        }
        CGContextSetBlendMode(ctx, 17 /* copy */);
        CGContextDrawImage(ctx, NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(pw as f64, ph as f64)), held.0);
        CGContextRelease(ctx);
        Some((pw, ph, a))
    }
}

/// One window, whole, as the system's image (see `capture_window`).
fn window_image(window: u32, scale: f64, cursor: bool) -> Option<Owned> {
    let content = shareable()?;
    let list = windows_of(&content, &[window]);
    let win = list.iter().next()?;
    unsafe {
        let frame: NSRect = msg_send![&*win, frame];
        let filter: objc2::rc::Allocated<AnyObject> = msg_send![class!(SCContentFilter), alloc];
        let filter: Retained<AnyObject> = msg_send![filter, initWithDesktopIndependentWindow: &*win];
        let cfg: Retained<AnyObject> = msg_send![class!(SCStreamConfiguration), new];
        let _: () = msg_send![&*cfg, setWidth: (frame.size.width * scale).round() as usize];
        let _: () = msg_send![&*cfg, setHeight: (frame.size.height * scale).round() as usize];
        let _: () = msg_send![&*cfg, setShowsCursor: cursor];
        let _: () = msg_send![&*cfg, setIgnoreShadowsSingleWindow: true];
        shoot_image(&filter, &cfg)
    }
}

/// The same as `capture_points`, with window `own` left out too: what is behind a window that
/// is on screen (for its glass, made again at another scale).
pub fn capture_points_behind(x: f64, y: f64, w: f64, h: f64, own: u32) -> Option<(i32, i32, Vec<u8>)> {
    // (a window on its way out is never in the glass made again either)
    if super::fade::end_all() {
        std::thread::sleep(std::time::Duration::from_millis(34));
    }
    let mut out = kept_out();
    out.push(own);
    capture_points_without(x, y, w, h, &out)
}

/// A picture of a rectangle of the screen (points), as (width, height, BGRA pixels). Windows
/// kept out of captures are not in it.
pub fn capture_points(x: f64, y: f64, w: f64, h: f64) -> Option<(i32, i32, Vec<u8>)> {
    // (a window on its way out is never in the glass of the one that opens next)
    if super::fade::end_all() {
        bench("capture points: waited 34 ms for a window fading out");
        std::thread::sleep(std::time::Duration::from_millis(34));
    }
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let out = kept_out();
    if !out.is_empty() {
        if let Some(got) = capture_points_without(x, y, w, h, &out) {
            return Some(got);
        }
        // (the filter could not be made: Skyshot's own windows are made invisible for the
        // moment of the capture instead, never taken into it)
        return hidden(&out, || capture_points_plain(x, y, w, h));
    }
    capture_points_plain(x, y, w, h)
}

/// A rectangle of the screen as it is, with whatever lies on it.
fn capture_points_plain(x: f64, y: f64, w: f64, h: f64) -> Option<(i32, i32, Vec<u8>)> {
    let t = std::time::Instant::now();
    let held = plain_image(x, y, w, h)?;
    let t_shot = t.elapsed();
    let got = to_bgra(held);
    bench(&format!("capture points plain: shot {:.1} ms, pixels {:.1} ms", t_shot.as_secs_f64() * 1000.0, (t.elapsed() - t_shot).as_secs_f64() * 1000.0));
    got
}

/// The same, as the system's image.
fn plain_image(x: f64, y: f64, w: f64, h: f64) -> Option<Owned> {
    let (tx, rx) = mpsc::channel::<Option<Owned>>();
    let done = RcBlock::new(move |image: *mut c_void, _err: *mut AnyObject| {
        // (the picture is only lent for the length of this call: keep it; when nobody waits
        // for it any more, the send fails and it is let go)
        let _ = tx.send(Owned::retain(image as Ref));
    });
    let rect = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
    unsafe {
        let _: () = msg_send![class!(SCScreenshotManager), captureImageInRect: rect, completionHandler: &*done];
    }
    rx.recv_timeout(Duration::from_secs(3)).ok()?
}

/// A whole screen for a screenshot, with the pointer in it when `cursor` (the "Capture the
/// cursor in screenshots" switch). Taken through a filter for that display, whose settings
/// say whether the pointer is drawn; None when that cannot be done.
pub fn capture_screen(screen: &Screen, cursor: bool) -> Option<(i32, i32, Vec<u8>)> {
    // (no sign that something was done is ever in a capture: signal.rs)
    super::signal::hush();
    let t0 = std::time::Instant::now();
    let out = kept_out();
    let got = if out.is_empty() {
        screen_through(screen, cursor, NSArray::new(), None)
    } else {
        match content_for(&out, Some(screen.id)) {
            Some(c) => screen_through(screen, cursor, windows_of(&c, &out), Some(&c)),
            // (Skyshot's own windows could not be named to the filter: made invisible instead)
            None => hidden(&out, || screen_through(screen, cursor, NSArray::new(), None)),
        }
    };
    bench(&format!("screen capture: {:.1} ms in all", t0.elapsed().as_secs_f64() * 1000.0));
    got
}

/// `SKYSHOT_BENCH=file`: a line of timings appended to it.
fn bench(line: &str) {
    if let Some(f) = std::env::var_os("SKYSHOT_BENCH") {
        use std::io::Write;
        if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = writeln!(out, "{line}");
        }
    }
}

/// What can be captured now (the displays and the windows on screen), asked once for a
/// capture (`ids` and `display` are what it is asked for, said only for the timings).
fn content_for(_ids: &[u32], _display: Option<u32>) -> Option<Retained<AnyObject>> {
    let t = std::time::Instant::now();
    let c = shareable()?;
    bench(&format!("screen capture: content asked, {:.1} ms", t.elapsed().as_secs_f64() * 1000.0));
    Some(c)
}



/// Skyshot's own windows that are never in a capture (`out`), made invisible for the length
/// of `f` and shown again after it. Only on the main thread, where windows can be touched:
/// elsewhere nothing is taken (None), rather than a picture with them in it.
fn hidden<T>(out: &[u32], f: impl FnOnce() -> Option<T>) -> Option<T> {
    objc2::MainThreadMarker::new()?;
    let mut was = Vec::new();
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        for &n in out {
            let w: Option<Retained<AnyObject>> = msg_send![&*app, windowWithWindowNumber: n as isize];
            if let Some(w) = w {
                let a: f64 = msg_send![&*w, alphaValue];
                let _: () = msg_send![&*w, setAlphaValue: 0.0f64];
                was.push((w, a));
            }
        }
        let _: () = msg_send![class!(CATransaction), flush];
    }
    // (a moment for the screen to be drawn without them)
    if !was.is_empty() {
        std::thread::sleep(Duration::from_millis(40));
    }
    let got = f();
    for (w, a) in was {
        unsafe {
            let _: () = msg_send![&*w, setAlphaValue: a];
        }
    }
    got
}

/// A whole screen through a filter for its display that leaves `skip` out.
fn screen_through(screen: &Screen, cursor: bool, skip: Retained<NSArray<AnyObject>>, content: Option<&AnyObject>) -> Option<(i32, i32, Vec<u8>)> {
    let t = std::time::Instant::now();
    let display = match content {
        Some(c) => display_in(c, screen),
        None => match content_for(&[], Some(screen.id)) {
            Some(c) => display_in(&c, screen),
            None => display_of(screen),
        },
    }?;
    let t_display = t.elapsed();
    let (pw, ph) = ((screen.w * screen.scale).round() as usize, (screen.h * screen.scale).round() as usize);
    let (tx, rx) = mpsc::channel::<Option<Owned>>();
    let done = RcBlock::new(move |image: *mut c_void, _err: *mut AnyObject| {
        let _ = tx.send(Owned::retain(image as Ref));
    });
    unsafe {
        let filter: objc2::rc::Allocated<AnyObject> = msg_send![class!(SCContentFilter), alloc];
        let filter: Retained<AnyObject> = msg_send![filter, initWithDisplay: &*display, excludingWindows: &*skip];
        let cfg: Retained<AnyObject> = msg_send![class!(SCStreamConfiguration), new];
        let _: () = msg_send![&*cfg, setWidth: pw];
        let _: () = msg_send![&*cfg, setHeight: ph];
        let _: () = msg_send![&*cfg, setShowsCursor: cursor];
        let _: () = msg_send![&*cfg, setPixelFormat: u32::from_be_bytes(*b"BGRA")];
        let _: () = msg_send![&*cfg, setColorSpaceName: kCGColorSpaceSRGB as *const CFString];
        let _: () = msg_send![class!(SCScreenshotManager), captureImageWithFilter: &*filter, configuration: &*cfg, completionHandler: &*done];
    }
    let held = rx.recv_timeout(Duration::from_secs(3)).ok()??;
    let t_shot = t.elapsed();
    let got = to_bgra(held);
    bench(&format!("screen capture: display {:.1}, shot {:.1}, pixels {:.1} ms (running)", t_display.as_secs_f64() * 1000.0, t_shot.as_secs_f64() * 1000.0, t.elapsed().as_secs_f64() * 1000.0));
    got
}

/// The display of a screen in what ScreenCaptureKit said can be captured.
fn display_in(content: &AnyObject, screen: &Screen) -> Option<Retained<AnyObject>> {
    unsafe {
        let displays: Retained<NSArray<AnyObject>> = msg_send![content, displays];
        displays.iter().find(|d| {
            let id: u32 = msg_send![&**d, displayID];
            id == screen.id
        })
    }
}

/// The display of a screen, as ScreenCaptureKit knows it.
fn display_of(screen: &Screen) -> Option<Retained<AnyObject>> {
    let (tx, rx) = mpsc::channel::<Option<SendObj>>();
    let done = RcBlock::new(move |content: *mut AnyObject, _err: *mut AnyObject| {
        let _ = tx.send(unsafe { Retained::retain(content) }.map(SendObj));
    });
    unsafe {
        let _: () = msg_send![class!(SCShareableContent), getShareableContentExcludingDesktopWindows: false, onScreenWindowsOnly: true, completionHandler: &*done];
    }
    let content = rx.recv_timeout(Duration::from_secs(3)).ok()??.0;
    unsafe {
        let displays: Retained<NSArray<AnyObject>> = msg_send![&*content, displays];
        displays.iter().find(|d| {
            let id: u32 = msg_send![&**d, displayID];
            id == screen.id
        })
    }
}

/// An Objective-C object handed from the framework's queue to the waiting thread.
struct SendObj(Retained<AnyObject>);
unsafe impl Send for SendObj {}

unsafe extern "C" {
    fn CGImageCreateWithImageInRect(i: Ref, r: NSRect) -> Ref;
}

/// `SKYSHOT_SC_COMPARE=rounds` (default 20), for the live tests: the screen under the pointer
/// captured as the overlay captures it, its colours turned on one core (as before) and in
/// bands, in turns. The log says the times (median, p90) and how many pixels differ between
/// the two, against two captures the same way (what changed on the screen meanwhile);
/// `SKYSHOT_SC_DUMP=folder` keeps the first two pictures there.
pub fn compare_test() {
    use std::time::Instant;
    let rounds: usize = super::test_env("SKYSHOT_SC_COMPARE").and_then(|v| v.parse().ok()).unwrap_or(20).max(2);
    let (mx, my) = mouse();
    let Some(screen) = screen_at(mx, my) else { return super::log("sc compare: no screen") };
    let serial = |on: bool| unsafe {
        if on {
            std::env::set_var("SKYSHOT_SC_SERIAL", "1");
        } else {
            std::env::remove_var("SKYSHOT_SC_SERIAL");
        }
    };
    let shoot = || capture_points(screen.x, screen.y, screen.w, screen.h);
    let differ = |x: &Option<(i32, i32, Vec<u8>)>, y: &Option<(i32, i32, Vec<u8>)>| -> Option<usize> {
        let (x, y) = (x.as_ref()?, y.as_ref()?);
        (x.0 == y.0 && x.1 == y.1).then(|| x.2.chunks_exact(4).zip(y.2.chunks_exact(4)).filter(|(p, q)| p != q).count())
    };
    let (mut one, mut bands) = (Vec::new(), Vec::new());
    let (mut prev_a, mut prev_b) = (None, None);
    let (mut between, mut same_one, mut same_bands) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..rounds {
        serial(true);
        let t = Instant::now();
        let a = shoot();
        one.push(t.elapsed().as_secs_f64() * 1000.0);
        serial(false);
        let t = Instant::now();
        let b = shoot();
        bands.push(t.elapsed().as_secs_f64() * 1000.0);
        between.extend(differ(&a, &b));
        if i > 0 {
            same_one.extend(differ(&prev_a, &a));
            same_bands.extend(differ(&prev_b, &b));
        }
        if i == 0 {
            if let Some(dir) = super::test_env("SKYSHOT_SC_DUMP") {
                for (name, got) in [("one", &a), ("bands", &b)] {
                    if let Some((w, h, px)) = got {
                        let img = crate::output::Image { w: *w as u32, h: *h as u32, px: px.clone() };
                        if let Some(png) = crate::output::encode_png(&img) {
                            let _ = std::fs::write(format!("{dir}/{name}.png"), png);
                        }
                    }
                }
            }
        }
        (prev_a, prev_b) = (a, b);
    }
    let stat = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        (v[v.len() / 2], v[(v.len() * 9) / 10])
    };
    let (om, op) = stat(&mut one);
    let (bm, bp) = stat(&mut bands);
    super::log(&format!("sc compare: {rounds} rounds of {}x{} pt; one core: median {om:.1} ms, p90 {op:.1}; in bands: median {bm:.1} ms, p90 {bp:.1}", screen.w, screen.h));
    super::log(&format!("sc compare: pixels differing, one core against bands: {between:?}; one against one: {same_one:?}; bands against bands: {same_bands:?}"));
    // (the same picture turned both ways: nothing may differ)
    let mut same = Vec::new();
    for _ in 0..5 {
        let Some(held) = plain_image(screen.x, screen.y, screen.w, screen.h) else { continue };
        let again = Owned::retain(held.0);
        serial(true);
        let a = to_bgra(held);
        serial(false);
        let b = again.and_then(to_bgra);
        same.extend(differ(&a, &b));
    }
    super::log(&format!("sc compare: the same picture, one core against bands: pixels differing {same:?}"));
    super::quit();
}

/// A captured picture as BGRA pixels in sRGB.
pub fn to_bgra(held: Owned) -> Option<(i32, i32, Vec<u8>)> {
    let image = held.0;
    let (pw, ph) = unsafe { (CGImageGetWidth(image), CGImageGetHeight(image)) };
    let mut px = vec![0u8; pw * ph * 4];
    // The colours are brought into sRGB in bands, side by side on the processor's cores: each
    // pixel is turned the same way as when the whole picture is drawn at once (the same
    // conversion, at the same size, pixel for pixel), in a fraction of the time (a whole
    // Retina screen took about 40 ms on one core). `SKYSHOT_SC_SERIAL=1`, for the tests: in one.
    let bands = if super::test_env("SKYSHOT_SC_SERIAL").is_some() || ph < 256 {
        1
    } else {
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8)
    };
    let rows = ph.div_ceil(bands);
    /// The picture, lent to the threads that draw its bands (Core Graphics' images do not
    /// change once made, and may be read from any thread).
    struct Lent(Ref);
    unsafe impl Send for Lent {}
    unsafe impl Sync for Lent {}
    impl Lent {
        fn get(&self) -> Ref {
            self.0
        }
    }
    let lent = Lent(image);
    let ok = std::sync::atomic::AtomicBool::new(true);
    let draw = |band: &mut [u8], y0: usize| unsafe {
        let h = band.len() / (pw * 4);
        let part = if bands == 1 { lent.get() } else { CGImageCreateWithImageInRect(lent.get(), NSRect::new(NSPoint::new(0.0, y0 as f64), NSSize::new(pw as f64, h as f64))) };
        if part.is_null() {
            ok.store(false, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        let ctx = CGBitmapContextCreate(band.as_mut_ptr() as *mut c_void, pw, h, 8, pw * 4, srgb(), BGRX);
        if ctx.is_null() {
            ok.store(false, std::sync::atomic::Ordering::Relaxed);
        } else {
            CGContextSetBlendMode(ctx, 17 /* copy */);
            CGContextDrawImage(ctx, NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(pw as f64, h as f64)), part);
            CGContextRelease(ctx);
        }
        if bands > 1 {
            CGImageRelease(part);
        }
        // (the spare byte is the alpha channel of the buffers this goes into)
        for p in band.chunks_exact_mut(4) {
            p[3] = 255;
        }
    };
    if bands == 1 {
        draw(&mut px, 0);
    } else {
        std::thread::scope(|sc| {
            for (i, band) in px.chunks_mut(rows * pw * 4).enumerate() {
                let draw = &draw;
                sc.spawn(move || draw(band, i * rows));
            }
        });
    }
    drop(held);
    ok.into_inner().then_some((pw as i32, ph as i32, px))
}
