//! The two quick captures on a Mac, each on a shortcut and without the overlay: the area that
//! was captured last, and the window in front. The picture is copied as any copied screenshot
//! (into the clipboard history, and to the other computers when sharing is on), and its
//! thumbnail shows.

use super::capture;
use super::ffi::*;
use crate::{config, output};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSRect;

/// The last area chosen in the overlay, taken again on the screen the pointer is on.
pub fn repeat_area() {
    // (a cancelled capture still fading away goes first: it is not to be in the picture)
    super::overlay::end_leave();
    if !super::ensure_allowed() {
        return;
    }
    let cfg = config::get();
    let Some([l, t, r, b]) = cfg.last_shot else {
        super::log("quick: no area to repeat yet");
        crate::notify("No area to repeat yet", "Capture an area once. This shortcut then takes the same area again.");
        return;
    };
    // (on the screen it was taken on, wherever the pointer is now)
    let Some(screen) = capture::screens().into_iter().find(|s| Some(s.id) == cfg.last_shot_display) else {
        super::log("quick: the last area's screen is not there");
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("That area is not on a screen now", "Capture an area again.");
        return;
    };
    let cursor = cfg.capture_cursor;
    let Some((w, h, px)) = whole_screen(&screen, cursor) else {
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Skyshot", "The screen could not be captured.");
        return;
    };
    let shot = output::Shot { x: 0, y: 0, w, h, px };
    let screen = capture::Screen { scale: w as f64 / screen.w, ..screen };
    // (an area from a larger screen is cut to this one)
    let (l, t, r, b) = (l.clamp(0, shot.w), t.clamp(0, shot.h), r.clamp(0, shot.w), b.clamp(0, shot.h));
    if r - l < 2 || b - t < 2 {
        crate::notify("No area to repeat yet", "Capture an area once. This shortcut then takes the same area again.");
        return;
    }
    let Some(img) = output::crop(&shot, l, t, r, b, &[]) else { return };
    super::log(&format!("quick: the last area again, {} x {} px", img.w, img.h));
    let k = screen.scale;
    deliver(img, k, [screen.x + l as f64 / k, screen.y + t as f64 / k, (r - l) as f64 / k, (b - t) as f64 / k]);
}

/// The window in front (of the app in front, not Skyshot), as it is on the screen.
pub fn active_window() {
    // (a cancelled capture still fading away goes first: it is not to be in the picture)
    super::overlay::end_leave();
    if !super::ensure_allowed() {
        return;
    }
    let Some((rc, number)) = front_window() else {
        super::log("quick: no window of the app in front to capture");
        crate::notify("No window to capture", "Click the window you want, then press the shortcut again.");
        return;
    };
    // (the part of it on the screen that holds its middle)
    let Some(screen) = capture::screen_at(rc.origin.x + rc.size.width / 2.0, rc.origin.y + rc.size.height / 2.0) else {
        crate::notify("No window to capture", "Click the window you want, then press the shortcut again.");
        return;
    };
    // The whole window, through ScreenCaptureKit: also where it lies across two screens or
    // under another window. (Should that fail: the part of it on the screen of its middle.)
    let cursor = config::get().capture_cursor;
    if let Some((w, h, px)) = capture::capture_window(number, screen.scale, cursor) {
        let img = output::Image { w: w as u32, h: h as u32, px };
        let k = w as f64 / rc.size.width.max(1.0);
        super::log(&format!("quick: the window in front, whole, {} x {} px", img.w, img.h));
        deliver(img, k, [rc.origin.x, rc.origin.y, rc.size.width, rc.size.height]);
        return;
    }
    let x0 = rc.origin.x.max(screen.x);
    let y0 = rc.origin.y.max(screen.y);
    let x1 = (rc.origin.x + rc.size.width).min(screen.x + screen.w);
    let y1 = (rc.origin.y + rc.size.height).min(screen.y + screen.h);
    // (with the pointer, when it is asked for: the whole screen through its filter, then cut)
    let img = if cursor {
        whole_screen(&screen, true).and_then(|(w, h, px)| {
            let k = w as f64 / screen.w;
            let shot = output::Shot { x: 0, y: 0, w, h, px };
            let px = |v: f64| (v * k).round() as i32;
            output::crop(&shot, px(x0 - screen.x), px(y0 - screen.y), px(x1 - screen.x), px(y1 - screen.y), &[])
        })
    } else {
        capture::capture_points(x0, y0, x1 - x0, y1 - y0).map(|(w, h, px)| output::Image { w: w as u32, h: h as u32, px })
    };
    let Some(img) = img else {
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Skyshot", "The screen could not be captured.");
        return;
    };
    let k = img.w as f64 / (x1 - x0).max(1.0);
    super::log(&format!("quick: the window in front, {} x {} px", img.w, img.h));
    deliver(img, k, [x0, y0, x1 - x0, y1 - y0]);
}

/// A whole screen, with the pointer in it when `cursor` ("Capture the cursor in screenshots"):
/// then only through the filter that draws it, never a picture without it.
fn whole_screen(screen: &capture::Screen, cursor: bool) -> Option<(i32, i32, Vec<u8>)> {
    if cursor {
        capture::capture_screen(screen, true)
    } else {
        capture::capture_points(screen.x, screen.y, screen.w, screen.h)
    }
}

/// Copies the picture and shows its thumbnail (nothing else shows that it was taken), flying
/// in from `from`, where it lies on the screen (points).
fn deliver(img: output::Image, k: f64, from: [f64; 4]) {
    // (one picture, shared by the pasteboard's history and the card: not copied)
    let img = std::sync::Arc::new(img);
    let keep = img.clone();
    if !super::overlay::copy_out(img, k) {
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Skyshot", "The screenshot could not be copied. Try again.");
        return;
    }
    config::count(config::Counted::Shot);
    crate::sound::play(crate::sound::Sound::Shutter);
    // (as after any copy: with "Show a note after copying and saving" on)
    if config::get().toasts {
        super::fly::fly_from(from);
        super::thumb::show(keep, k, "Copied");
    }
}

/// The frontmost window of the app in front (points, from the top left of the main screen):
/// the first ordinary window of that app in the system's front-to-back list.
fn front_window() -> Option<(NSRect, u32)> {
    let pid: i32 = unsafe {
        let ws: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        let app: Option<Retained<AnyObject>> = msg_send![&*ws, frontmostApplication];
        msg_send![&*app?, processIdentifier]
    };
    if pid == std::process::id() as i32 {
        super::log("quick: Skyshot itself is in front");
        return None;
    }
    unsafe {
        // On screen only, without the desktop's own elements.
        let list = CGWindowListCopyWindowInfo(1 | 16, 0);
        if list.is_null() {
            return None;
        }
        let num = |d: Ref, key: Ref| -> Option<f64> {
            let n = CFDictionaryGetValue(d, key);
            let mut v = 0f64;
            (!n.is_null() && CFNumberGetValue(n, 13 /* double */, &mut v as *mut f64 as *mut _)).then_some(v)
        };
        let mut found = None;
        for i in 0..CFArrayGetCount(list) {
            let d = CFArrayGetValueAtIndex(list, i);
            if num(d, kCGWindowOwnerPID) != Some(pid as f64) || num(d, kCGWindowLayer) != Some(0.0) || num(d, kCGWindowAlpha).unwrap_or(1.0) < 0.05 {
                continue;
            }
            let mut rc = NSRect::ZERO;
            let b = CFDictionaryGetValue(d, kCGWindowBounds);
            if b.is_null() || !CGRectMakeWithDictionaryRepresentation(b, &mut rc) {
                continue;
            }
            if rc.size.width >= 40.0 && rc.size.height >= 40.0 {
                found = Some((rc, num(d, kCGWindowNumber).unwrap_or(0.0) as u32));
                break;
            }
        }
        CFRelease(list);
        found
    }
}
