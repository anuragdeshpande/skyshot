//! The capture card's way in on a Mac (as on Windows: ui/thumb.rs, "The way in"). When the
//! place a picture was taken from is known (`fly_from`), its card does not just fade in: the
//! picture starts there, at the size it was seen, glides and shrinks into its place on the
//! card, and the card grows in around it. The flying picture is a window of its own (`Fly`),
//! only ever as large as the picture is at that moment: the mouse goes through it, it never
//! takes the keyboard nor brings Skyshot forward, and it is in no capture. Its frames are the
//! card's (thumb.rs `tick`, a display link). With Reduce motion, an unknown place, or a window
//! that could show in a capture, the card fades in as it always did.

use super::capture;
use super::surface::{Kind, Surface, LEVEL_OVERLAY, NONACTIVATING};
use crate::ui::thumb::{self, Flight, Sprite};
use std::cell::{Cell, RefCell};
use std::time::Instant;
use tiny_skia::Pixmap;

thread_local! {
    /// Where on the screen (points) the picture of the next card was taken, and when that was
    /// said.
    static FROM: Cell<Option<(Instant, [f64; 4])>> = const { Cell::new(None) };
    /// Where the live stitched side preview showed (points) just before clicking Done.
    static PREVIEW_FROM: Cell<Option<(Instant, [f64; 4])>> = const { Cell::new(None) };
    /// For the live test: each frame of the last flight (ms into it, the window's frame and the
    /// picture in it, in points from the top left of the main screen, and how much shows).
    static FLOWN: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

/// A frame of a flight, as the live test logs it.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub ms: f32,
    pub window: [f64; 4],
    pub picture: [f64; 4],
    pub alpha: u8,
}

/// Says where on the screen (x, y, w, h in points) the picture of the card shown next was
/// taken, as it was seen there: it flies in from there. Said just before the card is shown; a
/// card shown without it, or more than a moment later, fades in where it stands.
pub fn fly_from(area: [f64; 4]) {
    FROM.with(|f| f.set(Some((Instant::now(), area))));
}

/// What `fly_from` said for this card, taken (it is for one card only).
pub fn take_from() -> Option<[f64; 4]> {
    FROM.with(|f| f.take()).filter(|(said, _)| said.elapsed().as_secs() < 3).map(|(_, r)| r)
}

/// Sets the screen origin `[x, y, w, h]` (points) of the live stitched preview card so the
/// final preview card glides smoothly from it into its corner resting spot.
pub fn fly_from_preview(area: [f64; 4]) {
    PREVIEW_FROM.with(|f| f.set(Some((Instant::now(), area))));
}

/// Takes and clears any pending stitched-preview flight origin.
pub fn take_preview_from() -> Option<[f64; 4]> {
    PREVIEW_FROM.with(|f| f.take()).filter(|(said, _)| said.elapsed().as_secs() < 3).map(|(_, r)| r)
}

/// Direct flight between an on-screen preview box `area` (points) and the corner card's
/// image slot (`win` points + `small` pixels), without aspect-ratio rejection for tall pages.
pub fn flight_direct(area: [f64; 4], win: (f64, f64), small: (u32, u32), k: f64, reduced: bool) -> Option<Flight> {
    if reduced || area[2] < 4.0 || area[3] < 4.0 || small.0 < 4 || small.1 < 4 {
        return None;
    }
    let (sx, sy) = thumb::slot(small.0, small.1, k as f32);
    let to = [(win.0 * k).round() as f32 + sx as f32, (win.1 * k).round() as f32 + sy as f32, small.0 as f32, small.1 as f32];
    let from = [(area[0] * k) as f32, (area[1] * k) as f32, (area[2] * k) as f32, (area[3] * k) as f32];
    Some(Flight { from, to })
}

/// Whether the picture flies at all: not with Reduce motion (nor with the test's own switch
/// for it).
pub fn reduced() -> bool {
    super::settings::reduce_motion() || super::test_env("SKYSHOT_FLIGHT_REDUCED").is_some()
}

/// The flight of a card's picture (`img` pixels) from `area` (points on the screen) to its
/// place on the card whose window's top left corner is at `win` (points), the picture there
/// being `small` pixels, at `k` pixels to the point. It is counted in pixels at that scale from
/// the screen's origin (points times `k`), so that it lands exactly on the card's own pixels.
///
/// A large area (`thumb::FROM_POINTER`) sets off from the pointer (`pointer`, points in the
/// same space as `area`) instead, small and in its own shape (owner's choice, 15 Dec 2026, as
/// on Windows: `thumb::flight_at`).
pub fn flight_of(area: Option<[f64; 4]>, img: (u32, u32), win: (f64, f64), small: (u32, u32), k: f64, reduced: bool, pointer: Option<(f64, f64)>) -> Option<Flight> {
    let (sx, sy) = thumb::slot(small.0, small.1, k as f32);
    let to = [(win.0 * k).round() as f32 + sx as f32, (win.1 * k).round() as f32 + sy as f32, small.0 as f32, small.1 as f32];
    let pointer = pointer.map(|(x, y)| ([(x * k) as f32, (y * k) as f32], k as f32));
    thumb::flight_at(area.map(|a| a.map(|v| (v * k) as f32)), img, to, reduced, pointer)
}

/// Where the window of the flying picture goes for a picture at `pic` ([x, y, w, h] in pixels
/// at `k` pixels to the point, from the screen's origin) with `m` pixels of room for its
/// shadow: the window's frame in points, and the picture's place in its buffer (pixels).
/// macOS puts a window only on whole points, so the window is widened out to them and the
/// picture lies in it on its own pixel: half a point off a whole one at 200 % it still lands
/// exactly on the card's.
pub fn place(pic: [i32; 4], m: i32, k: f64) -> ([f64; 4], [i32; 4]) {
    let [x, y, w, h] = pic;
    let pt = |v: i32| v as f64 / k;
    let (l, t) = (pt(x - m).floor(), pt(y - m).floor());
    let (r, b) = (pt(x + w + m).ceil(), pt(y + h + m).ceil());
    let px = |v: f64| (v * k).round() as i32;
    ([l, t, r - l, b - t], [x - px(l), y - px(t), w, h])
}

/// The picture on its way to the card: a window as large as the picture is at this moment with
/// room for its shadow, moved and drawn anew each frame.
pub struct Fly {
    pub surface: Surface,
    sprite: Sprite,
    /// In pixels at the card's scale (see `flight_of`).
    path: Flight,
    /// The room for the shadow, in pixels.
    m: i32,
}

impl Drop for Fly {
    fn drop(&mut self) {
        self.surface.close();
    }
}

impl Fly {
    /// The window of the flying picture, at `k` pixels to the point, lying where the flight
    /// starts (not yet on the screen). None when it cannot be made, or when it would not be
    /// kept out of captures: then the card fades in.
    pub fn new(path: Flight, sprite: Sprite, k: f64) -> Option<Fly> {
        let m = (thumb::FLY_M * k as f32).ceil() as i32;
        let [x, y, w, h] = path.from;
        let ([wx, wy, ww, wh], _) = place([x.round() as i32, y.round() as i32, (w.round() as i32).max(1), (h.round() as i32).max(1)], m, k);
        // (above the overlay too: the picture starts where it was seen, which may still be
        // going away under it)
        let surface = Surface::new_styled(Kind::Flight, wx, wy, ww, wh, k, LEVEL_OVERLAY + 1, false, false, NONACTIVATING)?;
        // (the mouse goes through it, to whatever it flies over)
        surface.click_through();
        // (`SKYSHOT_FLIGHT_FILMED`, for a test only: left in captures, so that a film of the
        // screen shows what the eye sees of the flight)
        let filmed = super::filmed();
        if !filmed {
            surface.hide_from_capture();
        }
        // A picture that could fly into a capture does not fly.
        if !filmed && !kept_out(&surface) {
            surface.close();
            return None;
        }
        FLOWN.with(|f| f.borrow_mut().clear());
        Some(Fly { surface, sprite, path, m })
    }

    /// Draws and places the picture as it is `e` milliseconds into the flight; once it has
    /// landed it is `small`, pixel for pixel what the card shows under it.
    pub fn frame(&mut self, e: f32, small: &Pixmap) {
        let r = self.path.at(e);
        let landed = e >= thumb::FLY_MS as f32;
        let (w, h) = if landed { (small.width() as i32, small.height() as i32) } else { ((r[2].round() as i32).max(1), (r[3].round() as i32).max(1)) };
        // (on whole pixels, as the card is: where it lands it lies exactly on the card's)
        let k = self.surface.scale;
        let ([wx, wy, ww, wh], pic) = place([r[0].round() as i32, r[1].round() as i32, w, h], self.m, k);
        self.surface.resize(wx, wy, ww, wh);
        let (bw, bh) = (self.surface.w, self.surface.h);
        let (shadow, s) = (thumb::fly_shadow(e), k as f32);
        if landed {
            thumb::paint(&mut self.surface.buf, bw, (bw, bh), pic, small, if self.sprite.shaped { 0.0 } else { shadow }, s);
        } else {
            self.sprite.draw(&mut self.surface.buf, bw, (bw, bh), pic, shadow, s);
        }
        self.surface.invalidate(None);
        let alpha = (thumb::fly_alpha(e) * 255.0).round() as u8;
        self.surface.set_alpha(alpha);
        if super::test_mode() {
            let window = frame_of(&self.surface);
            let picture = [window[0] + pic[0] as f64 / k, window[1] + pic[1] as f64 / k, pic[2] as f64 / k, pic[3] as f64 / k];
            FLOWN.with(|f| f.borrow_mut().push(Frame { ms: e, window, picture, alpha }));
        }
    }
}

/// Whether a window is kept out of captures: macOS shares nothing of it (`sharingType` none),
/// and Skyshot's own captures leave it out by its number.
pub fn kept_out(s: &Surface) -> bool {
    sharing(s) == 0 && capture::kept_out_of_captures(s.number() as u32)
}

/// A window's sharing type (0: none, 1: read only).
pub fn sharing(s: &Surface) -> usize {
    unsafe { objc2::msg_send![&*s.win, sharingType] }
}

/// A window's frame as the window server has it: x, y, w, h in points from the top left of
/// the main screen.
pub fn frame_of(s: &Surface) -> [f64; 4] {
    let f: objc2_foundation::NSRect = unsafe { objc2::msg_send![&*s.win, frame] };
    let main_h = capture::screens().first().map(|s| s.h).unwrap_or(0.0);
    [f.origin.x, main_h - (f.origin.y + f.size.height), f.size.width, f.size.height]
}

/// For the live test: the frames of the last flight.
pub fn test_frames() -> Vec<Frame> {
    FLOWN.with(|f| f.borrow().clone())
}

/// `SKYSHOT_CARD_FLIGHT_TEST=1` (with `SKYSHOT_PASTEBOARD`): the overlay opens on the screen
/// the pointer is on, a quarter of it is chosen and copied (overlay.rs `test_drag_copy`), and
/// the card flies in from there. The log says, each line beginning "card flight test:", where
/// the flying window starts against the area (in points), some frames on its way, where it
/// ends against the card's picture, its sharing type and whether it is kept out of captures,
/// and the card at the end; then Skyshot quits.
pub fn live_test() {
    let say = |s: String| super::log(&format!("card flight test: {s}"));
    crate::config::update(|c| c.toasts = true);
    super::later(1.0, move || {
        let (mx, my) = capture::mouse();
        let Some(sc) = capture::screen_at(mx, my) else {
            say("no screen".into());
            super::later(0.5, super::quit);
            return;
        };
        super::overlay::open(false);
        say(format!("overlay open {}; screen at ({}, {}) {} x {} points, {} px to the point; reduce motion {}", super::overlay::is_open(), sc.x, sc.y, sc.w, sc.h, sc.scale, reduced()));
    });
    super::later(1.8, move || {
        let (mx, my) = capture::mouse();
        let sc = capture::screen_at(mx, my);
        // (`test_drag_copy` drags from a quarter of the shot to its middle: that area, in points)
        let big = super::test_env("SKYSHOT_FLIGHT_BIG").is_some();
        let area = sc.map(|s| {
            let (w, h) = ((s.w * s.scale).round() as i32, (s.h * s.scale).round() as i32);
            let (l, t, r, b) = if big { (w / 8, h / 8, w * 7 / 8, h * 7 / 8) } else { (w / 4, h / 4, w / 2, h / 2) };
            [s.x + l as f64 / s.scale, s.y + t as f64 / s.scale, (r - l) as f64 / s.scale, (b - t) as f64 / s.scale]
        });
        super::overlay::test_drag_copy();
        // (the card is shown at once; its first frame lies where the flight starts)
        let fly = super::thumb::test_fly();
        say(format!("area copied (points) {area:?}"));
        match fly {
            None => say(format!("no flying window: the card fades in (card open {})", super::thumb::is_open())),
            Some((start, sharing, kept)) => {
                let pic = test_frames().first().map(|f| f.picture);
                say(format!("flying window made: start window {start:?}, its picture {pic:?}"));
                if let (Some(a), Some(p)) = (area, pic) {
                    let k = sc.map(|s| s.scale).unwrap_or(2.0);
                    if a[2] * a[3] * k * k > (thumb::FROM_POINTER as f64) * k * k {
                        // (a large area sets off small, on the part of the area nearest the
                        // pointer: its middle on the pointer where that is well inside)
                        let (mx, my) = capture::mouse();
                        let near = |v: f64, lo: f64, len: f64, size: f64| if len > size { v.clamp(lo + size / 2.0, lo + len - size / 2.0) } else { lo + len / 2.0 };
                        let (ex, ey) = (near(mx, a[0], a[2], p[2]), near(my, a[1], a[3], p[3]));
                        let off = ((p[0] + p[2] / 2.0 - ex).abs()).max((p[1] + p[3] / 2.0 - ey).abs());
                        let fits = p[2] <= thumb::POINTER_BOX[0] as f64 + 0.01 && p[3] <= thumb::POINTER_BOX[1] as f64 + 0.01;
                        let inside = p[0] >= a[0] - 0.5 && p[1] >= a[1] - 0.5 && p[0] + p[2] <= a[0] + a[2] + 0.5 && p[1] + p[3] <= a[1] + a[3] + 0.5;
                        say(format!("a large area: the pointer at ({mx:.1}, {my:.1}), the start's middle should be ({ex:.1}, {ey:.1}): off by {off:.2} points, {:.1} x {:.1} points, inside the area {inside}: {}", p[2], p[3], if off <= 1.0 && fits && inside { "ok" } else { "FAILED" }));
                    } else {
                        let off = a.iter().zip(p.iter()).map(|(a, p)| (a - p).abs()).fold(0.0, f64::max);
                        say(format!("start against the area: off by {off:.2} points at most: {}", if off <= 1.0 { "ok" } else { "FAILED" }));
                    }
                }
                say(format!("sharing type {sharing} (0 is none): {}; kept out of Skyshot's captures {kept}: {}", if sharing == 0 { "ok" } else { "FAILED" }, if kept { "ok" } else { "FAILED" }));
            }
        }
    });
    // (the way in is over at 440 ms: looked at well after)
    super::later(2.6, move || {
        let frames = test_frames();
        say(format!("{} frames drawn", frames.len()));
        let n = frames.len();
        let gaps: Vec<f32> = frames.windows(2).map(|w| w[1].ms - w[0].ms).collect();
        say(format!("first frames at (ms) {:?}; longest gap {:.0} ms", frames.iter().take(8).map(|f| f.ms.round()).collect::<Vec<_>>(), gaps.iter().cloned().fold(0.0, f32::max)));
        for (i, f) in frames.iter().enumerate() {
            if i == 0 || i == n - 1 || i % 4 == 0 {
                say(format!("frame at {:.0} ms: picture {:?}, alpha {}", f.ms, f.picture.map(|v| (v * 10.0).round() / 10.0), f.alpha));
            }
        }
        let card = super::thumb::test_slot();
        let landed = frames.iter().rev().find(|f| f.ms >= thumb::FLY_MS as f32).map(|f| f.picture);
        say(format!("landed picture {landed:?}; the card's picture {card:?}"));
        if let (Some(l), Some(c)) = (landed, card) {
            let off = l.iter().zip(c.iter()).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            say(format!("end against the card's picture: off by {off:.2} points at most: {}", if off <= 0.01 { "ok" } else { "FAILED" }));
        }
        let (shown, n, open, label) = (super::thumb::test_shown(), super::thumb::test_state().0, super::thumb::is_open(), super::thumb::test_state().2);
        say(format!("card at the end: open {open}, on screen {shown}, cards shown {n}, says {label:?}, (flying window gone, arrived, grown, alpha) {:?}", super::thumb::test_arrival()));
    });
    super::later(3.2, move || {
        super::thumb::close();
        say("done".into());
        super::quit();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The flight is counted in the card's pixels: it starts on the area as seen (points times
    /// the scale) and lands on the card's picture, on whole pixels.
    #[test]
    fn the_flight_starts_on_the_area_and_lands_on_the_card() {
        let k = 2.0;
        let f = flight_of(Some([100.0, 50.0, 400.0, 250.0]), (800, 500), (1200.0, 700.0), (412, 258), k, false, None).expect("a flight");
        assert_eq!(f.from, [200.0, 100.0, 800.0, 500.0]);
        let (sx, sy) = thumb::slot(412, 258, 2.0);
        assert_eq!(f.to, [2400.0 + sx as f32, 1400.0 + sy as f32, 412.0, 258.0]);
        assert_eq!(f.at(0.0), f.from);
        assert_eq!(f.at(thumb::FLY_MS as f32), f.to);
        assert!(flight_of(Some([100.0, 50.0, 400.0, 250.0]), (800, 500), (1200.0, 700.0), (412, 258), k, true, None).is_none(), "Reduce motion: no flight");
        assert!(flight_of(None, (800, 500), (1200.0, 700.0), (412, 258), k, false, None).is_none(), "no area: no flight");
    }

    /// A card at half a point (its window where macOS put it, at 200 %): the flight lands on
    /// its picture's own pixels, and the flying window, on whole points, holds the picture
    /// exactly there, at 100, 200 and 300 %.
    #[test]
    fn the_landing_is_exact_on_a_card_at_half_a_point() {
        let f = flight_of(Some([100.0, 50.0, 400.0, 250.0]), (800, 500), (1229.5, 700.5), (406, 264), 2.0, false, None).expect("a flight");
        let (sx, sy) = thumb::slot(406, 264, 2.0);
        let card = [2459 + sx, 1401 + sy];
        assert_eq!([f.to[0] as i32, f.to[1] as i32], card);
        assert_eq!(f.at(thumb::FLY_MS as f32), f.to);
        for k in [1.0, 2.0, 3.0] {
            let m = (thumb::FLY_M * k as f32).ceil() as i32;
            for pic in [[card[0], card[1], 406, 264], [2459, 1401, 203, 132], [2460, 1402, 7, 5], [-301, -77, 99, 98]] {
                let (win, at) = place(pic, m, k);
                assert!(win.iter().all(|v| v.fract() == 0.0), "a window on whole points {win:?}");
                // (where the picture lies on the screen, in pixels)
                assert_eq!(((win[0] * k).round() as i32 + at[0], (win[1] * k).round() as i32 + at[1]), (pic[0], pic[1]), "at {k}");
                assert_eq!((at[2], at[3]), (pic[2], pic[3]));
                // (room for the shadow on every side, all within the window's buffer)
                let (bw, bh) = ((win[2] * k).round() as i32, (win[3] * k).round() as i32);
                assert!(at[0] >= m && at[1] >= m && at[0] + at[2] + m <= bw && at[1] + at[3] + m <= bh, "at {k}: {at:?} in {bw} x {bh}");
            }
        }
    }

    /// A large area (a window copied, a whole screen) sets off from the pointer, small and in
    /// its own shape: centred on it where that is well inside the area, else on the part of
    /// the area nearest it; a small one still from where it lies. As on Windows.
    #[test]
    fn a_large_area_sets_off_from_the_pointer() {
        let k = 2.0;
        // (a window 691 x 751 points: 1382 x 1502 px, more than FROM_POINTER at 100 %)
        let f = flight_of(Some([40.0, 30.0, 691.0, 751.0]), (1382, 1502), (1200.0, 700.0), (190, 206), k, false, Some((400.0, 400.0))).expect("a flight");
        let mid = (f.from[0] + f.from[2] / 2.0, f.from[1] + f.from[3] / 2.0);
        assert!((mid.0 - 800.0).abs() < 0.5 && (mid.1 - 800.0).abs() < 0.5, "{:?}", f.from);
        assert!(f.from[2] <= thumb::POINTER_BOX[0] * 2.0 + 0.01 && f.from[3] <= thumb::POINTER_BOX[1] * 2.0 + 0.01, "{:?}", f.from);
        assert!(((f.from[2] / f.from[3]) - 1382.0 / 1502.0).abs() < 0.01, "its own shape");
        // (the pointer below the area, as on a toolbar under it: from the area's bottom edge,
        // nearest the pointer, never from outside the area)
        let f = flight_of(Some([40.0, 30.0, 691.0, 751.0]), (1382, 1502), (1200.0, 700.0), (190, 206), k, false, Some((300.0, 900.0))).expect("a flight");
        assert!((f.from[1] + f.from[3] - (30.0 + 751.0) * 2.0).abs() < 0.5, "{:?}", f.from);
        assert!((f.from[0] + f.from[2] / 2.0 - 600.0).abs() < 0.5, "{:?}", f.from);
        // (a small area: from where it lies, wherever the pointer is)
        let small = flight_of(Some([100.0, 50.0, 400.0, 250.0]), (800, 500), (1200.0, 700.0), (412, 258), k, false, Some((700.0, 400.0))).expect("a flight");
        assert_eq!(small.from, [200.0, 100.0, 800.0, 500.0]);
    }

    /// A picture shown smaller (a picture marked up again) starts at the size it was seen,
    /// not at its own.
    #[test]
    fn a_picture_seen_smaller_starts_at_the_size_seen() {
        let f = flight_of(Some([10.0, 20.0, 300.0, 200.0]), (3000, 2000), (900.0, 600.0), (412, 274), 2.0, false, None).expect("a flight");
        let near = f.from.iter().zip([20.0, 40.0, 600.0, 400.0]).all(|(a, b)| (a - b).abs() < 0.01);
        assert!(near, "{:?}", f.from);
    }
}
