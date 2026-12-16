//! The sign that something was done, the same at every place it is done (ideas/feedback):
//! a short blue pulse on what was clicked, a small chip with a word ("Copied", "Pasted") and
//! the quiet click of Copy text (`sound::Sound::TextCopied`, which the host plays).
//!
//! The pulse: a ring in the accent, 1.5 units inside the edge, and a band that widens
//! outward from the edge, 0 to 8 units, while both fade, over a faint accent tint; about
//! 420 ms, easing out. The chip: a dark pill with a blue hairline, a tick and one word; it
//! grows in a little past its size and settles (the first quarter), holds, then fades and
//! rises a few units by 900 ms. With less motion (`anim::reduced`) there is no pulse and no
//! movement: the chip shows, and fades.
//!
//! Here is only the drawing, into the hosts' pixel buffers; each system's window asks for
//! frames while `busy`, and keeps the sign out of captures and recordings.

// (the Mac draws these too, once its hosts call them)
#![allow(dead_code)]

use crate::draw::*;
use crate::text::{self, Font};
use tiny_skia::{FilterQuality, Pixmap, PixmapMut, PixmapPaint, Stroke, Transform};

/// How long the pulse lasts, in seconds.
pub const PULSE_S: f32 = 0.42;
/// How long the chip lasts, in seconds (and with it, the whole sign).
pub const CHIP_S: f32 = 0.9;
/// How long the chip near the corner for something that arrived from another computer
/// ("Text from MacBook Pro") stays: it is not the answer to a click the eyes are on, so it
/// must stay long enough to be read (owner's report, 16 Dec 2026: it went too fast).
pub const NOTICE_S: f32 = 2.6;

/// The chip's own time for a chip that stays `total` seconds: it pops in as one of `CHIP_S`,
/// holds while it is whole, and fades out over the same last part. For `CHIP_S` or shorter,
/// `t` itself.
pub fn stretched(t: f32, total: f32) -> f32 {
    if total <= CHIP_S || t < 0.0 {
        return t;
    }
    let (whole, fade) = (CHIP_S * 0.5, CHIP_S * 0.22);
    if t < whole {
        t
    } else if t < total - fade {
        whole
    } else {
        CHIP_S - (total - t)
    }
}
/// How long a window that goes after the click (the clipboard history) stays for its sign
/// before it goes, in seconds.
pub const HOLD_S: f32 = 0.38;
/// The ring's width inside the edge, and how far the band reaches outside it, in units.
pub const RING_IN: f32 = 1.5;
pub const RING_OUT: f32 = 8.0;
/// The chip's height, in units.
pub const CHIP_H: f32 = 24.0;
/// How far the chip rises while it fades, in units: not at all. It stays where it showed, by
/// the pointer (owner's choice, 15 Dec 2026: a chip that ran away from a still pointer looked
/// odd).
pub const RISE: f32 = 0.0;
/// The room around the chip's pill in its picture, for its shadow, in units.
const CHIP_M: f32 = 8.0;

/// The pulse at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pulse {
    /// How far the band reaches outside the edge, in units (0 to `RING_OUT`).
    pub spread: f32,
    /// How much the band shows (0 to 1).
    pub band: f32,
    /// How much the ring inside the edge shows (0 to 1).
    pub ring: f32,
    /// How much of the accent tints what pulses (0 to 0.16).
    pub tint: f32,
}

/// The pulse `t` seconds after the click; None once it is over, and always with less motion.
pub fn pulse(t: f32) -> Option<Pulse> {
    pulse_with(t, crate::ui::anim::reduced())
}

pub fn pulse_with(t: f32, reduced: bool) -> Option<Pulse> {
    if reduced || !(0.0..PULSE_S).contains(&t) {
        return None;
    }
    let u = t / PULSE_S;
    let e = crate::ui::anim::ease_out(u);
    Some(Pulse { spread: RING_OUT * e, band: 0.6 * (1.0 - e), ring: 0.95 * (1.0 - u * u), tint: 0.16 * (1.0 - e) })
}

/// The chip at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chip {
    /// How much it shows (0 to 1).
    pub alpha: f32,
    /// How large it is to its own size.
    pub scale: f32,
    /// How far it has risen, in units.
    pub rise: f32,
}

/// The chip `t` seconds after the click; None before and once it is over.
pub fn chip(t: f32) -> Option<Chip> {
    chip_with(t, crate::ui::anim::reduced())
}

pub fn chip_with(t: f32, reduced: bool) -> Option<Chip> {
    if !(0.0..CHIP_S).contains(&t) {
        return None;
    }
    let p = t / CHIP_S;
    let ease = crate::ui::anim::ease_out;
    if reduced {
        // (it shows, and fades: nothing moves)
        let alpha = if p < 0.8 { 1.0 } else { 1.0 - (p - 0.8) / 0.2 };
        return Some(Chip { alpha, scale: 1.0, rise: 0.0 });
    }
    Some(if p < 0.18 {
        let k = ease(p / 0.18);
        Chip { alpha: k, scale: 0.86 + 0.18 * k, rise: 0.0 }
    } else if p < 0.28 {
        Chip { alpha: 1.0, scale: 1.04 - 0.04 * ease((p - 0.18) / 0.10), rise: 0.0 }
    } else if p < 0.78 {
        Chip { alpha: 1.0, scale: 1.0, rise: 0.0 }
    } else {
        let k = ease((p - 0.78) / 0.22);
        Chip { alpha: 1.0 - k, scale: 1.0, rise: RISE * k }
    })
}

/// Whether the sign begun `t` seconds ago still moves (the host asks for frames till then).
pub fn busy(t: f32) -> bool {
    t < CHIP_S
}

/// The outermost rectangle the pulse of (x, y, w, h) touches at scale `s`, in pixels: what a
/// host must have room for (the band reaches `RING_OUT` units outside).
pub fn pulse_bounds(x: f32, y: f32, w: f32, h: f32, s: f32) -> [f32; 4] {
    let o = RING_OUT * s;
    [x - o, y - o, w + 2.0 * o, h + 2.0 * o]
}

/// Draws the pulse `t` seconds after the click on what lies at (x, y, w, h) in pixels, its
/// corners `r` round, at scale `s`. Nothing once it is over or with less motion.
#[allow(clippy::too_many_arguments)]
pub fn draw_pulse(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, s: f32, t: f32) {
    let Some(p) = pulse(t) else { return };
    draw_pulse_as(pm, x, y, w, h, r, s, p);
}

#[allow(clippy::too_many_arguments)]
fn draw_pulse_as(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, s: f32, p: Pulse) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    if p.tint > 0.0 {
        fill_rrect(pm, x, y, w, h, r, ACCENT, (p.tint * 255.0) as u8);
    }
    let sp = p.spread * s;
    if sp > 0.2 && p.band > 0.0 {
        // (a band from the edge outward: a stroke as wide as it, half a width outside)
        let half = sp / 2.0;
        if let Some(path) = rrect(x - half, y - half, w + sp, h + sp, r + half) {
            pm.stroke_path(&path, &paint(ACCENT, (p.band * 255.0) as u8), &Stroke { width: sp, ..Default::default() }, Transform::identity(), None);
        }
    }
    if p.ring > 0.0 {
        stroke_rrect(pm, x, y, w, h, r, (RING_IN * s).max(1.0), ACCENT, (p.ring * 255.0) as u8);
    }
}

/// The chip's pill for a word at scale `s`, in units: its width and height.
pub fn chip_size(word: &str, s: f32) -> (f32, f32) {
    let tw = text::measure(word, Font::Strong, s).0 as f32 / s;
    (8.0 + 13.0 + 6.0 + tw + 10.0 + 2.0, CHIP_H)
}

thread_local! {
    /// The chip drawn last, with its word and scale: drawn once, then only placed, frame
    /// after frame (one sign shows at a time).
    static CHIP: std::cell::RefCell<Option<(String, u32, Pixmap)>> = const { std::cell::RefCell::new(None) };
}

/// The chip's picture at its own size: the pill with room around it for its shadow.
fn chip_picture(word: &str, s: f32) -> Option<Pixmap> {
    let (cw, ch) = chip_size(word, s);
    let (pw, ph) = (((cw + 2.0 * CHIP_M) * s).ceil() as u32, ((ch + 2.0 * CHIP_M) * s).ceil() as u32);
    let mut pix = Pixmap::new(pw, ph)?;
    let (x, y, w, h) = ((CHIP_M * s).round(), (CHIP_M * s).round(), (cw * s).round(), (ch * s).round());
    {
        let mut pm = pix.as_mut();
        // (a soft shadow, a little below it)
        for (grow, a) in [(5.0f32, 16u8), (3.0, 26), (1.5, 40)] {
            let g = grow * s;
            fill_rrect(&mut pm, x - g, y - g + 3.0 * s, w + 2.0 * g, h + 2.0 * g, h / 2.0 + g, 0x000000, a);
        }
        fill_rrect(&mut pm, x, y, w, h, h / 2.0, 0x141a26, 240);
        stroke_rrect(&mut pm, x, y, w, h, h / 2.0, 1.0, ACCENT, 140);
        draw_icon(&mut pm, Icon::Check, x + (1.0 + 8.0 + 6.5) * s, y + h / 2.0, 13.0 * s, ACCENT);
    }
    let th = text::measure("Ag", Font::Strong, s).1 as f32;
    let (bw, bh) = (pw as i32, ph as i32);
    text::draw(pix.data_mut(), bw, bh, (x + (1.0 + 8.0 + 13.0 + 6.0) * s).round() as i32, (y + (h - th) / 2.0).round() as i32, word, Font::Strong, 0xffffff, 255, s);
    Some(pix)
}

/// Draws the chip with `word`, `t` seconds after the click, its middle at (cx, cy) in pixels
/// of the premultiplied BGRA buffer `buf` (lw x lh), at scale `s`. Nothing once it is over.
#[allow(clippy::too_many_arguments)]
pub fn draw_chip(buf: &mut [u8], lw: i32, lh: i32, cx: f32, cy: f32, word: &str, s: f32, t: f32) {
    let Some(c) = chip(t) else { return };
    draw_chip_as(buf, lw, lh, cx, cy, word, s, c);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_chip_as(buf: &mut [u8], lw: i32, lh: i32, cx: f32, cy: f32, word: &str, s: f32, c: Chip) {
    if c.alpha <= 0.0 || word.is_empty() {
        return;
    }
    let key = s.to_bits();
    let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
    CHIP.with(|m| {
        let mut m = m.borrow_mut();
        if !m.as_ref().is_some_and(|(w, k, _)| w == word && *k == key) {
            *m = chip_picture(word, s).map(|pix| (word.to_string(), key, pix));
        }
        let Some((_, _, pix)) = m.as_ref() else { return };
        let (pw, ph) = (pix.width() as f32, pix.height() as f32);
        let cy = cy - c.rise * s;
        let (tf, quality) = if (c.scale - 1.0).abs() < 0.001 {
            // (at its own size it lies on whole pixels: as sharp as it was drawn)
            (Transform::from_translate((cx - pw / 2.0).round(), (cy - ph / 2.0).round()), FilterQuality::Nearest)
        } else {
            (Transform::from_translate(-pw / 2.0, -ph / 2.0).post_scale(c.scale, c.scale).post_translate(cx, cy), FilterQuality::Bilinear)
        };
        let paint = PixmapPaint { opacity: c.alpha.clamp(0.0, 1.0), quality, ..PixmapPaint::default() };
        pm.draw_pixmap(0, 0, pix.as_ref(), &paint, tf, None);
    });
}

/// The rectangle (pixels) the chip of `word` covers at most, its middle at (cx, cy): at its
/// largest (1.04) and with its shadow.
pub fn chip_bounds(word: &str, cx: f32, cy: f32, s: f32) -> [f32; 4] {
    let (cw, ch) = chip_size(word, s);
    let (w, h) = ((cw + 2.0 * CHIP_M) * s * 1.04 + 2.0, (ch + 2.0 * CHIP_M) * s * 1.04 + 2.0);
    [cx - w / 2.0, cy - h / 2.0 - RISE * s, w, h + RISE * s]
}

/// Where the chip of `word` stands for something done at a point (px, py), such as the
/// mouse let go over the words of Copy text: its middle `ABOVE` units above the point, so
/// that the pointer does not cover it, and kept inside `area` ([x, y, w, h], the screen's
/// part for windows), below the point where there is no room above. In pixels at scale `s`
/// (a Mac passes points and 1).
pub fn chip_above(word: &str, px: f32, py: f32, area: [f32; 4], s: f32) -> (f32, f32) {
    let (cw, ch) = chip_size(word, s);
    let (hw, hh) = ((cw / 2.0 + 4.0) * s, (ch / 2.0 + 4.0) * s);
    let [ax, ay, aw, ah] = area;
    let cx = px.clamp(ax + hw, (ax + aw - hw).max(ax + hw));
    let up = py - ABOVE * s;
    let cy = if up - hh >= ay { up } else { py + ABOVE * s };
    (cx, cy.clamp(ay + hh, (ay + ah - hh).max(ay + hh)))
}

/// How far above the point it is about the chip of `chip_above` stands, in units.
pub const ABOVE: f32 = 30.0;

/// Where the chip for something done with the pointer at (px, py) stands: right beside the
/// pointer, to the right of its arrow (where a tooltip would be), so that it is where the eyes
/// already are and the arrow does not cover it; to the left of the pointer where there is no
/// room on the right. Kept inside `area`. In pixels at scale `s` (a Mac passes points and 1).
pub fn chip_by(word: &str, px: f32, py: f32, area: [f32; 4], s: f32) -> (f32, f32) {
    let (cw, ch) = chip_size(word, s);
    let (hw, hh) = ((cw / 2.0 + 4.0) * s, (ch / 2.0 + 4.0) * s);
    let [ax, ay, aw, ah] = area;
    let right = px + BESIDE * s + cw * s / 2.0;
    let cx = if right + hw - cw * s / 2.0 <= ax + aw { right } else { px - 8.0 * s - cw * s / 2.0 };
    let cy = py + DOWN * s;
    (cx.clamp(ax + hw, (ax + aw - hw).max(ax + hw)), cy.clamp(ay + hh, (ay + ah - hh).max(ay + hh)))
}

/// How far to the right of the pointer the chip of `chip_by` begins, and how far below the
/// pointer's tip its middle is, in units (clear of the arrow of a pointer at 100 %).
pub const BESIDE: f32 = 18.0;
pub const DOWN: f32 = 12.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chip_for_a_point_stands_above_it_and_on_the_screen() {
        let area = [0.0, 0.0, 1920.0, 1080.0];
        for s in [1.0f32, 1.5, 2.0] {
            // (in the open: right above the point, clear of the pointer)
            let (cx, cy) = chip_above("Copied", 800.0, 500.0, area, s);
            assert_eq!(cx, 800.0);
            assert_eq!(cy, 500.0 - ABOVE * s);
            assert!(500.0 - cy > (CHIP_H / 2.0) * s, "the pointer does not cover it");
            // (at the top of the screen: below the point instead)
            let (_, cy) = chip_above("Copied", 800.0, 10.0, area, s);
            assert!(cy > 10.0);
            // (at the sides: whole on the screen)
            let (cw, _) = chip_size("Copied", s);
            let (cx, _) = chip_above("Copied", 2.0, 500.0, area, s);
            assert!(cx - cw * s / 2.0 >= 0.0);
            let (cx, _) = chip_above("Copied", 1919.0, 500.0, area, s);
            assert!(cx + cw * s / 2.0 <= 1920.0);
        }
        // (a screen that does not begin at 0: a second one on the left, at 100 %)
        let (cx, cy) = chip_above("Copied", -1910.0, 300.0, [-1920.0, 0.0, 1920.0, 1080.0], 1.0);
        assert!(cx > -1920.0 + 30.0 && cy == 300.0 - ABOVE);
    }

    #[test]
    fn the_pulse_widens_outward_and_fades_in_about_420_ms() {
        let first = pulse_with(0.0, false).unwrap();
        assert_eq!(first.spread, 0.0);
        assert!((first.ring - 0.95).abs() < 1e-6 && (first.band - 0.6).abs() < 1e-6 && (first.tint - 0.16).abs() < 1e-6);
        let mut last = first;
        for i in 1..42 {
            let p = pulse_with(i as f32 * 0.01, false).unwrap();
            // (always further out, always fainter)
            assert!(p.spread > last.spread && p.spread <= RING_OUT, "{p:?}");
            assert!(p.band < last.band && p.ring < last.ring && p.tint < last.tint, "{p:?}");
            last = p;
        }
        // (eased out: most of the way in the first half)
        assert!(pulse_with(PULSE_S / 2.0, false).unwrap().spread > 0.8 * RING_OUT);
        // (the ring is about half at 70 %, as the mockup has it)
        let r = pulse_with(0.7 * PULSE_S, false).unwrap().ring;
        assert!((0.4..0.6).contains(&r), "{r}");
        assert_eq!(pulse_with(PULSE_S, false), None);
        assert_eq!(pulse_with(-0.01, false), None);
        // with less motion: no pulse at all
        assert_eq!(pulse_with(0.0, true), None);
        assert_eq!(pulse_with(0.2, true), None);
        assert_eq!(pulse_bounds(10.0, 20.0, 30.0, 40.0, 2.0), [-6.0, 4.0, 62.0, 72.0]);
    }

    #[test]
    fn the_chip_stands_beside_the_pointer_and_stays_on_the_screen() {
        let area = [0.0, 0.0, 1920.0, 1040.0];
        for s in [1.0f32, 2.0] {
            let (cw, ch) = chip_size("Copied", s);
            let (cx, cy) = chip_by("Copied", 800.0, 500.0, area, s);
            // (to the right of the arrow, its left edge clear of it, a little below the tip)
            assert!((cx - cw * s / 2.0 - (800.0 + BESIDE * s)).abs() < 0.01, "{s}: {cx}");
            assert!((cy - (500.0 + DOWN * s)).abs() < 0.01);
            // (at the right edge: on the left of the pointer instead)
            let (lx, _) = chip_by("Copied", 1915.0, 500.0, area, s);
            assert!(lx + cw * s / 2.0 <= 1915.0, "{s}: {lx}");
            // (at the bottom: kept on the screen)
            let (_, by) = chip_by("Copied", 800.0, 1039.0, area, s);
            assert!(by + ch * s / 2.0 <= 1040.0, "{s}: {by}");
        }
    }

    #[test]
    fn the_chip_pops_holds_then_fades_in_place_by_900_ms() {
        let at = |p: f32| chip_with(p * CHIP_S, false).unwrap();
        assert_eq!(at(0.0), Chip { alpha: 0.0, scale: 0.86, rise: 0.0 });
        // (past its size at 18 %, its size from 28 % on, whole until 78 %)
        assert!((at(0.18).scale - 1.04).abs() < 1e-3 && (at(0.18).alpha - 1.0).abs() < 1e-6);
        let peak = (0..=100).map(|i| at(i as f32 / 101.0).scale).fold(0.0, f32::max);
        assert!((1.035..=1.0401).contains(&peak), "{peak}");
        for p in [0.28, 0.4, 0.6, 0.77] {
            assert_eq!(at(p), Chip { alpha: 1.0, scale: 1.0, rise: 0.0 }, "at {p}");
        }
        // (then fainter, where it stands)
        let (a, b) = (at(0.85), at(0.95));
        assert!(b.alpha < a.alpha && b.rise == 0.0 && a.rise == 0.0);
        assert!(at(0.999).alpha < 0.01);
        assert_eq!(chip_with(CHIP_S, false), None);
        assert!(busy(CHIP_S - 0.01) && !busy(CHIP_S));
        // with less motion: it only shows and fades, never moves
        for i in 0..90 {
            let c = chip_with(i as f32 * 0.01, true).unwrap();
            assert_eq!((c.scale, c.rise), (1.0, 0.0));
            assert!(c.alpha <= 1.0 && c.alpha >= 0.0);
        }
        assert_eq!(chip_with(0.0, true).unwrap().alpha, 1.0);
        assert!(chip_with(0.95 * CHIP_S, true).unwrap().alpha < 0.3);
        // (the pulse ends well before the chip; the history waits less than both)
        assert!(HOLD_S < PULSE_S && PULSE_S < CHIP_S);
        // (a notice stays longer: whole for most of it, faded at its end, gone after it)
        assert_eq!(stretched(0.1, NOTICE_S), 0.1);
        let held = chip_with(stretched(1.5, NOTICE_S), false).unwrap();
        assert_eq!((held.alpha, held.scale), (1.0, 1.0));
        assert!(chip_with(stretched(NOTICE_S - 0.05, NOTICE_S), false).unwrap().alpha < 0.3);
        assert_eq!(chip_with(stretched(NOTICE_S, NOTICE_S), false), None);
        assert_eq!(stretched(0.5, CHIP_S), 0.5);
    }

    #[test]
    fn the_chip_is_one_word_wide_and_stays_within_its_bounds() {
        for s in [1.0, 1.5, 2.0] {
            let (w1, h) = chip_size("Copied", s);
            let (w2, _) = chip_size("Text from MacBook Pro", s);
            assert_eq!(h, CHIP_H);
            assert!(w1 > 40.0 && w1 < 110.0, "{w1}");
            assert!(w2 > w1 + 40.0);
            // drawn in the middle of a buffer, it touches nothing outside its bounds
            let (lw, lh) = ((240.0 * s) as i32, (120.0 * s) as i32);
            let mut buf = vec![0u8; (lw * lh * 4) as usize];
            let (cx, cy) = (lw as f32 / 2.0, lh as f32 / 2.0);
            for c in [Chip { alpha: 1.0, scale: 1.04, rise: 0.0 }, Chip { alpha: 0.5, scale: 1.0, rise: RISE }] {
                draw_chip_as(&mut buf, lw, lh, cx, cy, "Copied", s, c);
            }
            let [bx, by, bw, bh] = chip_bounds("Copied", cx, cy, s);
            let mut inked = 0;
            for y in 0..lh {
                for x in 0..lw {
                    if buf[((y * lw + x) * 4 + 3) as usize] > 0 {
                        inked += 1;
                        assert!(x as f32 >= bx.floor() && (x as f32) < (bx + bw).ceil() && y as f32 >= by.floor() && (y as f32) < (by + bh).ceil(), "a pixel at {x},{y} at {s}");
                    }
                }
            }
            assert!(inked as f32 > w1 * h * s * s * 0.8, "the pill is drawn");
            // (the middle of the pill is the dark fill, nearly solid)
            let mid = (((cy as i32) * lw + (cx as i32 - (w1 * s / 2.0) as i32 + (4.0 * s) as i32)) * 4) as usize;
            assert!(buf[mid + 3] > 200);
        }
    }

    #[test]
    fn the_pulse_stays_within_its_band_and_leaves_the_middle_tinted_only() {
        let (lw, lh) = (100, 80);
        let mut px = Pixmap::new(lw, lh).unwrap();
        let p = pulse_with(0.12, false).unwrap();
        draw_pulse_as(&mut px.as_mut(), 30.0, 25.0, 40.0, 30.0, 6.0, 1.0, p);
        let [bx, by, bw, bh] = pulse_bounds(30.0, 25.0, 40.0, 30.0, 1.0);
        for y in 0..lh {
            for x in 0..lw {
                let a = px.pixel(x, y).unwrap().alpha();
                if a > 0 {
                    assert!(x as f32 >= bx - 1.0 && (x as f32) < bx + bw + 1.0 && y as f32 >= by - 1.0 && (y as f32) < by + bh + 1.0, "{x},{y}");
                }
            }
        }
        // (the edge carries the ring; the middle only the faint tint)
        let edge = px.pixel(50, 25).unwrap().alpha();
        let middle = px.pixel(50, 40).unwrap().alpha();
        assert!(edge > 120, "{edge}");
        assert!(middle > 0 && middle < 50, "{middle}");
        // (outside, the band)
        assert!(px.pixel(50, 22).unwrap().alpha() > 0);
    }
}
