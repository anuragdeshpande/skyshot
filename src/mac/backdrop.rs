//! Backdrop and a window's shadow on a Mac: what the shared code (ui/backdrop.rs) asks of the
//! host besides the overlay's own paths. How round a window's corners are, asked of the
//! window itself; and the live test of what Copy gives (`SKYSHOT_BACKDROP_TEST`).

use super::capture;
use super::overlay;
use crate::ui::overlay::backdrop::{CLEAR, KINDS};

/// How round the corners of window `number` are, in pixels at `scale` pixels to the point.
/// Its corners differ from one kind of window to another (from macOS 26 on, a window with a
/// toolbar is rounder than one with a title alone), so the window is taken alone, without its
/// shadow, and its top-left corner is measured where it is see-through. Should that not work,
/// the usual corner of this system is taken.
pub fn window_round(number: u32, scale: f64) -> f32 {
    let measured = capture::window_alpha(number, scale).and_then(|(w, h, a)| corner_radius(&a, w, h)).filter(|r| *r <= 64.0 * scale as f32);
    super::log(&format!("backdrop: window {number}: corners measured {measured:?} px at scale {scale}"));
    measured.unwrap_or_else(|| usual_round() * scale as f32)
}

/// The corner a window usually has on this system, in points: 16 from macOS 26 on (a window
/// with a title alone, the least of its corners: a rounder one loses a sliver of its corner,
/// which shows less than a sliver of what was behind it), 10 before.
fn usual_round() -> f32 {
    let v = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
    if v.majorVersion >= 26 { 16.0 } else { 10.0 }
}

/// How round the top-left corner of a picture of a window is, in pixels, from its alpha (one
/// byte to the pixel, row by row from the top): 0 where the corner is solid. None where it
/// cannot be told: nothing solid near the corner, as in a window that is see-through there.
///
/// Each row of the corner is see-through as far as its arc (the parts of pixels counted as
/// parts); each such point on the arc tells the radius of a circle round a centre (r, r):
/// (r - a)^2 + (r - b)^2 = r^2, so r = a + b + sqrt(2ab). The points near the diagonal tell
/// it best and count most.
pub fn corner_radius(a: &[u8], w: usize, h: usize) -> Option<f32> {
    if w < 8 || h < 8 || a.len() < w * h {
        return None;
    }
    if a[0] >= 250 {
        return Some(0.0);
    }
    let lim = (w.min(h) / 2).min(256);
    let (mut sum, mut weight, mut most) = (0f32, 0f32, 0f32);
    for y in 0..lim {
        let row = &a[y * w..y * w + lim];
        let n = row.iter().position(|&v| v >= 250)?;
        let gap: f32 = row[..n].iter().map(|&v| 1.0 - v as f32 / 255.0).sum();
        if gap < 0.02 {
            break;
        }
        let b = y as f32 + 0.5;
        let r = gap + b + (2.0 * gap * b).sqrt();
        let k = gap.min(b);
        (sum, weight, most) = (sum + r * k, weight + k, most.max(r));
    }
    Some(if weight >= 0.5 { sum / weight } else { most })
}

/// `SKYSHOT_BACKDROP_TEST=area|window` (with `SKYSHOT_PASTEBOARD`): the overlay opens on the
/// middle of the screen (`area`) or on the first window lit up, picked by a click (`window`);
/// a gradient backdrop is chosen and the picture copied; the overlay opens again on the same
/// place, Transparent is chosen and it is copied again; with `window`, it opens a third time
/// with no backdrop and "Window captures with shadow" on. After each copy the PNG on the test
/// pasteboard is looked at: larger than the area by the margin on every side, its corners
/// solid on a gradient and see-through otherwise. The log says each check
/// ("backdrop test: ... ok" or "... FAILED"), then "backdrop test: done, all ok" and Skyshot
/// quits.
pub fn live_test(how: &str) {
    let window = how == "window";
    let steps: Vec<Option<u8>> = if window { vec![Some(0), Some(CLEAR), None] } else { vec![Some(0), Some(CLEAR)] };
    if window {
        crate::config::update(|c| c.window_shadow = true);
    }
    let all = std::rc::Rc::new(std::cell::Cell::new(true));
    for (i, kind) in steps.iter().copied().enumerate() {
        let at = 1.0 + i as f64 * 2.0;
        super::later(at, || overlay::open(false));
        let all = all.clone();
        super::later(at + 0.8, move || {
            if !step(window, kind) {
                all.set(false);
            }
        });
    }
    let end = 1.0 + steps.len() as f64 * 2.0;
    super::later(end, move || {
        super::log(&format!("backdrop test: done, {}", if all.get() { "all ok" } else { "something FAILED" }));
        super::quit();
    });
}

/// One step of the live test: `kind` chosen (None: no backdrop, a window's shadow), copied,
/// and what is on the test pasteboard checked. True when every check held.
fn step(window: bool, kind: Option<u8>) -> bool {
    let name = kind.map(|k| crate::ui::overlay::backdrop::NAMES[k.min(KINDS - 1) as usize]).unwrap_or("window shadow");
    let say = |what: &str, ok: bool| {
        super::log(&format!("backdrop test: {name}: {what} {}", if ok { "ok" } else { "FAILED" }));
        ok
    };
    let Some(t) = overlay::test_backdrop_copy(window, kind) else {
        return say("an area chosen and copied", false);
    };
    super::log(&format!("backdrop test: {name}: area {} x {} px, margin {} px; overlay closed by the copy {}", t.w, t.h, t.pad, !overlay::is_open()));
    let png = super::clip::test_png();
    let Some((img, clear)) = png.as_deref().and_then(crate::output::decode_png_clear) else {
        return say("a PNG on the test pasteboard", false);
    };
    let size = say(&format!("on the pasteboard {} x {}, expected {} x {}", img.w, img.h, t.w + 2 * t.pad, t.h + 2 * t.pad), t.pad > 0 && img.w as i32 == t.w + 2 * t.pad && img.h as i32 == t.h + 2 * t.pad);
    // (the four corners of the picture: on a gradient solid, on nothing see-through, but for
    // the last trace of a soft shadow)
    let a = |x: u32, y: u32| img.px[((y * img.w + x) * 4 + 3) as usize];
    let corners = [a(0, 0), a(img.w - 1, 0), a(0, img.h - 1), a(img.w - 1, img.h - 1)];
    let see_through = kind != Some(0);
    let edge = say(&format!("corners' alpha {corners:?}, alpha kept {clear}"), if see_through { clear && corners.iter().all(|&c| c <= 3) } else { corners.iter().all(|&c| c == 255) });
    // (and the picture itself, in the middle, solid)
    let mid = say("the middle solid", a(img.w / 2, img.h / 2) == 255);
    size && edge && mid
}

#[cfg(test)]
mod tests {
    use super::corner_radius;
    use crate::ui::overlay::backdrop::cover;

    /// A window's alpha with corners of radius r (as the shared code rounds them).
    fn alpha(w: u32, h: u32, r: f32) -> Vec<u8> {
        (0..h).flat_map(|y| (0..w).map(move |x| (cover(x, y, w, h, r) * 255.0).round() as u8)).collect()
    }

    #[test]
    fn a_windows_corner_is_measured_from_its_alpha() {
        for r in [3.0f32, 10.0, 16.0, 20.0, 26.0, 32.0, 52.0] {
            let got = corner_radius(&alpha(400, 300, r), 400, 300).unwrap();
            assert!((got - r).abs() <= 0.06 * r + 0.5, "radius {r}: measured {got}");
        }
        // (a square corner is none; a corner that is see-through all the way is not a corner)
        assert_eq!(corner_radius(&alpha(400, 300, 0.0), 400, 300), Some(0.0));
        assert_eq!(corner_radius(&vec![0u8; 400 * 300], 400, 300), None);
        assert_eq!(corner_radius(&[0u8; 16], 4, 4), None);
    }
}
