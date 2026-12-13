//! Scrolling capture on a Mac: a picture of a whole page that does not fit on the screen.
//!
//! The chosen area is photographed, the window under it is scrolled down a little, and it is
//! photographed again. Each new picture is lined up with the one before by finding how far the
//! content moved, and only the new rows are added at the bottom. It ends when the page stops
//! moving, when Esc is pressed, or at a generous height limit. Scrolling another app's window
//! needs the Accessibility permission.

use super::capture::capture_points;
use super::ffi::*;
use crate::output::{self, Image};
use crate::ui::stitch::{clear_leaving_side, paint_sides, row_bands, settled, shift_bands, still_bottom, still_sides};
use objc2_foundation::NSPoint;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The tallest picture, in points (a Retina screen has two pixels to the point): about sixty
/// screens of page.
const MAX_HEIGHT: f64 = 60_000.0;
const MAX_STEPS: usize = 400;

static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Whether the last capture ended at the height limit instead of at the end of the page.
static CUT: AtomicBool = AtomicBool::new(false);
/// Whether the last capture stopped because two pictures in a row could not be lined up (the
/// page changed under it): only the part before that was saved.
static PART: AtomicBool = AtomicBool::new(false);
/// Whether the user stopped the last capture (Esc, a click, or the mouse moved).
static STOPPED: AtomicBool = AtomicBool::new(false);
/// The most picture the capture holds, whatever the height: as on Windows.
const MAX_BYTES: usize = 600_000_000;

pub fn active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

/// Starts a scrolling capture of the rectangle (points on the screen).
pub fn start(x: f64, y: f64, w: f64, h: f64, scale: f64) {
    if w < 60.0 || h < 120.0 {
        crate::notify("Skyshot", "Select a taller area of the page to scroll through.");
        return;
    }
    if !unsafe { AXIsProcessTrusted() } {
        // (macOS shows where to allow it)
        unsafe {
            let key = kAXTrustedCheckOptionPrompt as *const objc2::runtime::AnyObject;
            let yes: objc2::rc::Retained<objc2::runtime::AnyObject> = objc2::msg_send![objc2::class!(NSNumber), numberWithBool: true];
            let opts: objc2::rc::Retained<objc2::runtime::AnyObject> = objc2::msg_send![objc2::class!(NSDictionary), dictionaryWithObject: &*yes, forKey: key];
            AXIsProcessTrustedWithOptions(objc2::rc::Retained::as_ptr(&opts) as Ref);
        }
        // (macOS only puts its question once: after that the settings page is opened here)
        let _ = std::process::Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility").spawn();
        crate::notify("Skyshot needs permission", "Allow it under Accessibility to scroll pages");
        return;
    }
    if ACTIVE.swap(true, Ordering::SeqCst) {
        return;
    }
    CUT.store(false, Ordering::SeqCst);
    PART.store(false, Ordering::SeqCst);
    STOPPED.store(false, Ordering::SeqCst);
    output::PNG_SCALE.store((scale * 100.0).round() as u32, Ordering::Relaxed);
    crate::notify("Scrolling down the page", "Move the mouse, click or press Esc to stop here.");
    std::thread::spawn(move || {
        let t0 = std::time::Instant::now();
        let done = run(x, y, w, h).and_then(|img| {
            super::log(&format!("scroll: {} x {} px captured in {:.1} s", img.w, img.h, t0.elapsed().as_secs_f64()));
            let png = output::encode_png_at(&img, (scale * 100.0).round() as u32)?;
            // (the picture itself for the card in the corner, and for the clipboard history
            // when it can keep it)
            let history = png.len() <= crate::history::MAX_IMAGE_BYTES;
            Some(Done { png, page: img, history, scale })
        });
        super::log(&format!("scroll: done in {:.1} s", t0.elapsed().as_secs_f64()));
        let ptr = done.map(|d| Box::into_raw(Box::new(d)) as usize).unwrap_or(0);
        super::scroll_done(ptr);
    });
}

/// What the capture thread hands to the main thread: the page packed as a PNG, the page itself
/// (for the card), whether the clipboard history can keep it, and the screen's pixels to the
/// point.
struct Done {
    png: Vec<u8>,
    page: Image,
    history: bool,
    scale: f64,
}

/// The capture thread is done (`ptr` carries the picture, or 0): copy it, save it, say so.
/// The history and the other computers get the page only once it is really on the clipboard.
pub fn finished(ptr: usize) {
    ACTIVE.store(false, Ordering::SeqCst);
    if ptr == 0 {
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Skyshot", "The page could not be captured.");
        return;
    }
    // (packed as a PNG once, on the capture's own thread: the clipboard and the file share it)
    let Done { png, page, history, scale } = unsafe { *Box::from_raw(ptr as *mut Done) };
    let t0 = std::time::Instant::now();
    let copied = output::copy_png(&png);
    super::log(&format!("scroll: {} MB on the clipboard ({copied}) in {:.0} ms", png.len() / 1_000_000, t0.elapsed().as_secs_f64() * 1000.0));
    if copied {
        crate::config::count(crate::config::Counted::Page);
        crate::sound::play(crate::sound::Sound::Shutter);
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
    let Some(path) = output::target(false, "Screenshot", "png", 0) else {
        // (the save dialog was cancelled: the page is on the clipboard, if it got there)
        if copied {
            // (the card in the corner, as after any capture)
            super::thumb::show(page, scale, "Page copied");
        } else {
            crate::sound::play(crate::sound::Sound::Error);
            crate::notify("Skyshot", "The page could not be copied, and was not saved.");
        }
        return;
    };
    let written = crate::config::write_safely(&path, &png);
    super::log(&format!("scroll: file written {:.0} ms after the capture ended", t0.elapsed().as_secs_f64() * 1000.0));
    if written {
        if !copied { crate::sound::play(crate::sound::Sound::Shutter); }
        // (a page cut at the height limit, or stopped early, says so: else it looks like a
        // fault. Short, to fit the card's strip; the card's own button copies it again.)
        let part = PART.swap(false, Ordering::SeqCst);
        let cut = CUT.swap(false, Ordering::SeqCst);
        let stopped = STOPPED.swap(false, Ordering::SeqCst);
        let title = if cut || stopped || part { "Part saved" } else { "Page saved" };
        // (the card in the corner, as after any capture: the page, and what to do with it next)
        super::thumb::show(page, scale, title);
    } else if copied {
        crate::notify("Skyshot", "The page was copied, but could not be saved.");
    } else {
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Skyshot", "The page could not be copied or saved.");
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

/// Whether the user wants it to stop: Esc, a mouse button, or the pointer moved away from where
/// the capture put it (the middle of the area, in points) by more than `ui::stitch::STOP_MOVE`
/// points (a small twitch of the hand does not stop it).
fn user_stops(cx: f64, cy: f64) -> Option<&'static str> {
    if esc_down() {
        return Some("Esc");
    }
    // (the combined state of every source: what the user's own mouse does counts)
    if (0..3).any(|b| unsafe { CGEventSourceButtonState(0, b) }) {
        return Some("a click");
    }
    let (mx, my) = super::capture::mouse();
    let far = crate::ui::stitch::STOP_MOVE as f64;
    if (mx - cx).abs() > far || (my - cy).abs() > far {
        return Some("the mouse moved");
    }
    None
}

fn esc_down() -> bool {
    unsafe { CGEventSourceKeyState(0, 53) }
}

/// Scrolls the page down a little and returns its picture once it has come to rest.
fn step(x: f64, y: f64, w: f64, h: f64, by: i32) -> Option<Vec<u8>> {
    // The wheel goes to the window under the pointer, so the pointer is put back over the page
    // every time.
    park(x + w / 2.0, y + h / 2.0);
    wheel(x + w / 2.0, y + h / 2.0, by);
    // Smooth scrolling has settled when two pictures in a row are (all but) the same.
    // (at most three looks: a page with something that never stops moving, a spinner or a
    // film, must not hold every step up)
    std::thread::sleep(Duration::from_millis(120));
    let (pw, _, mut cur) = capture_points(x, y, w, h)?;
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(50));
        let again = capture_points(x, y, w, h)?.2;
        let done = settled(&again, &cur, pw as usize);
        cur = again;
        if done {
            break;
        }
    }
    Some(cur)
}

fn run(x: f64, y: f64, w: f64, h: f64) -> Option<Image> {
    // Let the overlay leave the screen, then park the pointer over the page: the wheel goes to
    // the window under it.
    std::thread::sleep(Duration::from_millis(300));
    park(x + w / 2.0, y + h / 2.0);
    std::thread::sleep(Duration::from_millis(120));

    let (pw, ph, mut prev) = capture_points(x, y, w, h)?;
    let (wu, hu) = (pw as usize, ph as usize);
    let row = wu * 4;
    let scale = pw as f64 / w;
    // (two thirds of the area at a time: few pictures, and two in a row still overlap enough
    // to be lined up)
    let by = ((h * 0.66) as i32).clamp(60, 800);
    // The bottom edge of the area (a window's rounded corners, a bar that stays at the bottom)
    // is kept back while the page moves and added once, at the very end. How high it is shows
    // in the first two pictures: the rows at the bottom that did not move.
    let mut bottom = ((24.0 * scale) as usize).min(hu / 4);
    let mut out: Vec<u8> = Vec::new();
    let mut prev_bands = row_bands(&prev, wu, hu);
    // (a scroll bar is at most this wide)
    let gap = (18.0 * scale) as usize;
    // How wide the still sides were in the last step, the width they had in most steps, the
    // last picture in which each stood still, and where the rows of the last step begin.
    let mut sides = (0usize, 0usize);
    let mut steady = (0usize, 0usize);
    let mut seen: (std::collections::HashMap<usize, u32>, std::collections::HashMap<usize, u32>) = Default::default();
    let mut still: (Option<Vec<u8>>, Option<Vec<u8>>) = (None, None);
    let mut last_at = 0usize;

    for i in 0..MAX_STEPS {
        // (the first look comes after the pointer was put in place)
        if let Some(why) = user_stops(x + w / 2.0, y + h / 2.0) {
            super::log(&format!("scroll: stopped by {why}"));
            STOPPED.store(true, Ordering::SeqCst);
            break;
        }
        if out.len() / row >= ((MAX_HEIGHT * scale) as usize).min(MAX_BYTES / row) {
            super::log("scroll: stopped at the height limit");
            CUT.store(true, Ordering::SeqCst);
            break;
        }
        let t_step = std::time::Instant::now();
        let mut cur = step(x, y, w, h, by)?;
        if cur.len() != prev.len() {
            break;
        }
        let t_shot = t_step.elapsed();
        if settled(&cur, &prev, wu) {
            // Nothing moved. Before calling it the end of the page, try once more: the pointer
            // may have been moved off the page in the meantime.
            cur = step(x, y, w, h, by)?;
            if cur.len() != prev.len() || settled(&cur, &prev, wu) {
                super::log("scroll: nothing moved twice: the end of the page");
                break;
            }
        }
        let cur_bands = row_bands(&cur, wu, hu);
        if i == 0 {
            bottom = bottom.max(still_bottom(&prev_bands, &cur_bands).min(hu / 3));
            out = prev[..(hu - bottom) * row].to_vec();
            last_at = out.len();
        }
        let moved = shift_bands(&prev_bands, &cur_bands, bottom, (by as f64 * scale).round() as usize);
        super::log(&format!("scroll: step by {by} pt, picture {wu}x{hu}, bottom {bottom} px, content moved {moved:?} px ({:.0} ms to scroll and settle, {:.0} ms in all)", t_shot.as_secs_f64() * 1000.0, t_step.elapsed().as_secs_f64() * 1000.0));
        // (in test mode only: the two pictures that would not line up, for looking into it; a
        // log of an ordinary run never holds a picture of the screen)
        if moved.is_none() && super::test_mode() {
            for (name, px) in [("scroll-a.png", &prev), ("scroll-b.png", &cur)] {
                let img = Image { w: pw as u32, h: ph as u32, px: px.clone() };
                let _ = std::fs::write(output::pictures_dir().join(name), output::encode_png(&img).unwrap_or_default());
            }
        }
        let Some(d) = moved else {
            super::log("scroll: the pictures did not line up: stopped, the part so far is kept");
            PART.store(true, Ordering::SeqCst);
            break;
        };
        // The last d rows of the new picture (above its bottom edge) are new. What stands
        // still at their sides was already shown at the top: there it is left plain.
        let content = hu - bottom;
        let at = out.len();
        out.extend_from_slice(&cur[(content - d) * row..content * row]);
        let (left, right) = still_sides(&prev, &cur, wu, content, gap);
        paint_sides(&cur, &mut out[at..], wu, content, left, right);
        // A sidebar that only comes to rest after the first steps (it scrolls with the page
        // until it sticks) was caught on its way by the step before, and would show a second
        // time there. Now that it stands still, it is left plain in those rows too.
        if left > sides.0 || right > sides.1 {
            paint_sides(&cur, &mut out[last_at..at], wu, content, left.max(sides.0), right.max(sides.1));
        }
        // And one that stood still and now leaves (pushed up at the end of the page) is not
        // shown again on its way out.
        match &still.0 {
            Some(pic) if left + 2 < steady.0 => clear_leaving_side(pic, &cur, &mut out[at..], wu, content, d, left, steady.0),
            _ => {}
        }
        match &still.1 {
            Some(pic) if right + 2 < steady.1 => clear_leaving_side(pic, &cur, &mut out[at..], wu, content, d, wu - steady.1, wu - right),
            _ => {}
        }
        super::log(&format!("scroll: still sides {left} and {right} px (settled at {} and {})", steady.0, steady.1));
        // (the width a side had in most steps: here and there a step finds a wider one by
        // chance, where the page beside it was blank)
        for (width, seen, usual) in [(left, &mut seen.0, &mut steady.0), (right, &mut seen.1, &mut steady.1)] {
            if width > 0 {
                *seen.entry(width / 4).or_insert(0u32) += 1;
                let most = seen.iter().max_by_key(|(k, n)| (**n, **k)).map(|(k, _)| *k).unwrap_or(0);
                if most == width / 4 {
                    *usual = width;
                }
            }
        }
        // (the last picture in which each side stood still at its usual width)
        if left > 0 && left + 2 >= steady.0 {
            still.0 = Some(cur.clone());
        }
        if right > 0 && right + 2 >= steady.1 {
            still.1 = Some(cur.clone());
        }
        sides = (left, right);
        last_at = at;
        prev = cur;
        prev_bands = cur_bands;
    }
    if out.is_empty() {
        out = prev[..(hu - bottom) * row].to_vec();
    }
    out.extend_from_slice(&prev[(hu - bottom) * row..]);
    let total_h = out.len() / row;
    Some(Image { w: pw as u32, h: total_h as u32, px: out })
}

/// For the tests: what `user_stops` says with the pointer where it is and the capture's middle
/// `d` points to the right of it (the mouse is never moved).
pub fn test_stops(d: f64) -> Option<&'static str> {
    let (mx, my) = super::capture::mouse();
    user_stops(mx + d, my)
}
