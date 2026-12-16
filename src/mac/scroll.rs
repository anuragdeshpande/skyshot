//! Scrolling capture on a Mac: a picture of a whole page that does not fit on the screen.
//!
//! The chosen area is photographed, the window under it is scrolled down a little, and it is
//! photographed again. Each new picture is lined up with the one before by finding how far the
//! content moved, and only the new rows are added at the bottom. It ends when the page stops
//! moving, when Esc is pressed, or at a generous height limit. Scrolling another app's window
//! needs the Accessibility permission.
//!
//! The scrolling and the joining are the shared `ui::hand::auto` (the same as on Windows, with
//! its checks: a step that lines up at more than one distance goes back and tries a shorter
//! one, and a look at the screen that fails keeps what was joined); here is only what it asks
//! of the system (`Wheel`). "By hand", where the user scrolls, is in hand.rs; both end here,
//! in `finished`.

use super::capture::Lens;
use super::ffi::*;
use crate::output::{self, Image};
use crate::ui::hand;
use objc2_foundation::NSPoint;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The tallest picture, in points (a Retina screen has two pixels to the point): about sixty
/// screens of page.
pub(super) const MAX_HEIGHT: f64 = 60_000.0;
const MAX_STEPS: usize = 400;
/// How far one notch of the wheel moves the page, in points. A Mac's wheel is posted in
/// points, not in notches: this makes one. Small enough that a single notch, the first step,
/// still leaves the smallest area (120 points, less its bottom edge) more than half in common
/// with the picture before; the steps after it are measured and take as many as fit.
pub(super) const NOTCH_PT: i32 = 40;

pub(super) static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Whether the last capture ended at the height limit instead of at the end of the page.
pub(super) static CUT: AtomicBool = AtomicBool::new(false);
/// Whether the last capture ended before the end of the page: a step that could not be lined
/// up for sure, a look at the screen that gave no picture, or the most steps. Only the part
/// before that was saved.
pub(super) static PART: AtomicBool = AtomicBool::new(false);
/// Whether the user stopped the last capture (Esc, a click, or the mouse moved).
pub(super) static STOPPED: AtomicBool = AtomicBool::new(false);
/// Set by the temporary Carbon `Esc` hotkey while auto-scroll is active.
static USER_STOP_REQ: AtomicBool = AtomicBool::new(false);
/// The most picture the capture holds, whatever the height: as on Windows.
pub(super) const MAX_BYTES: usize = 600_000_000;

pub fn active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

/// Signals an active auto-scroll capture to stop cleanly (from permission-free Carbon `Esc`).
pub fn request_stop() {
    if active() {
        USER_STOP_REQ.store(true, Ordering::SeqCst);
    }
}

/// Whether Skyshot already holds permission to inject synthetic scroll wheel events for
/// automatic scrolling (no prompt triggered).
pub fn can_auto() -> bool {
    unsafe { CGPreflightPostEventAccess() || AXIsProcessTrusted() }
}

/// Checks whether Skyshot has the minimal Post Event permission needed to synthesize scroll
/// wheel events for automatic scrolling. Requests lazily on demand and recommends `By hand`
/// (which requires Screen Recording only) if declined.
pub(super) fn trusted_or_ask() -> bool {
    if can_auto() {
        return true;
    }
    let granted = unsafe { CGRequestPostEventAccess() };
    if granted {
        return true;
    }
    let _ = std::process::Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility").spawn();
    crate::notify(
        "Auto-scroll needs Post Event permission",
        "Allow Skyshot under System & App Protection Override / Accessibility, or use Whole page > By hand (no extra permission needed).",
    );
    false
}

/// Asks before triggering macOS's System & App Protection Override / Accessibility prompt for
/// explicit Auto-scroll, offering `By hand` as a zero-override default.
fn confirm_auto_permission() -> Option<bool> {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;

    if objc2_foundation::MainThreadMarker::new().is_none() {
        return None;
    }
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![&*app, activateIgnoringOtherApps: true];
        let alert: Retained<AnyObject> = msg_send![class!(NSAlert), new];
        let _: () = msg_send![&*alert, setMessageText: &*NSString::from_str("Auto-scroll requires macOS System & App Protection Override")];
        let _: () = msg_send![
            &*alert,
            setInformativeText: &*NSString::from_str(
                "To scroll another app automatically, macOS requires the broad \"System & App Protection Override\" permission (macOS displays a warning listing Messages, Mail, Photos, Safari, etc. for any app posting wheel events).\n\n\"By hand\" captures the same full page while you scroll manually using Screen Recording only."
            )
        ];
        let _: *mut AnyObject = msg_send![&*alert, addButtonWithTitle: &*NSString::from_str("Use By hand")];
        let _: *mut AnyObject = msg_send![&*alert, addButtonWithTitle: &*NSString::from_str("Request Auto-scroll Permission")];
        let _: *mut AnyObject = msg_send![&*alert, addButtonWithTitle: &*NSString::from_str("Cancel")];
        let windows: Retained<AnyObject> = msg_send![&*app, windows];
        let n: usize = msg_send![&*windows, count];
        let mut lowered = Vec::new();
        for k in 0..n {
            let w: *mut AnyObject = msg_send![&*windows, objectAtIndex: k];
            let level: isize = msg_send![w, level];
            if level >= super::surface::LEVEL_FLOAT {
                let _: () = msg_send![w, setLevel: 0isize];
                lowered.push((Retained::retain(w), level));
            }
        }
        let r: isize = msg_send![&*alert, runModal];
        for (w, level) in lowered.into_iter().filter_map(|(w, l)| w.map(|w| (w, l))) {
            let _: () = msg_send![&*w, setLevel: level];
        }
        match r {
            1000 => Some(false),
            1001 => Some(true),
            _ => None,
        }
    }
}

/// Starts default `Whole page` capture: uses Auto-scroll only when Post Event access is already
/// granted, otherwise routes cleanly to `By hand` with zero extra permission prompts.
pub fn start_default(x: f64, y: f64, w: f64, h: f64, scale: f64) {
    if can_auto() {
        start(x, y, w, h, scale);
    } else {
        super::byhand::start(x, y, w, h, scale);
    }
}

/// Starts explicit `Whole page > Auto` capture: runs immediately if already permitted, or warns
/// before invoking macOS's System & App Protection Override prompt.
pub fn start_explicit_auto(x: f64, y: f64, w: f64, h: f64, scale: f64) {
    if w < 60.0 || h < 120.0 {
        crate::notify("Skyshot", "Select a taller area of the page to scroll through.");
        return;
    }
    if can_auto() {
        start(x, y, w, h, scale);
        return;
    }
    match confirm_auto_permission() {
        Some(false) => super::byhand::start(x, y, w, h, scale),
        Some(true) => {
            if trusted_or_ask() {
                start(x, y, w, h, scale);
            }
        }
        None => {}
    }
}

/// Clears what the last capture left, before the next one begins.
pub(super) fn reset() {
    for flag in [&CUT, &PART, &STOPPED, &USER_STOP_REQ] {
        flag.store(false, Ordering::SeqCst);
    }
}

/// Starts a scrolling capture of the rectangle (points on the screen).
pub fn start(x: f64, y: f64, w: f64, h: f64, scale: f64) {
    if w < 60.0 || h < 120.0 {
        crate::notify("Skyshot", "Select a taller area of the page to scroll through.");
        return;
    }
    if !trusted_or_ask() {
        return;
    }
    if ACTIVE.swap(true, Ordering::SeqCst) {
        return;
    }
    reset();
    super::register_scroll_esc();
    output::PNG_SCALE.store((scale * 100.0).round() as u32, Ordering::Relaxed);
    crate::notify("Scrolling down the page", "Move the mouse or press Esc to stop here.");
    std::thread::spawn(move || {
        let t0 = std::time::Instant::now();
        let mut wheel = Wheel { middle: (x + w / 2.0, y + h / 2.0), lens: Lens::new(x, y, w, h), first: None, scale: 1.0 };
        let done = run(w, &mut wheel).and_then(|img| {
            super::log(&format!("scroll: {} x {} px captured in {:.1} s", img.w, img.h, t0.elapsed().as_secs_f64()));
            pack(img, scale)
        });
        super::log(&format!("scroll: done in {:.1} s", t0.elapsed().as_secs_f64()));
        super::scroll_done(done.map(|d| Box::into_raw(Box::new(d)) as usize).unwrap_or(0));
    });
}

/// What the capture thread hands to the main thread: the page packed as a PNG, the page itself
/// (for the card), whether the clipboard history can keep it, and the screen's pixels to the
/// point.
pub(super) struct Done {
    png: Vec<u8>,
    page: Image,
    history: bool,
    scale: f64,
}

/// The page, packed as a PNG once, on the capture's own thread: the clipboard and the file
/// share it.
pub(super) fn pack(img: Image, scale: f64) -> Option<Done> {
    let png = output::encode_png_at(&img, (scale * 100.0).round() as u32)?;
    // (the picture itself for the card in the corner, and for the clipboard history when it
    // can keep it)
    let history = png.len() <= crate::history::MAX_IMAGE_BYTES;
    Some(Done { png, page: img, history, scale })
}

/// The capture thread is done (`ptr` carries the picture, or 0): copy it, save it, say so.
/// The history and the other computers get the page only once it is really on the clipboard.
/// A page that went neither to the clipboard nor to a file is not let go: its card keeps it.
pub fn finished(ptr: usize) {
    if !ACTIVE.swap(false, Ordering::SeqCst) {
        // (not one of ours: a stray call)
        return;
    }
    super::unregister_scroll_esc();
    let done = (ptr != 0).then(|| unsafe { *Box::from_raw(ptr as *mut Done) });
    // (scrolled by hand: its control, capture frame, side preview, and hotkey go first)
    let (cancelled, preview_rect) = super::byhand::close();
    if cancelled {
        // (Esc: nothing is kept, and nothing is said)
        return;
    }
    let Some(Done { png, page, history, scale }) = done else {
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Skyshot", "The page could not be captured.");
        return;
    };
    let t0 = std::time::Instant::now();
    let copied = output::copy_png(&png);
    super::log(&format!("scroll: {} MB on the clipboard ({copied}) in {:.0} ms", png.len() / 1_000_000, t0.elapsed().as_secs_f64() * 1000.0));
    if copied {
        crate::config::count(crate::config::Counted::Page);
        // (the switch as it is now, not as it was when the capture began)
        let share = super::clip::sharing_pictures();
        if history {
            let img = page.clone();
            let png = png.clone();
            std::thread::spawn(move || {
                crate::history::add_image(&img, &png, None);
                // (send_picture keeps to its own limit)
                if share {
                    crate::sync::send_picture(png);
                }
            });
        }
    }
    let filed = match output::place(false, "Screenshot", "png", 0) {
        Ok(path) => {
            let written = crate::config::write_safely(&path, &png);
            super::log(&format!("scroll: file written ({written}) {:.0} ms after the capture ended", t0.elapsed().as_secs_f64() * 1000.0));
            if written {
                Filed::Written
            } else {
                // (the empty file that held the name)
                if std::fs::metadata(&path).map(|m| m.len() == 0).unwrap_or(false) {
                    let _ = std::fs::remove_file(&path);
                }
                Filed::Failed
            }
        }
        Err(output::Unplaced::Cancelled) => Filed::Cancelled,
        Err(output::Unplaced::NoDialog) => Filed::NoDialog,
        Err(output::Unplaced::Unavailable(dir)) => {
            output::unavailable(&dir);
            Filed::Unavailable
        }
    };
    // (a page cut at the height limit, or stopped early, says so: else it looks like a fault)
    let part = [&PART, &CUT, &STOPPED].map(|f| f.swap(false, Ordering::SeqCst)).contains(&true);
    crate::sound::play(if copied || matches!(filed, Filed::Written) { crate::sound::Sound::Shutter } else { crate::sound::Sound::Error });
    let (card, note) = told(copied, filed, part);
    super::log(&format!("scroll: copied {copied}, file {filed:?}, a part {part}: the card says {card:?}"));
    if let Some(note) = note {
        crate::notify("Skyshot", note);
    }
    // (the card in the corner, as after any capture: the page, and what to do with it next)
    if let Some(card) = card {
        if let Some(rect) = preview_rect {
            super::fly::fly_from_preview(rect);
        }
        super::thumb::show(page, scale, card);
    }
}

/// What became of the page's file.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Filed {
    Written,
    /// The save dialog was cancelled.
    Cancelled,
    /// The save dialog could not be shown: nothing was chosen.
    NoDialog,
    /// It could not be written.
    Failed,
    /// A portable copy's own folder cannot be made (that was said already).
    Unavailable,
}

/// What is shown once the page went out (`part`: it is not the whole page): the words of its
/// card (None: no card), and a note. The page is never let go before it is on the clipboard
/// or in a file: when neither took it, its card keeps it, with Copy and Save to try again,
/// and says what failed. (Short, to fit the card's strip.) The same as on Windows.
fn told(copied: bool, filed: Filed, part: bool) -> (Option<&'static str>, Option<&'static str>) {
    match (copied, filed) {
        (_, Filed::Written) => (Some(if part { "Part saved" } else { "Page saved" }), None),
        // (the page is on the clipboard, if not in a file)
        (true, Filed::Cancelled | Filed::NoDialog) => (Some(if part { "Part copied" } else { "Page copied" }), None),
        (true, Filed::Failed) => (None, Some("The page was copied, but could not be saved.")),
        (true, Filed::Unavailable) => (None, None),
        // (neither: the card keeps it)
        (false, Filed::Cancelled) => (Some("Could not copy"), None),
        (false, Filed::NoDialog | Filed::Failed) => (Some("Could not save"), Some("The page could not be copied or saved. It is still on its card: try Copy or Save again.")),
        (false, Filed::Unavailable) => (Some("Could not save"), None),
    }
}

/// For the test (`SKYSHOT_SCROLL_CARD_TEST`): a made-up tall page, as the capture thread would
/// hand it over, goes through the end of a scrolling capture (copied, saved, the card); then
/// what the card shows is logged.
pub fn test_finish() {
    let (w, h) = (1200u32, 6000u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        // (bands of colour down the page, so that its top and its height show on the card)
        let band = (y / 400) as u8;
        let (b, g, r) = (60 + band.wrapping_mul(37), 120u8.wrapping_add(band.wrapping_mul(23)), 200u8.wrapping_sub(band.wrapping_mul(11)));
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[b, g, r, 255]);
        }
    }
    let page = Image { w, h, px };
    let Some(png) = output::encode_png_at(&page, 200) else { return };
    let history = png.len() <= crate::history::MAX_IMAGE_BYTES;
    ACTIVE.store(true, Ordering::SeqCst);
    finished(Box::into_raw(Box::new(Done { png, page, history, scale: 2.0 })) as usize);
    super::later(1.0, || {
        let (shown, open, label) = super::thumb::test_state();
        let size = super::thumb::test_image().map(|i| (i.w, i.h));
        super::log(&format!("scroll card test: cards shown {shown}, open {open}, says {label:?}, its picture {size:?}"));
        // (the card never shows in a screenshot: it is drawn into a file beside the page)
        if let Some(dir) = crate::test_env("SKYSHOT_OUT_DIR") {
            super::thumb::test_save(&std::path::Path::new(&dir).join("card.png"));
        }
    });
}

/// For the test: scrolls the window at (x, y) back to its top.
pub fn test_to_top(x: f64, y: f64) {
    park(x, y);
    for _ in 0..60 {
        wheel(x, y, -4000);
        std::thread::sleep(Duration::from_millis(15));
    }
    std::thread::sleep(Duration::from_millis(800));
}

/// Scrolls the window at (x, y) down by `points`.
fn wheel(x: f64, y: f64, points: i32) {
    unsafe {
        // (in pixels, on one axis; down is negative)
        let e = CGEventCreateScrollWheelEvent(std::ptr::null(), 0, 1, -points);
        if !e.is_null() {
            // The event says where it happens: the system sends it to the window there.
            CGEventSetLocation(e, NSPoint::new(x, y));
            // (posted into the login session: from the hardware's end of the line, a scroll
            // made up by a program is not handed to the window)
            CGEventPost(1, e);
            CFRelease(e);
        }
    }
}

/// Puts the pointer over the page, and tells the system it moved there (a pointer that is
/// only put somewhere does not count as being over that window yet).
fn park(x: f64, y: f64) {
    unsafe {
        CGWarpMouseCursorPosition(NSPoint::new(x, y));
        let e = CGEventCreateMouseEvent(std::ptr::null(), 5 /* mouse moved */, NSPoint::new(x, y), 0);
        if !e.is_null() {
            CGEventPost(1, e);
            CFRelease(e);
        }
    }
}

/// Whether the user wants it to stop: Esc (via permission-free Carbon hotkey) or moving the
/// pointer away from `(cx, cy)` by more than `ui::stitch::STOP_MOVE` points.
/// Avoids `CGEventSourceKeyState` / `CGEventSourceButtonState` global input polling.
fn user_stops(cx: f64, cy: f64) -> Option<&'static str> {
    if USER_STOP_REQ.load(Ordering::SeqCst) {
        return Some("Esc");
    }
    let (mx, my) = super::capture::mouse();
    let far = crate::ui::stitch::STOP_MOVE as f64;
    if (mx - cx).abs() > far || (my - cy).abs() > far {
        return Some("the mouse moved");
    }
    None
}

/// How many points the wheel is turned for so many notches (down the page; up when negative).
fn points(notches: i32) -> i32 {
    notches.saturating_mul(NOTCH_PT)
}

/// The page under the area and the user, for `hand::auto`, on the capture's own thread.
struct Wheel {
    /// The middle of the area (points): where the pointer is kept, so that the wheel goes to
    /// the window there.
    middle: (f64, f64),
    lens: Lens,
    /// The first picture, taken to learn its size in pixels: it is the first one `auto` asks
    /// for.
    first: Option<Vec<u8>>,
    /// The area's pixels to the point, known with the first picture.
    scale: f64,
}

impl hand::Pager for Wheel {
    fn wheel(&mut self, notches: i32) {
        // The wheel goes to the window under the pointer, so the pointer is put back over the
        // page every time.
        let (x, y) = self.middle;
        park(x, y);
        wheel(x, y, points(notches));
    }

    fn wait(&mut self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    fn grab(&mut self) -> Option<Vec<u8>> {
        if let Some(first) = self.first.take() {
            return Some(first);
        }
        self.lens.shoot().map(|(_, _, px)| px)
    }

    fn stops(&mut self) -> Option<&'static str> {
        user_stops(self.middle.0, self.middle.1)
    }

    fn log(&mut self, line: &str) {
        super::log(line);
    }

    /// The wheel is posted in points, a notch being `NOTCH_PT` of them: a page that follows
    /// it to the point moves so many rows.
    fn px_per_notch(&self) -> Option<f64> {
        Some(points(1) as f64 * self.scale)
    }

    fn keeps_unjoined(&self) -> bool {
        unjoined_dir().is_some()
    }

    fn unjoined(&mut self, prev: &[u8], cur: &[u8], w: usize, h: usize) {
        keep_unjoined(prev, cur, w, h);
    }
}

/// Where the two pictures of a step that could not be joined are kept: in a test with
/// `SKYSHOT_OUT_DIR` only (an ordinary run never keeps a picture of the screen for this).
pub(super) fn unjoined_dir() -> Option<std::path::PathBuf> {
    super::test_env("SKYSHOT_OUT_DIR").map(std::path::PathBuf::from)
}

/// Keeps the picture joined last and the one that could not be joined to it, as PNGs to the
/// byte (`unjoined-N-prev.png`, `unjoined-N-cur.png`), for replaying the step without the
/// screen (ui/hand.rs `replay_an_unjoined_step`).
pub(super) fn keep_unjoined(prev: &[u8], cur: &[u8], w: usize, h: usize) {
    static KEPT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let Some(dir) = unjoined_dir() else { return };
    let n = KEPT.fetch_add(1, Ordering::SeqCst);
    for (name, px) in [("prev", prev), ("cur", cur)] {
        let path = dir.join(format!("unjoined-{n}-{name}.png"));
        let img = Image { w: w as u32, h: h as u32, px: px.to_vec() };
        let ok = output::encode_png_at(&img, 100).map(|d| std::fs::write(&path, d).is_ok()).unwrap_or(false);
        super::log(&format!("scroll: kept the step that could not be joined, its {name} picture: {} ({ok})", path.display()));
    }
}

/// The automatic capture of an area `w` points wide, through its page: the real one
/// (`Wheel`), or the test's own (wholetest.rs).
pub(super) fn run(w: f64, p: &mut (impl hand::Pager + Area)) -> Option<Image> {
    // Let the overlay leave the screen, then park the pointer over the page: the wheel goes to
    // the window under it.
    std::thread::sleep(Duration::from_millis(300));
    p.ready();
    std::thread::sleep(Duration::from_millis(120));
    // (the first picture says how many pixels the area has: it is the first one joined)
    let (pw, ph, first) = p.lens().shoot()?;
    super::log(&format!("scroll: the area is looked at {}", p.lens().depth().words()));
    let (wu, hu) = (pw as usize, ph as usize);
    let scale = pw as f64 / w;
    p.set_first(first, scale);
    let max_rows = ((MAX_HEIGHT * scale) as usize).min(MAX_BYTES / (wu * 4).max(1));
    // The pictures are joined by the code that joins them when the page is scrolled by hand
    // (ui/hand.rs `Joiner`): the bottom edge of the area (a window's rounded corners, a bar
    // that stays at the bottom) is kept back while the page moves and added once, at the very
    // end; what stands still at the sides shows once, at the top.
    let page = hand::auto(p, wu, hu, scale as f32, max_rows, MAX_STEPS)?;
    PART.store(page.part, Ordering::SeqCst);
    CUT.store(page.cut, Ordering::SeqCst);
    STOPPED.store(page.stopped, Ordering::SeqCst);
    Some(Image { w: pw as u32, h: page.rows as u32, px: page.px })
}

/// What `run` needs of a page besides `hand::Pager`: the lens on its area, a place for the
/// first picture, and a moment to get ready (the pointer put over the real page).
pub(super) trait Area {
    fn lens(&mut self) -> &mut Lens;
    /// The first picture, and the area's pixels to the point.
    fn set_first(&mut self, first: Vec<u8>, scale: f64);
    fn ready(&mut self) {}
}

impl Area for Wheel {
    fn lens(&mut self) -> &mut Lens {
        &mut self.lens
    }
    fn set_first(&mut self, first: Vec<u8>, scale: f64) {
        (self.first, self.scale) = (Some(first), scale);
    }
    fn ready(&mut self) {
        park(self.middle.0, self.middle.1);
    }
}

/// For the tests: what `user_stops` says with the pointer where it is and the capture's middle
/// `d` points to the right of it (the mouse is never moved).
pub fn test_stops(d: f64) -> Option<&'static str> {
    let (mx, my) = super::capture::mouse();
    user_stops(mx + d, my)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page made up for the automatic capture on a Mac: `w` px wide, its rows no two alike,
    /// under an area `h` px high, which the wheel moves as a Mac's does: by its points, at
    /// `k` pixels to the point (`points`). `fail`: from which look on the screen gives no
    /// picture.
    struct Made {
        w: usize,
        h: usize,
        rows: usize,
        k: f64,
        at: usize,
        looks: usize,
        fail: Option<usize>,
        /// What `auto` logged, and the steps it could not join (kept when `keep`).
        said: Vec<String>,
        keep: bool,
        unjoined: Vec<(Vec<u8>, Vec<u8>)>,
        /// From this look on the page shows something else altogether.
        other: Option<usize>,
    }

    fn made(w: usize, h: usize, rows: usize, k: f64) -> Made {
        Made { w, h, rows, k, at: 0, looks: 0, fail: None, said: vec![], keep: false, unjoined: vec![], other: None }
    }

    fn row_px(w: usize, y: usize) -> Vec<u8> {
        (0..w)
            .flat_map(|x| {
                let v = (y as u32).wrapping_mul(2_654_435_761).wrapping_add((x as u32 / 7).wrapping_mul(40_503)) >> 8;
                [v as u8, (v >> 8) as u8, (v >> 16) as u8, 255]
            })
            .collect()
    }

    impl hand::Pager for Made {
        fn wheel(&mut self, notches: i32) {
            let to = self.at as f64 + points(notches) as f64 * self.k;
            self.at = to.clamp(0.0, (self.rows - self.h) as f64) as usize;
        }
        fn wait(&mut self, _ms: u64) {}
        fn grab(&mut self) -> Option<Vec<u8>> {
            self.looks += 1;
            if self.fail.is_some_and(|f| self.looks > f) {
                return None;
            }
            let from = if self.other.is_some_and(|o| self.looks > o) { 100_000 } else { 0 };
            Some((from + self.at..from + self.at + self.h).flat_map(|y| row_px(self.w, y)).collect())
        }
        fn stops(&mut self) -> Option<&'static str> {
            None
        }
        fn log(&mut self, line: &str) {
            self.said.push(line.into());
        }
        fn px_per_notch(&self) -> Option<f64> {
            Some(points(1) as f64 * self.k)
        }
        fn keeps_unjoined(&self) -> bool {
            self.keep
        }
        fn unjoined(&mut self, prev: &[u8], cur: &[u8], _w: usize, _h: usize) {
            self.unjoined.push((prev.to_vec(), cur.to_vec()));
        }
    }

    #[test]
    fn the_first_step_expects_the_macs_own_notch_and_a_step_not_joined_is_kept() {
        let (w, h, k) = (200, 240, 2.0);
        let mut p = made(w, h, h * 4, k);
        hand::auto(&mut p, w, h, k as f32, 60_000, MAX_STEPS).expect("a page");
        let first = p.said.iter().find(|l| l.contains("expected")).expect("a step was logged");
        assert!(first.contains("1 notch(es)") && first.contains(&format!("expected {} px", NOTCH_PT * 2)), "{first}");
        assert!(p.unjoined.is_empty(), "nothing kept unless asked");
        // (the page turns into another after the first look: the step cannot be joined, and
        // its two pictures are handed over)
        let mut p = Made { keep: true, other: Some(1), ..made(w, h, h * 4, k) };
        let page = hand::auto(&mut p, w, h, k as f32, 60_000, MAX_STEPS).expect("the part so far");
        assert!(page.part && page.rows == h);
        assert_eq!(p.unjoined.len(), 1);
        let (prev, cur) = &p.unjoined[0];
        assert!(*prev == page.px && cur.len() == prev.len() && cur != prev, "the picture joined last, and the one that was not");
    }

    #[test]
    fn a_notch_of_the_macs_wheel_joins_the_smallest_area_whole() {
        // (the smallest area there may be, 60 by 120 points, and a larger one; at 100 % and on
        // a Retina screen)
        for (wp, hp) in [(60.0, 120.0), (400.0, 300.0)] {
            for k in [1.0, 2.0] {
                let (w, h) = ((wp * k) as usize, (hp * k) as usize);
                let rows = h * 5 + 37;
                let mut p = made(w, h, rows, k);
                let page = hand::auto(&mut p, w, h, k as f32, 60_000, MAX_STEPS).expect("a first picture");
                assert!(!page.part && !page.cut && !page.stopped, "{wp} x {hp} at {k}: to the end of the page");
                assert_eq!(page.rows, rows, "{wp} x {hp} at {k}: as tall as the page");
                let want: Vec<u8> = (0..rows).flat_map(|y| row_px(w, y)).collect();
                assert!(page.px == want, "{wp} x {hp} at {k}: the page itself, no row twice, none missing");
            }
        }
        assert_eq!(points(3), 3 * NOTCH_PT);
        assert_eq!(points(-2), -2 * NOTCH_PT, "back up the page");
    }

    #[test]
    fn a_look_that_fails_on_the_way_keeps_the_page_so_far() {
        let (w, h, k) = (200, 240, 2.0);
        let mut p = Made { fail: Some(9), ..made(w, h, h * 6, k) };
        let page = hand::auto(&mut p, w, h, k as f32, 60_000, MAX_STEPS).expect("the page so far");
        assert!(page.part && page.rows > h, "kept as a part: {} rows", page.rows);
        let want: Vec<u8> = (0..page.rows).flat_map(|y| row_px(w, y)).collect();
        assert!(page.px == want, "what was joined is the page's top");
        // (no first picture at all: nothing)
        let mut none = Made { fail: Some(0), ..made(w, h, h * 6, k) };
        assert!(hand::auto(&mut none, w, h, k as f32, 60_000, MAX_STEPS).is_none());
    }

    /// The page goes to the clipboard and to a file: every way each of them can come out. It
    /// is let go only once one of them took it; else its card keeps it, with Copy and Save,
    /// and says what failed (review 08, as on Windows).
    #[test]
    fn a_page_neither_copied_nor_saved_stays_on_its_card_on_a_mac() {
        use Filed::*;
        for part in [false, true] {
            for copied in [true, false] {
                for filed in [Written, Cancelled, NoDialog, Failed, Unavailable] {
                    let (card, note) = told(copied, filed, part);
                    if !(copied || filed == Written) {
                        let card = card.expect("the card keeps the page");
                        assert!(crate::ui::thumb::failed(card), "{filed:?}: {card} says it failed");
                        assert!(!card.contains("copied"));
                    }
                    if filed == Written {
                        assert_eq!(card, Some(if part { "Part saved" } else { "Page saved" }));
                    }
                    assert!(copied || filed == Written || card.is_some() || note.is_some());
                }
            }
            assert_eq!(told(true, Cancelled, part).0, Some(if part { "Part copied" } else { "Page copied" }));
            assert_eq!(told(false, Cancelled, part), (Some("Could not copy"), None));
            assert_eq!(told(false, Failed, part).0, Some("Could not save"));
        }
    }
}
