//! The countdown of a delayed capture or recording. A seconds chip under Delay capture, Record
//! or GIF starts it: the menu shrinks into a small shape that counts, the frozen picture and
//! its dimming go so that the screen is live and usable, and at zero the same area is taken
//! again (the marks drawn before stay on the new picture) or the recording starts.
//!
//! While it counts nothing of it lies in the overlay's own picture: the overlay's window fades
//! away (`count_veil`) and lets the mouse through, and the countdown is drawn into small
//! see-through pictures of its own (`count_pane`, `count_strips`), which each system shows in
//! windows above everything, left out of what is captured. Only the countdown's shape takes a
//! click (`count_hot`): it cancels. Esc does not, for the keyboard is the other program's.
//!
//! Three looks (Settings > Menu): the menu shrinks into its own middle, a small ring or a
//! capsule with a red line that drains; a dense red core that strains outward a little more
//! each second and bursts back; or the area's own outline draining, with the seconds on a tab
//! at a corner.
//!
//! This is a part of the overlay (a child module: it reaches the overlay's own fields).

use super::*;
use crate::ui::anim::{ease_in_out as eio, ease_out as eo, mix};
use std::time::Instant;

/// What Settings > Menu calls the three looks, in the order of `config.countdown`.
pub const STYLES: [&str; 3] = ["Big bang", "Follows the menu", "Edge line"];
/// What the system says when the screen could not be taken again (at the end of a countdown,
/// or by "Now"): its title and its line.
pub const RETAKE_FAILED: (&str, &str) = ("Couldn't retake", "Kept your picture and marks.");
/// The seconds a countdown can run, as the chips offer them.
pub const SECS: [u8; 3] = [3, 5, 10];
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style {
    Bang,
    Follow,
    Edge,
}

/// The look chosen in Settings. With less motion asked for, Big bang is Follows the menu.
pub fn style() -> Style {
    style_of(crate::config::get().countdown, crate::ui::anim::reduced())
}

pub fn style_of(setting: u8, reduced: bool) -> Style {
    match setting {
        1 => Style::Follow,
        2 => Style::Edge,
        _ if reduced => Style::Follow,
        _ => Style::Bang,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    /// It counts: the screen is live.
    Go,
    /// The picture was taken again: the menu grows back over it.
    Back,
    /// Cancelled by a click: the menu grows back over the old picture.
    Cancel,
}

/// What the system's window does next (`Overlay::count_tick`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    /// Nothing is counting.
    Idle,
    /// Draw the next frame.
    Run,
    /// Zero: take the screen again now and give it to `count_shot`.
    Shoot,
    /// Zero: start the recording (`Action::Record` or `Action::Gif`), from `count_handoff`.
    Start(Action),
    /// The menu is back: the countdown's windows go.
    Done,
}

/// The menu as it stood when the countdown began: what shrinks away and grows back.
#[derive(Clone)]
enum Menu {
    Ring {
        cx: f32,
        cy: f32,
        one: bool,
        hub: f32,
        b0: f32,
        b1: f32,
        /// The band of commands as it stood (stepped out for the seconds on the ring with
        /// tools) and where it rests.
        a0: f32,
        a1: f32,
        ra0: f32,
        ra1: f32,
        acts: Vec<(Btn, f32)>,
        tools: Vec<(Icon, f32)>,
        sa: f32,
        sb: f32,
    },
    Bar {
        rect: R,
        items: Vec<(Btn, R)>,
        seps: Vec<i32>,
        vertical: bool,
    },
}

pub struct Count {
    /// Delay capture, Record or GIF.
    pub src: Btn,
    pub secs: u8,
    pub style: Style,
    pub phase: Phase,
    since: Instant,
    menu: Menu,
    /// The menu's scale (`Overlay::ui`) and the screen's.
    sc: f32,
    scale: f32,
    /// Edge line: the middle of the seconds tab, and the corner the line starts from
    /// (0 top left, then clockwise).
    q: (f32, f32),
    corner: usize,
    /// What the overlay's own picture showed at the last step: the flash, the real menu.
    flashed: bool,
    menu_real: bool,
    /// The pointer is on the shape: the red cross shows in place of the number.
    hover: bool,
    hov: Glide,
    /// Where a cancel took over from the counting.
    p0: f32,
    g0: f32,
    rem0: f32,
    dim0: f32,
    reduced: bool,
    /// The number the countdown shows now, as last heard: a new one ticks (`count_tick`).
    heard: u8,
}

/// One frame's numbers, as the mockup's `frameVals`.
#[derive(Clone, Copy, Debug)]
pub struct Vals {
    /// How far the menu has shrunk, 0 to 1; how far the shape has glided to the corner (edge).
    pub p: f32,
    pub g: f32,
    /// How much of the frozen picture and its dimming shows; how much of the countdown.
    pub dim: f32,
    pub vis: f32,
    /// How much time is left, 1 to 0; how far the line has drawn itself in.
    pub rem: f32,
    pub arc_in: f32,
    pub rip: f32,
    pub rip2: f32,
    pub chk: f32,
    pub num: f32,
    /// Milliseconds since the phase began, and the whole countdown's.
    pub t: f32,
    pub total: f32,
}

/// The small shape a countdown hands to the recording control, which it then flows into: its
/// middle on the screen (pixels), its size and rounding (units), the scale, and where its last
/// red was, from its middle (units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handoff {
    pub x: i32,
    pub y: i32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
    pub scale: f32,
    pub red: (f32, f32),
    pub red_r: f32,
    pub reduced: bool,
}

const RS: f32 = 18.0;
/// How long the countdown's picture of the menu and the real menu cross-fade, at the start and
/// at the end (ms).
const HAND: f32 = 110.0;
/// How long one second's number takes to give way to the next (ms).
const SWAP: f32 = 110.0;
/// The white flash over the area as it is taken again: how strong, and how long it fades (ms).
const FLASH: f32 = 0.28;
const FLASH_MS: f32 = 320.0;
/// How much room the area's outline leaves round the countdown's shape where the two meet
/// (the screen's units): the outline goes round the shape in a rounded cut-out, and the number
/// and the frame never touch.
pub const NOTCH: f32 = 5.0;

/// Whether the point lies in the rounded box (its middle, width, height and rounding).
fn in_round(px: f32, py: f32, n: (f32, f32, f32, f32, f32)) -> bool {
    let (cx, cy, w, h, r) = n;
    let (dx, dy) = ((px - cx).abs() - (w / 2.0 - r), (py - cy).abs() - (h / 2.0 - r));
    if dx > r || dy > r {
        return false;
    }
    dx <= 0.0 || dy <= 0.0 || dx * dx + dy * dy <= r * r
}
/// The toolbar's own corner radius, which the capsule keeps.
const BAR_R: f32 = 12.0;

fn back_out(x: f32) -> f32 {
    1.0 + 2.3 * (x - 1.0).powi(3) + 1.3 * (x - 1.0).powi(2)
}

fn c01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// The icon of a command, as the countdown and the chips draw it.
pub fn cmd_icon(b: Btn) -> Option<Icon> {
    Some(match b {
        Btn::Delay => Icon::Stopwatch,
        Btn::Record => Icon::Video,
        Btn::Gif => Icon::Gif,
        Btn::Copy => Icon::Copy,
        Btn::Save => Icon::Save,
        Btn::Pin => Icon::Pin,
        Btn::Pdf => Icon::Pdf,
        Btn::Print => Icon::Print,
        Btn::Ocr => Icon::Ocr,
        Btn::Scroll => Icon::Scroll,
        Btn::Close => Icon::Close,
        Btn::Undo => Icon::Undo,
        Btn::Private => Icon::Private,
        Btn::Backdrop => Icon::Backdrop,
        radial::MARKUP => Icon::Pen,
        _ => return None,
    })
}

/// The strain of Big bang: the core lands a little too small and springs out, then beats as a
/// heart does at every second, harder each time and faster in the last, against a frame it
/// cannot pass; a tremble in the last second.
pub struct Bang {
    pub bump: f32,
    pub off: [f32; 3],
    pub max: f32,
    pub hit: f32,
    pub heat: f32,
    /// How far the core is shaken out of its place in the last second (units).
    pub shake: (f32, f32),
    /// The flash as the menu lands in the core, 1 to 0.
    pub land: f32,
}

/// When the menu has landed in the core (ms).
const LAND: f32 = 340.0;
/// How far Big bang's shock line runs out from the core as the menu bursts back (units).
const WAVE: f32 = 96.0;

/// One beat: a quick swell that rings out; `x` is the seconds since it began.
fn beat(x: f32) -> f32 {
    if x < 0.0 {
        return 0.0;
    }
    c01(x / 0.016) * (-10.0 * x).exp() * (21.0 * x).cos()
}

/// The menu bursting out of the core: fast, past its size by a tenth, and settling.
fn burst(x: f32) -> f32 {
    let x = c01(x);
    1.0 - (1.0 - x) * (-6.0 * x).exp() * (8.5 * x).cos()
}

/// A number from 0 to 1 that is always the same for the same spark and use.
fn chance(i: usize, k: f32) -> f32 {
    ((i as f32 * 12.9898 + k * 78.233).sin() * 43758.547).rem_euclid(1.0)
}

pub fn bang_vals(t: f32, total: f32, counting: bool, bar: bool, hub: f32) -> Bang {
    let max = if bar { 8.0 } else { hub - 25.0 };
    let sf = if bar { 0.42 } else { 1.0 };
    let base = if bar { 1.0 } else { 0.0 };
    if !counting {
        return Bang { bump: 0.0, off: [1.0, 2.0, 3.0].map(|i: f32| (3.0 * i * sf + base).min(max)), max, hit: 0.0, heat: 0.0, shake: (0.0, 0.0), land: 0.0 };
    }
    let f = c01(t / total);
    let left = total - t;
    let (mut bump, mut land) = (0.0, 0.0);
    if t >= LAND {
        // (it arrives fast: on past its size, and back out a little over it)
        let x = (t - LAND) / 1000.0;
        bump -= 5.0 * (-9.0 * x).exp() * (24.0 * x).sin();
        land = 1.0 - c01((t - LAND) / 240.0);
    }
    // (two beats at every second, as a heart's; three pairs in the last one, each sooner)
    let mut pair = |at: f32, amp: f32, gap: f32| {
        if at > 600.0 && at <= t {
            let x = (t - at) / 1000.0;
            bump += amp * (beat(x) + 0.55 * beat(x - gap));
        }
    };
    let mut n = ((total - 1.0) / 1000.0).floor() as i32;
    while n >= 1 {
        let tk = total - n as f32 * 1000.0;
        pair(tk, 2.5 + 5.5 * (tk / total), 0.17);
        n -= 1;
    }
    pair(total - 620.0, 8.4, 0.14);
    pair(total - 290.0, 8.8, 0.12);
    let mut shake = (0.0, 0.0);
    if left < 1000.0 {
        let k = 1.0 - left / 1000.0;
        bump += 0.7 * (t / 30.0).sin() * k;
        shake = (0.8 * k * k * (t * 0.083).sin(), 0.8 * k * k * (t * 0.067 + 1.3).cos());
    }
    let spread = mix(3.0, 6.0, f);
    let off = [1.0, 2.0, 3.0].map(|i: f32| ((spread * i + bump.max(0.0) * (0.5 + 0.3 * i)) * sf + base).min(max));
    let last = c01(1.0 - left / 1000.0);
    Bang { bump: bump * sf, off, max, hit: c01((off[2] - (max - 1.5)) / 1.5), heat: c01(bump.abs() / 6.0 + f * 0.5 + 0.3 * last), shake, land }
}

/// A soft round light laid over what is there, straight into a picture (premultiplied BGRA):
/// strongest in its middle, nothing at its rim (`rx`, `ry` from the middle), white as far as
/// `hot` of the way out (0 to 1) and red from there. A shaded fill of this size was most of a
/// frame; this is a pass over its box with a table.
fn bloom(pm: &mut PixmapMut, cx: f32, cy: f32, rx: f32, ry: f32, a: f32, hot: f32) {
    if a <= 0.004 || rx < 1.0 || ry < 1.0 {
        return;
    }
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let mut lut = [[0u32; 4]; 257];
    for (i, e) in lut.iter_mut().enumerate() {
        let r = (i as f32 / 256.0).sqrt();
        let al = c01(a) * (1.0 - r).powf(1.5);
        let white = if hot > 0.0 { c01(1.0 - r / hot) } else { 0.0 };
        let ch = |c: u32| mix(c as f32, 255.0, white) * al;
        *e = [ch(RED & 255) as u32, ch((RED >> 8) & 255) as u32, ch((RED >> 16) & 255) as u32, (255.0 * al) as u32];
    }
    let (y0, y1) = (((cy - ry).floor() as i32).max(0), ((cy + ry).ceil() as i32).min(h));
    let data = pm.data_mut();
    for y in y0..y1 {
        let dy = (y as f32 + 0.5 - cy) / ry;
        let dy2 = dy * dy;
        if dy2 >= 1.0 {
            continue;
        }
        // (only the row's own stretch of the round)
        let half = rx * (1.0 - dy2).sqrt();
        let (x0, x1) = (((cx - half).floor() as i32).max(0), ((cx + half).ceil() as i32).min(w));
        if x1 <= x0 {
            continue;
        }
        let row = &mut data[(y * w + x0) as usize * 4..(y * w + x1) as usize * 4];
        for (i, px) in row.chunks_exact_mut(4).enumerate() {
            let dx = ((x0 + i as i32) as f32 + 0.5 - cx) / rx;
            let q = dx * dx + dy2;
            if q >= 1.0 {
                continue;
            }
            let e = &lut[(q * 256.0) as usize];
            // (nearly all of it falls on nothing: the picture is empty where it is drawn first)
            if px[3] == 0 {
                px.copy_from_slice(&[e[0] as u8, e[1] as u8, e[2] as u8, e[3] as u8]);
                continue;
            }
            let k = 256 - e[3] - (e[3] >> 7);
            for c in 0..4 {
                px[c] = (e[c] + ((px[c] as u32 * k) >> 8)).min(255) as u8;
            }
        }
    }
}

/// A straight streak of light from one point to another, in a soft red glow.
fn streak(pm: &mut PixmapMut, a: (f32, f32), z: (f32, f32), wd: f32, rgb: u32, al: f32) {
    if al <= 0.02 {
        return;
    }
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(a.0, a.1);
    pb.line_to(z.0, z.1);
    if let Some(p) = pb.finish() {
        stroke_path(pm, &p, wd * 2.6, RED, al * 0.22);
        stroke_path(pm, &p, wd, rgb, al);
    }
}

/// A colour between two, `k` of the way.
fn blend(a: u32, z: u32, k: f32) -> u32 {
    let ch = |s: u32| (mix(((a >> s) & 255) as f32, ((z >> s) & 255) as f32, c01(k)) as u32) << s;
    ch(16) | ch(8) | ch(0)
}

/// The small shape's size and rounding, in units.
pub fn target(style: Style, bar: bool) -> (f32, f32, f32) {
    match (style, bar) {
        (Style::Edge, _) => (28.0, 20.0, 7.0),
        (Style::Bang, true) => (66.0, 26.0, BAR_R),
        (Style::Bang, false) => (48.0, 48.0, 24.0),
        (Style::Follow, true) => (62.0, 30.0, BAR_R),
        (Style::Follow, false) => (2.0 * RS, 2.0 * RS, RS),
    }
}

/// Points round a rounded box, clockwise from the end of its top left corner (as an SVG
/// rectangle is drawn), evenly spaced along it; and the same turned to start at `start` (0 to
/// 1 of the way round).
fn round_points(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<(f32, f32)> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let mut raw: Vec<(f32, f32)> = Vec::new();
    let corner = |cx: f32, cy: f32, a0: f32, raw: &mut Vec<(f32, f32)>| {
        let n = 10;
        for i in 0..=n {
            let a = (a0 + 90.0 * i as f32 / n as f32).to_radians();
            raw.push((cx + r * a.cos(), cy + r * a.sin()));
        }
    };
    raw.push((x + r, y));
    corner(x + w - r, y + r, -90.0, &mut raw);
    corner(x + w - r, y + h - r, 0.0, &mut raw);
    corner(x + r, y + h - r, 90.0, &mut raw);
    corner(x + r, y + r, 180.0, &mut raw);
    raw
}

/// The part of the line through `pts` from `from` to `from + len` of its whole length (each 0
/// to 1), as a path.
fn part_path(pts: &[(f32, f32)], from: f32, len: f32) -> Option<tiny_skia::Path> {
    let total: f32 = pts.windows(2).map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1)).sum();
    if total <= 0.0 || len <= 0.0 {
        return None;
    }
    let (a, b) = (from.clamp(0.0, 1.0) * total, (from + len).clamp(0.0, 1.0) * total);
    let mut pb = tiny_skia::PathBuilder::new();
    let mut run = 0.0;
    let mut begun = false;
    for p in pts.windows(2) {
        let d = (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1);
        if d <= 0.0 {
            continue;
        }
        let (s, e) = (run, run + d);
        run = e;
        if e < a || s > b {
            continue;
        }
        let at = |v: f32| {
            let k = ((v - s) / d).clamp(0.0, 1.0);
            (p[0].0 + (p[1].0 - p[0].0) * k, p[0].1 + (p[1].1 - p[0].1) * k)
        };
        if !begun {
            let (x, y) = at(a.max(s));
            pb.move_to(x, y);
            begun = true;
        }
        let (x, y) = at(b.min(e));
        pb.line_to(x, y);
    }
    pb.finish()
}

fn stroke_path(pm: &mut PixmapMut, path: &tiny_skia::Path, wd: f32, rgb: u32, a: f32) {
    let a = (a.clamp(0.0, 1.0) * 255.0) as u8;
    if a == 0 {
        return;
    }
    let st = tiny_skia::Stroke { width: wd, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
    pm.stroke_path(path, &paint(rgb, a), &st, tiny_skia::Transform::identity(), None);
}

/// A rounded outline, `a` of it showing.
fn outline(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, wd: f32, rgb: u32, a: f32) {
    if w <= 0.5 || h <= 0.5 {
        return;
    }
    if let Some(p) = rrect(x, y, w, h, r.min(w / 2.0).min(h / 2.0).max(0.01)) {
        stroke_path(pm, &p, wd, rgb, a);
    }
}

/// The near-solid plate of a small shape with its soft shadow, as the recording control's:
/// there is no frosted glass over a live screen. `tint` is how solid it is (0 to 255), `k` how
/// small its shadow (0 the menu's, 1 the small shape's).
pub fn plate(pm: &mut PixmapMut, cx: f32, cy: f32, w: f32, h: f32, r: f32, sc: f32, tint: u8, k: f32, a: f32) {
    if w <= 0.5 || h <= 0.5 || a <= 0.004 {
        return;
    }
    let (x, y) = (cx - w / 2.0, cy - h / 2.0);
    let r = r.min(w / 2.0).min(h / 2.0);
    let (step, drop) = (mix(2.4, 1.3, k) * sc, mix(6.0, 2.5, k) * sc);
    for i in (1..=7).rev() {
        let g = i as f32 * step;
        let f = 1.0 - i as f32 / 8.0;
        fill_rrect(pm, x - g, y - g + drop, w + 2.0 * g, h + 2.0 * g, r + g, 0x000000, ((15.0 * f * f * a).round().max(if a > 0.5 { 1.0 } else { 0.0 })) as u8);
    }
    fill_rrect(pm, x, y, w, h, r, glass_rgb(), (tint as f32 * a) as u8);
    outline(pm, x + 0.5, y + 0.5, w - 1.0, h - 1.0, r, 1.0, layer(), la(40) as f32 / 255.0 * a);
}

/// The red cross on its red tile: a click here cancels.
fn cross_tile(pm: &mut PixmapMut, cx: f32, cy: f32, w: f32, h: f32, r: f32, sc: f32, on: f32, a: f32) {
    if on * a <= 0.01 {
        return;
    }
    let k = 0.7 + 0.3 * on;
    let (w, h, r) = (w * k * sc, h * k * sc, r * k * sc);
    let al = on * a;
    for (g, f) in [(3.0, 0.16), (1.5, 0.3)] {
        fill_rrect(pm, cx - w / 2.0 - g * sc, cy - h / 2.0 - g * sc, w + 2.0 * g * sc, h + 2.0 * g * sc, r + g * sc, RED, (255.0 * f * al) as u8);
    }
    fill_rrect(pm, cx - w / 2.0, cy - h / 2.0, w, h, r, RED, (255.0 * al) as u8);
    let d = 3.0 * k * sc;
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(cx - d, cy - d);
    pb.line_to(cx + d, cy + d);
    pb.move_to(cx + d, cy - d);
    pb.line_to(cx - d, cy + d);
    if let Some(p) = pb.finish() {
        stroke_path(pm, &p, 1.6 * sc, 0xffffff, al);
    }
}

/// An icon with `a` of it showing.
fn icon_a(pm: &mut PixmapMut, icon: Icon, x: f32, y: f32, size: f32, rgb: u32, a: f32, deg: f32) {
    if a <= 0.02 || size < 2.0 {
        return;
    }
    if a >= 0.99 {
        draw_icon_turned(pm, icon, x, y, size, rgb, deg);
        return;
    }
    let m = (size * 0.8).ceil() as i32 + 2;
    ghost(pm, R { l: x as i32 - m, t: y as i32 - m, r: x as i32 + m, b: y as i32 + m }, a, |pm| draw_icon_turned(pm, icon, x, y, size, rgb, deg));
}

/// A number in the strong weight, `px` pixels high, centred on (cx, cy), `a` of it showing.
fn number(pm: &mut PixmapMut, n: u8, cx: f32, cy: f32, px: f32, rgb: u32, a: f32) {
    if a <= 0.02 {
        return;
    }
    let s = n.to_string();
    let (tw, th) = text::measure_px(&s, px);
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let (x, y) = ((cx - tw as f32 / 2.0).round() as i32, (cy - th as f32 / 2.0).round() as i32);
    ghost(pm, R { l: x - 1, t: y - 1, r: x + tw + 1, b: y + th + 1 }, a.min(1.0), |pm| text::draw_px(pm.data_mut(), w, h, x, y, &s, px, rgb));
}

/// A part of a box's outline in whole pixels: from `from` to `from + len` of the way round
/// (each 0 to 1; clockwise from the top left corner), `bw` thick, lying outside the box
/// (l, t, w, h). The red frame of a recording draws itself with this, and the area's edge
/// line drains with it.
pub fn box_run(pm: &mut PixmapMut, l: f32, t: f32, w: f32, h: f32, bw: f32, rgb: u32, a: u8, from: f32, len: f32) {
    if a == 0 || len <= 0.0 || w <= 0.0 || h <= 0.0 {
        return;
    }
    let per = 2.0 * (w + h);
    let from = from.rem_euclid(1.0);
    // (a run that passes the start is two runs)
    let runs = if from + len > 1.0 { vec![(from * per, per), (0.0, (from + len - 1.0).min(1.0) * per)] } else { vec![(from * per, (from + len) * per)] };
    for (a0, a1) in runs {
        // top, right, bottom, left: each side's stretch of the way round
        let sides = [(0.0, w), (w, w + h), (w + h, 2.0 * w + h), (2.0 * w + h, per)];
        for (i, (s0, s1)) in sides.into_iter().enumerate() {
            let (mut c0, mut c1) = (a0.max(s0) - s0, a1.min(s1) - s0);
            // (a run that ends a hair short of a side's end, by rounding, ends at it)
            if c0 < 0.01 {
                c0 = 0.0;
            }
            if s1 - s0 - c1 < 0.01 {
                c1 = s1 - s0;
            }
            if c1 - c0 < 0.01 {
                continue;
            }
            // (a side drawn to its end takes its corner with it)
            let ext = if a1 >= s1 - 0.01 { bw } else { 0.0 };
            let pre = if a0 <= s0 + 0.01 { bw } else { 0.0 };
            match i {
                0 => fill_rect(pm, l + c0 - pre, t - bw, c1 - c0 + pre + ext, bw, rgb, a),
                1 => fill_rect(pm, l + w, t + c0, bw, c1 - c0, rgb, a),
                2 => fill_rect(pm, l + w - c1 - ext, t + h, c1 - c0 + ext + pre, bw, rgb, a),
                _ => fill_rect(pm, l - bw, t + h - c1, bw, c1 - c0, rgb, a),
            }
        }
    }
}

/// How far round a box (clockwise from its top left corner, 0 to 1) the point of its outline
/// nearest to (x, y) lies.
pub fn box_near(l: f32, t: f32, w: f32, h: f32, x: f32, y: f32) -> f32 {
    let per = 2.0 * (w + h);
    if per <= 0.0 {
        return 0.0;
    }
    let (px, py) = (x.clamp(l, l + w), y.clamp(t, t + h));
    let d = [(py - t).abs(), (l + w - px).abs(), (t + h - py).abs(), (px - l).abs()];
    let side = (0..4).min_by(|a, b| d[*a].total_cmp(&d[*b])).unwrap_or(0);
    let along = match side {
        0 => px - l,
        1 => w + (py - t),
        2 => w + h + (l + w - px),
        _ => 2.0 * w + h + (t + h - py),
    };
    (along / per).clamp(0.0, 0.9999)
}

/// The recording control as a countdown's small shape flows into it, `k` of the way (0 to 1),
/// in the control's own window picture (`lw` by `lh`, as `recpill::render` draws it): the shape
/// opens into the control's, its last red becomes the blinking dot, and the time and the two
/// buttons come in at the end. (Where the window is meanwhile is the system's: it travels from
/// the countdown's place to the control's.)
pub fn pill_morph(buf: &mut [u8], lw: i32, lh: i32, s: f32, k: f32, from: &Handoff) {
    use crate::ui::recpill::{PH, PW};
    let k = c01(k);
    // (the control as it will stand, for the end of the way: drawn once for a size, a scaling
    // and a theme, not anew for every frame of the way)
    thread_local! {
        static END: std::cell::RefCell<Option<((i32, i32, u32, u8), std::rc::Rc<Vec<u8>>)>> = const { std::cell::RefCell::new(None) };
    }
    let key = (lw, lh, s.to_bits(), theme());
    let end = END.with(|e| {
        let mut e = e.borrow_mut();
        match e.as_ref() {
            Some((k, px)) if *k == key && px.len() == buf.len() => px.clone(),
            _ => {
                let mut px = vec![0u8; buf.len()];
                crate::ui::recpill::render(&mut px, lw, lh, s, 0, false, true, false, None);
                let px = std::rc::Rc::new(px);
                *e = Some((key, px.clone()));
                px
            }
        }
    });
    let end: &[u8] = &end;
    buf.fill(0);
    let (cx, cy) = (lw as f32 / 2.0, lh as f32 / 2.0);
    if from.reduced {
        // (less motion: it only fades in where it stands)
        for (d, e) in buf.iter_mut().zip(end) {
            *d = (*e as f32 * k) as u8;
        }
        return;
    }
    let e = eio(k);
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        let (w, h, r) = (mix(from.w, PW, e) * s, mix(from.h, PH, e) * s, mix(from.r, PH / 2.0, e) * s);
        plate(&mut pm, cx, cy, w, h, r, s, 240, 1.0, 1.0);
        // The last red of the countdown travels to where the dot blinks.
        let (dx, dy) = (mix(from.red.0, 20.0 - PW / 2.0, e) * s, mix(from.red.1, 0.0, e) * s);
        let rr = mix(from.red_r, 5.0, e) * s;
        fill_circle(&mut pm, cx + dx, cy + dy, rr + 1.5 * s, RED, (70.0 * (1.0 - k)) as u8);
        fill_circle(&mut pm, cx + dx, cy + dy, rr, RED, 255);
    }
    // (the time and the buttons, over the last part of the way. Not the control's own red dot:
    // the one that travels is the dot, and lands where that one blinks; both showed at once
    // before, two red dots side by side three quarters of the way)
    let a = c01((k - 0.55) / 0.45);
    if a > 0.0 && k < 1.0 {
        let ka = (a * 256.0) as u32;
        let (dot_x, dot_r) = (cx + (20.0 - PW / 2.0) * s, 9.0 * s);
        for (i, (d, e)) in buf.chunks_exact_mut(4).zip(end.chunks_exact(4)).enumerate() {
            let (x, y) = ((i as i32 % lw) as f32 + 0.5, (i as i32 / lw) as f32 + 0.5);
            if (x - dot_x).abs() <= dot_r && (y - cy).abs() <= dot_r {
                continue;
            }
            for c in 0..4 {
                d[c] = ((d[c] as u32 * (256 - ka) + e[c] as u32 * ka) >> 8) as u8;
            }
        }
    } else if k >= 1.0 {
        // (arrived: the control itself)
        buf.copy_from_slice(end);
    }
}

/// The recording control as it leaves once the file is written: it shrinks a little into its
/// own middle and fades, as the note that follows comes in. `k` 0 to 1; with less motion it
/// only fades.
pub fn pill_leave(buf: &mut [u8], lw: i32, lh: i32, s: f32, k: f32, reduced: bool) -> u8 {
    use crate::ui::recpill::{PH, PW};
    let k = c01(k);
    if !reduced {
        buf.fill(0);
        if let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) {
            let e = eio(k);
            let (w, h) = (mix(PW, PH, e) * s, mix(PH, PH * 0.6, e) * s);
            plate(&mut pm, lw as f32 / 2.0, lh as f32 / 2.0, w, h, h / 2.0, s, 240, 1.0, 1.0);
        }
    }
    ((1.0 - eo(k)) * 255.0) as u8
}

impl Count {
    fn bar(&self) -> bool {
        matches!(self.menu, Menu::Bar { .. })
    }

    /// The small shape's size and rounding in units of the menu's own scale. The edge line's
    /// tab is never smaller than at the screen's scaling, whatever the menu's size: it carries
    /// a number that must be read (at 60 % its two digits no longer fitted it).
    fn tgt(&self) -> (f32, f32, f32) {
        let (w, h, r) = target(self.style, self.bar());
        let k = if self.style == Style::Edge { (self.scale / self.sc).max(1.0) } else { 1.0 };
        (w * k, h * k, r * k)
    }

    fn hub(&self) -> f32 {
        match &self.menu {
            Menu::Ring { hub, .. } => *hub,
            _ => 42.0,
        }
    }

    fn ms(&self) -> f32 {
        crate::ui::anim::since(self.since).as_secs_f32() * 1000.0
    }

    fn total(&self) -> f32 {
        self.secs as f32 * 1000.0
    }

    /// Whether the countdown ends in a recording (it then flows into the recording control
    /// instead of vanishing before a shot).
    pub fn records(&self) -> bool {
        matches!(self.src, Btn::Record | Btn::Gif)
    }

    /// How long the menu takes to grow back (ms).
    fn back_len(&self) -> f32 {
        match (self.phase, self.reduced, self.style) {
            (Phase::Back, true, _) => 200.0,
            (Phase::Back, _, Style::Edge) => 680.0,
            (Phase::Back, _, Style::Bang) => 700.0,
            (Phase::Back, _, _) => 580.0,
            (_, true, _) => 230.0,
            (_, _, Style::Edge) => 580.0,
            _ => 440.0,
        }
    }

    /// This frame's numbers.
    pub fn vals(&self) -> Vals {
        self.vals_at(self.ms())
    }

    pub fn vals_at(&self, t: f32) -> Vals {
        let (total, rm) = (self.total(), self.reduced);
        let (edge, bang) = (self.style == Style::Edge, self.style == Style::Bang);
        let mut v = Vals { p: 0.0, g: 0.0, dim: 1.0, vis: 1.0, rem: 0.0, arc_in: 1.0, rip: -1.0, rip2: -1.0, chk: 0.0, num: 0.0, t, total };
        match self.phase {
            Phase::Go => {
                if rm {
                    v.p = if t < 110.0 { 0.0 } else { 1.0 };
                    v.g = v.p;
                    v.vis = if t < 110.0 { 1.0 - t / 110.0 } else { c01((t - 110.0) / 110.0) };
                } else {
                    v.p = c01(t / if bang { 340.0 } else { 420.0 });
                    v.g = eio(c01((t - 260.0) / 480.0));
                }
                v.dim = 1.0 - eo(c01(t / 300.0));
                v.rem = c01(1.0 - t / total);
                v.arc_in = eo(c01(t / 460.0));
                v.num = 1.0;
                // (a capture: gone 160 ms before the shot. A recording: it stays, and flows
                // into the recording control at zero)
                if !self.records() {
                    v.vis *= 1.0 - c01((t - (total - 300.0)) / 140.0);
                    if !rm && t > total - 300.0 {
                        v.rip = c01((t - (total - 300.0)) / 300.0);
                    }
                }
            }
            Phase::Back => {
                v.dim = eo(c01(t / 200.0));
                if rm {
                    v.vis = c01((t - 60.0) / 120.0);
                } else {
                    // (Big bang is there at once, in its flash)
                    v.vis = if bang { c01(0.3 + t / 40.0) } else { c01(t / 100.0) };
                    v.g = 1.0 - eio(c01((t - 60.0) / 460.0));
                    v.p = 1.0 - c01((t - if edge { 240.0 } else if bang { 60.0 } else { 140.0 }) / if bang { 540.0 } else { 420.0 });
                    v.chk = if bang { 0.0 } else { c01(t / 100.0) * (1.0 - c01((t - 220.0) / 160.0)) };
                    if bang {
                        v.rip2 = c01((t - 20.0) / 560.0);
                    }
                }
            }
            Phase::Cancel => {
                if rm {
                    let k = t < 110.0;
                    v.p = if k { self.p0 } else { 0.0 };
                    v.g = if k { self.g0 } else { 0.0 };
                    v.vis = if k { 1.0 - t / 110.0 } else { c01((t - 110.0) / 110.0) };
                } else {
                    v.g = self.g0 * (1.0 - eio(c01(t / 420.0)));
                    v.p = self.p0 * (1.0 - c01((t - if edge { 140.0 } else { 0.0 }) / 420.0));
                }
                v.dim = mix(self.dim0, 1.0, eo(c01(t / 220.0)));
                v.rem = self.rem0 * (1.0 - eo(c01(t / 160.0)));
                v.num = 1.0 - c01(t / 120.0);
            }
        }
        if !edge {
            // (no gliding: the countdown stays where the menu is)
            v.g = 0.0;
        }
        v
    }

    /// How far the menu has shrunk into its shape, eased: Big bang implodes, and bursts back
    /// with an overshoot.
    fn shrink(&self, p: f32) -> f32 {
        if self.style != Style::Bang {
            eio(p)
        } else if self.phase == Phase::Go && self.bar() && !self.reduced {
            // (the long toolbar gathers into the core: still while the real one is under it,
            // then its ends ease inward and it comes to rest; a ring falls in, faster and
            // faster, but a bar that long arrived all at once)
            eio(c01((p - 0.3) / 0.7).powf(1.2))
        } else if self.phase == Phase::Go {
            p * p * p
        } else if self.phase == Phase::Back && !self.reduced {
            1.0 - burst(1.0 - p)
        } else {
            1.0 - back_out(1.0 - p)
        }
    }

    /// Whether Big bang's release plays now: the flash, the shock line and the sparks as the
    /// menu bursts back over the new picture. Never with less motion asked for.
    fn release(&self) -> bool {
        self.style == Style::Bang && self.phase == Phase::Back && !self.reduced
    }

    /// How much of the menu in the countdown's own picture shows, 0 to 1. The countdown draws
    /// the menu plainly (no frosted glass over a live screen), so it takes over from the real
    /// menu in the overlay's picture, and hands back to it, by a short cross-fade (`HAND` ms)
    /// instead of at one frame: the real menu is still there under it for the first moment,
    /// and there again for the last (`real_menu`).
    fn hand(&self, t: f32) -> f32 {
        if self.reduced {
            return 1.0;
        }
        match self.phase {
            Phase::Go => c01(t / HAND),
            _ => 1.0 - c01((t - (self.back_len() - HAND)) / HAND),
        }
    }

    /// Whether the overlay's own picture shows the real menu at `t` ms of the phase.
    fn real_menu(&self, t: f32) -> bool {
        !self.reduced
            && match self.phase {
                Phase::Go => t < HAND,
                _ => t >= self.back_len() - HAND,
            }
    }

    /// How solid the menu's glass is in the countdown's picture (of 255): the real menu's at
    /// the moment it takes over, then nearly solid, as the small shape is.
    fn solid(&self, t: f32) -> f32 {
        match self.phase {
            Phase::Go => mix(168.0, 236.0, c01(t / 140.0)),
            _ => 236.0,
        }
    }

    /// The menu's middle (pixels of the overlay).
    fn home(&self) -> (f32, f32) {
        match &self.menu {
            Menu::Ring { cx, cy, .. } => (*cx, *cy),
            Menu::Bar { rect, .. } => ((rect.l + rect.r) as f32 / 2.0, (rect.t + rect.b) as f32 / 2.0),
        }
    }

    /// The shape now: its middle (pixels of the overlay), width, height and rounding (pixels),
    /// and how far the menu has shrunk (eased).
    fn shape(&self, v: &Vals) -> (f32, f32, f32, f32, f32, f32) {
        let sc = self.sc;
        let (tw, th, tr) = self.tgt();
        let e = self.shrink(v.p);
        let (hx, hy) = self.home();
        let (cx, cy) = (mix(hx, self.q.0, v.g), mix(hy, self.q.1, v.g));
        match &self.menu {
            Menu::Ring { hub, a1, ra1, .. } => {
                let a1n = mix(*a1, *ra1, eio(c01(v.t / 300.0)));
                let a1 = if self.phase == Phase::Go { a1n } else { *ra1 };
                let rsm = tw / 2.0;
                let rout = mix(a1, rsm, e);
                let os = (rout / a1).max(1.0);
                let hub_r = hub.min(rout) * os;
                let hp = ((hub - hub_r) / (hub - rsm)).clamp(-0.5, 1.0);
                (cx, cy, mix(2.0 * hub, tw, hp) * sc, mix(2.0 * hub, th, hp) * sc, mix(*hub, tr, hp) * sc, e)
            }
            Menu::Bar { rect, .. } => (cx, cy, mix(rect.w() as f32, tw * sc, e), mix(rect.h() as f32, th * sc, e), mix(BAR_R, tr, e) * sc, e),
        }
    }

    /// The cut-out the area's outline makes round the shape: the shape (with all that Big bang
    /// strains outward to) and `NOTCH` round it, as its middle, width, height and rounding in
    /// the overlay's pixels.
    fn notch(&self, v: &Vals) -> (f32, f32, f32, f32, f32) {
        let (cx, cy, w, h, r, _) = self.shape(v);
        let mut d = NOTCH * self.scale;
        if self.style == Style::Bang {
            d += (bang_vals(0.0, 1.0, false, self.bar(), self.hub()).max + 1.5) * self.sc * c01((v.p - 0.5) / 0.5);
        }
        (cx, cy, w + 2.0 * d, h + 2.0 * d, (r + d).min(w / 2.0 + d).min(h / 2.0 + d))
    }

    /// Whether the menu is still on its way into the shape or out of it (the larger picture).
    fn morphing(&self, v: &Vals) -> bool {
        self.phase != Phase::Go || v.p < 1.0 || (self.style == Style::Edge && v.g < 1.0)
    }
}

impl Overlay {
    /// The seconds of `src` were chosen: the countdown begins (asked for by `Action::Count`,
    /// which `gate` lets through). False when there is nothing to count for.
    pub(super) fn count_begin(&mut self) -> bool {
        let Some((src, secs)) = self.count_ask.take() else { return false };
        let Some(sel) = self.sel else { return false };
        if !DELAYS || self.count.is_some() {
            return false;
        }
        self.count_use(src);
        let sc = self.ui();
        let style = style();
        let menu = if let Some(r) = self.ring.as_mut().filter(|r| r.closing_is_none()) {
            let (one, hub, b0, b1, a0, a1, ra0, ra1, sa, sb) = r.count_geo();
            let acts = r.acts.iter().enumerate().map(|(i, b)| (*b, r.act_angle(i))).collect();
            let tools = if one { Tool::ALL.iter().enumerate().map(|(k, t)| (t.var(self.vars[t.idx()]).0, r.tool_angle(k))).collect() } else { Vec::new() };
            let m = Menu::Ring { cx: r.cx as f32, cy: r.cy as f32, one, hub, b0, b1, a0, a1, ra0, ra1, acts, tools, sa, sb };
            // (the seconds are chosen: they go, and the ring stands as it rests when it is back)
            r.count_rest();
            m
        } else if let Some(bar) = self.layout_target() {
            Menu::Bar { rect: bar.rect, items: bar.items, seps: bar.seps, vertical: bar.vertical }
        } else {
            return false;
        };
        self.palette = false;
        self.row_cmd = None;
        self.cmd_sticky = false;
        self.cmd_dwell = None;
        self.row_open = Glide::at(0.0);
        self.menu = None;
        let bar = matches!(menu, Menu::Bar { .. });
        // Edge line: the tab stands just outside the corner furthest from the pointer, on the
        // screen; the line starts at that corner.
        let (tw, th, _) = target(Style::Edge, bar);
        // (the tab is no smaller than at the screen's own scaling: `Count::tgt`)
        let tk = sc.max(self.scale);
        let (tw, th, gap) = (tw * tk, th * tk, 6.0 * tk);
        let m = self.monitor_of(sel);
        let (mx, my) = (self.mouse.0 as f32, self.mouse.1 as f32);
        let mut best: Option<(f32, usize, (f32, f32))> = None;
        for (k, (right, low)) in [(false, false), (true, false), (true, true), (false, true)].into_iter().enumerate() {
            let (px, py) = (if right { sel.r } else { sel.l } as f32, if low { sel.b } else { sel.t } as f32);
            let x = if right { sel.r as f32 - tw / 2.0 } else { sel.l as f32 + tw / 2.0 };
            let mut y = if low { sel.b as f32 + gap + th / 2.0 } else { sel.t as f32 - gap - th / 2.0 };
            // (no room outside on this screen: just inside the corner)
            if y - th / 2.0 < m.t as f32 + 2.0 || y + th / 2.0 > m.b as f32 - 2.0 {
                y = if low { sel.b as f32 - gap - th / 2.0 } else { sel.t as f32 + gap + th / 2.0 };
            }
            // (all of the tab, and the room round it that takes the click, on its screen: a
            // strip a few pixels wide at the screen's edge had half its tab, or all its
            // number, beyond the edge)
            let e = 8.0 * tk;
            let x = x.min(m.r as f32 - tw / 2.0 - e).max(m.l as f32 + tw / 2.0 + e);
            let y = y.min(m.b as f32 - th / 2.0 - e).max(m.t as f32 + th / 2.0 + e);
            // (the corner furthest from the pointer; of two as far, the one whose tab moved least)
            let d = (px - mx).hypot(py - my) - (x - px).abs().min(tw) * 0.01;
            if best.map(|b| d > b.0).unwrap_or(true) {
                best = Some((d, k, (x, y)));
            }
        }
        let (_, corner, q) = best.unwrap_or((0.0, 0, (sel.l as f32, sel.t as f32)));
        self.count = Some(Count {
            src,
            secs,
            style,
            phase: Phase::Go,
            since: crate::ui::anim::now(),
            menu,
            sc,
            scale: self.scale,
            q,
            corner,
            flashed: false,
            menu_real: true,
            hover: false,
            hov: Glide::at(0.0),
            p0: 1.0,
            g0: 1.0,
            rem0: 0.0,
            dim0: 0.0,
            reduced: crate::ui::anim::reduced() || !self.animate,
            heard: secs,
        });
        crate::sound::play(if secs <= 1 { crate::sound::Sound::LastTick } else { crate::sound::Sound::Tick });
        self.inval = Some(self.bounds());
        true
    }

    /// For the tests and the pictures: starts a countdown of `secs` for `src` as a click on
    /// its chip does.
    pub fn count_start(&mut self, src: Btn, secs: u8) -> bool {
        self.count_ask = Some((src, secs));
        self.count_begin()
    }

    /// For the tests: the countdown's phase began `ms` ago.
    #[cfg(test)]
    pub fn count_age(&mut self, ms: f32) {
        if let Some(c) = self.count.as_mut() {
            c.since = crate::ui::anim::now().checked_sub(std::time::Duration::from_secs_f32(ms / 1000.0)).unwrap_or(c.since);
        }
    }

    /// Whether the screen is live now: the overlay's window lets the mouse through and holds
    /// no keyboard, and only `count_hot` takes a click.
    pub fn count_live(&self) -> bool {
        self.count.as_ref().map(|c| c.phase == Phase::Go).unwrap_or(false)
    }

    /// How much of the overlay's own picture (the frozen screen, its dimming, the frame, the
    /// marks) shows, 0 to 1: its window is that solid. 1 when nothing counts.
    pub fn count_veil(&self) -> f32 {
        self.count.as_ref().map(|c| c.vals().dim).unwrap_or(1.0)
    }

    /// Whether the overlay's own picture shows the menu now: always but while a countdown's
    /// picture has it (`Count::real_menu`).
    pub fn menu_shows(&self) -> bool {
        self.count.as_ref().map(|c| c.real_menu(c.ms())).unwrap_or(true)
    }

    /// How much of the white flash lies over the area now (0 to 1 of white): the picture was
    /// just taken again at the end of a countdown.
    pub fn count_flash(&self) -> f32 {
        match self.count.as_ref() {
            Some(c) if c.phase == Phase::Back => FLASH * (1.0 - c01(c.ms() / if c.reduced { FLASH_MS / 2.0 } else { FLASH_MS })),
            _ => 0.0,
        }
    }

    /// One step of the countdown; the system's window asks every frame and does what it says.
    pub fn count_tick(&mut self) -> Step {
        // (the overlay's own picture changes while the flash fades, and when the real menu
        // comes or goes under the countdown's)
        let (flash, shows) = (self.count_flash() > 0.0, self.menu_shows());
        if let Some(c) = self.count.as_mut() {
            if flash || c.flashed || c.menu_real != shows {
                (c.flashed, c.menu_real) = (flash, shows);
                self.inval = Some(self.bounds());
            }
        }
        let Some(c) = self.count.as_mut() else { return Step::Idle };
        let t = c.ms();
        match c.phase {
            Phase::Go if t >= c.total() => match c.src {
                Btn::Record => Step::Start(Action::Record),
                Btn::Gif => Step::Start(Action::Gif),
                _ => Step::Shoot,
            },
            Phase::Go => {
                // (each new number is heard as it comes, the last a little brighter)
                let n = (((c.total() - t) / 1000.0).ceil() as u8).clamp(1, c.secs.max(1));
                if n != c.heard {
                    c.heard = n;
                    crate::sound::play(if n == 1 { crate::sound::Sound::LastTick } else { crate::sound::Sound::Tick });
                }
                Step::Run
            }
            _ if t >= c.back_len() => {
                self.count = None;
                self.mouse_back();
                Step::Done
            }
            _ => Step::Run,
        }
    }

    /// The menu is back: what the pointer means on it is worked out afresh.
    fn mouse_back(&mut self) {
        if self.ring_live() {
            let (x, y) = self.mouse;
            self.ring_moved(x, y);
        }
        self.inval = Some(self.bounds());
        self.refresh();
    }

    /// The screen was taken again at zero: the same area is on the new picture, with the marks
    /// drawn before, and the menu grows back. False when there is no picture or it is not the
    /// overlay's (a screen came, went or moved meanwhile): then nothing is replaced. The old
    /// picture, the area and the marks stay, and the menu grows back over them as after a
    /// cancel; the system says so (`RETAKE_FAILED`).
    pub fn count_shot(&mut self, shot: Option<Shot>) -> bool {
        self.count_shot_with(shot, None)
    }

    /// The same, with the windows as the system finds them on the new picture, when it has
    /// looked again (`retake_with`).
    pub fn count_shot_with(&mut self, shot: Option<Shot>, wins: Option<(Vec<R>, Vec<(R, f32)>)>) -> bool {
        if !shot.map(|s| self.retake_with(s, wins)).unwrap_or(false) {
            if let Some(c) = self.count.as_mut() {
                // (from the small shape, with nothing of the frozen picture showing yet)
                let v = c.vals();
                (c.p0, c.g0, c.rem0, c.dim0) = (1.0, v.g, 0.0, v.dim);
                c.phase = Phase::Cancel;
                c.since = crate::ui::anim::now();
                c.hover = false;
                c.hov = Glide::at(0.0);
            }
            self.inval = Some(self.bounds());
            return false;
        }
        if let Some(c) = self.count.as_mut() {
            c.phase = Phase::Back;
            c.since = crate::ui::anim::now();
            c.hover = false;
            c.hov = Glide::at(0.0);
        }
        true
    }

    /// A new picture of the screen under the same area and the same marks ("now" under Delay
    /// capture, and the end of a countdown).
    /// It must be a picture of the same screens: the same size, at the same place of the
    /// desktop (the area and the marks are places on it). Else nothing changes.
    /// The windows that were on the old picture are not known to be on the new one: the area
    /// is no longer a picked window's (`retake_with` when the system has looked again).
    #[cfg_attr(not(test), allow(dead_code))] // (each system now looks again: `retake_with`)
    pub fn retake(&mut self, shot: Shot) -> bool {
        self.retake_with(shot, None)
    }

    /// The same, with the windows as they are on the new picture (front to back, and how
    /// round each one's corners are), when the system has looked: the area stays a picked
    /// window's (`win_shadow`: its shadow and its round corners in what goes out) only if that
    /// window is still exactly there, with nothing in front of its middle. A window that was
    /// moved or closed meanwhile left its old shape on the new picture's square pixels. The
    /// area and the marks stay either way; when the picture is not taken, nothing changes.
    pub fn retake_with(&mut self, shot: Shot, wins: Option<(Vec<R>, Vec<(R, f32)>)>) -> bool {
        if shot.w != self.shot.w || shot.h != self.shot.h || shot.px.len() != self.shot.px.len() || shot.x != self.shot.x || shot.y != self.shot.y {
            return false;
        }
        self.shot = shot;
        match wins {
            Some((wins, round)) => {
                (self.wins, self.win_round) = (wins, round);
                if let Some(w) = self.win_pick {
                    if self.win_at((w.l + w.r) / 2, (w.t + w.b) / 2) != Some(w) {
                        self.win_pick = None;
                    }
                }
            }
            None => self.win_pick = None,
        }
        *self.back_kept.borrow_mut() = None;
        // (what was read or blurred from the old picture's glass is of the old picture)
        self.drop_words();
        *self.bar_under.borrow_mut() = None;
        if let Some(r) = self.ring.as_ref() {
            r.forget_glass();
        }
        self.warned = None;
        self.inval = Some(self.bounds());
        true
    }

    /// The pointer is at (x, y), in the overlay's pixels (asked for every frame while the
    /// screen is live: the countdown's window gets no moves of its own while clicks pass).
    pub fn count_point(&mut self, x: i32, y: i32) {
        let on = self.count_hot().map(|r| r.has(x, y)).unwrap_or(false);
        let anim = self.animate;
        if let Some(c) = self.count.as_mut() {
            if c.hover != on {
                c.hover = on;
                c.hov.go(if on { 1.0 } else { 0.0 }, 0.11, anim && !c.reduced);
            }
        }
    }

    /// A click at (x, y): on the countdown it cancels, and the menu grows back over the old
    /// picture. True when it did.
    pub fn count_click(&mut self, x: i32, y: i32) -> bool {
        if !self.count_hot().map(|r| r.has(x, y)).unwrap_or(false) {
            return false;
        }
        self.count_cancel()
    }

    pub fn count_cancel(&mut self) -> bool {
        let Some(c) = self.count.as_mut().filter(|c| c.phase == Phase::Go) else { return false };
        let v = c.vals();
        (c.p0, c.g0, c.rem0, c.dim0) = (v.p, v.g, v.rem * v.arc_in, v.dim);
        c.phase = Phase::Cancel;
        c.since = crate::ui::anim::now();
        c.hover = false;
        c.hov = Glide::at(0.0);
        self.inval = Some(self.bounds());
        true
    }

    /// Where a click cancels: the countdown's shape and 6 units round it. None while nothing
    /// counts, and once it has all but vanished before the shot.
    pub fn count_hot(&self) -> Option<R> {
        let c = self.count.as_ref().filter(|c| c.phase == Phase::Go)?;
        let v = c.vals();
        if v.vis <= 0.5 {
            return None;
        }
        let (cx, cy, w, h, _, _) = c.shape(&v);
        let m = 6.0 * c.sc;
        Some(R { l: (cx - w / 2.0 - m).floor() as i32, t: (cy - h / 2.0 - m).floor() as i32, r: (cx + w / 2.0 + m).ceil() as i32, b: (cy + h / 2.0 + m).ceil() as i32 })
    }

    /// The picture of the countdown's shape (and of the menu while it shrinks into it or grows
    /// back): where it lies now, in the overlay's pixels. It changes size twice at most: large
    /// while the menu moves, small while it only counts.
    pub fn count_pane(&self) -> Option<R> {
        let c = self.count.as_ref()?;
        let v = c.vals();
        let sc = c.sc;
        let (hx, hy) = c.home();
        let (cx, cy) = (mix(hx, c.q.0, v.g), mix(hy, c.q.1, v.g));
        let (half_w, half_h) = if c.morphing(&v) {
            // (Big bang's release: room for the shock line, which runs out past the menu)
            let (tw, th, _) = c.tgt();
            // (and for the sparks, the fastest of which fly a fifth further)
            let wave = if c.release() { WAVE * 1.25 } else { 0.0 };
            match &c.menu {
                Menu::Ring { a1, ra1, .. } => {
                    let h = (a1 * 1.12 + 26.0).max(if wave > 0.0 { ra1 * 0.5 + tw / 2.0 + wave } else { 0.0 }) * sc;
                    (h, h)
                }
                Menu::Bar { rect, .. } => ((rect.w() as f32 / 2.0 + 44.0 * sc).max((tw / 2.0 + wave) * sc), (rect.h() as f32 / 2.0 + 44.0 * sc).max(if wave > 0.0 { (th / 2.0 + wave) * sc } else { 0.0 })),
            }
        } else {
            let (tw, th, _) = c.tgt();
            ((tw / 2.0 + 36.0) * sc, (th / 2.0 + 36.0) * sc)
        };
        let (hw, hh) = (half_w.ceil() as i32, half_h.ceil() as i32);
        let (x, y) = (cx.round() as i32, cy.round() as i32);
        Some(R { l: x - hw, t: y - hh, r: x + hw, b: y + hh })
    }

    /// The four thin pictures along the area's edges (top, bottom, left, right), in the
    /// overlay's pixels: its outline while the screen is live, and the line that drains
    /// (`Style::Edge`). The mouse goes through all of them.
    pub fn count_strips(&self) -> Option<[R; 4]> {
        let c = self.count.as_ref()?;
        let s = self.sel?;
        let th = (8.0 * c.scale).ceil() as i32;
        Some([
            R { l: s.l - th, t: s.t - th, r: s.r + th, b: s.t + th },
            R { l: s.l - th, t: s.b - th, r: s.r + th, b: s.b + th },
            R { l: s.l - th, t: s.t + th, r: s.l + th, b: s.b - th },
            R { l: s.r - th, t: s.t + th, r: s.r + th, b: s.b - th },
        ])
    }

    /// The cut-out of the area's outline round the countdown's shape, in the overlay's pixels
    /// (its middle, width, height, rounding): None while nothing counts on a live screen.
    pub fn count_notch(&self) -> Option<(f32, f32, f32, f32, f32)> {
        let c = self.count.as_ref().filter(|c| c.phase != Phase::Back)?;
        Some(c.notch(&c.vals()))
    }

    /// Draws strip `i` of `count_strips` into `buf` (premultiplied BGRA, the strip's size).
    pub fn count_paint_strip(&self, i: usize, buf: &mut [u8]) {
        buf.fill(0);
        let Some(strips) = self.count_strips() else { return };
        let r = strips[i.min(3)];
        if r.w() <= 0 || r.h() <= 0 || buf.len() < (r.w() * r.h() * 4) as usize {
            return;
        }
        self.count_strip_lines(i, buf);
        // Where the shape stands on the outline, the outline is not drawn through it: it goes
        // round it (`count_paint` draws that part, in the shape's own picture).
        let Some(n) = self.count_notch() else { return };
        let (x0, x1) = (((n.0 - n.2 / 2.0).floor() as i32 - r.l).clamp(0, r.w()), ((n.0 + n.2 / 2.0).ceil() as i32 - r.l).clamp(0, r.w()));
        let (y0, y1) = (((n.1 - n.3 / 2.0).floor() as i32 - r.t).clamp(0, r.h()), ((n.1 + n.3 / 2.0).ceil() as i32 - r.t).clamp(0, r.h()));
        for y in y0..y1 {
            for x in x0..x1 {
                if in_round((r.l + x) as f32 + 0.5, (r.t + y) as f32 + 0.5, n) {
                    let k = ((y * r.w() + x) * 4) as usize;
                    buf[k..k + 4].fill(0);
                }
            }
        }
    }

    /// The lines of strip `i`, whole.
    fn count_strip_lines(&self, i: usize, buf: &mut [u8]) {
        let (Some(c), Some(s), Some(strips)) = (self.count.as_ref(), self.sel, self.count_strips()) else { return };
        let r = strips[i.min(3)];
        let Some(mut pm) = PixmapMut::from_bytes(buf, r.w() as u32, r.h() as u32) else { return };
        let v = c.vals();
        let live = (1.0 - v.dim) * v.vis;
        let (l, t, w, h) = ((s.l - r.l) as f32, (s.t - r.t) as f32, s.w() as f32, s.h() as f32);
        let one = c.scale.round().max(1.0);
        if c.style != Style::Edge {
            // (a quiet outline, so that the area is still seen on the live screen)
            box_run(&mut pm, l, t, w, h, one, ACCENT, (255.0 * 0.55 * live) as u8, 0.0, 1.0);
            return;
        }
        let counting = c.phase != Phase::Back;
        if !counting {
            return;
        }
        box_run(&mut pm, l, t, w, h, one, RED, (255.0 * 0.28 * live) as u8, 0.0, 1.0);
        let shown = v.rem * v.arc_in;
        if shown > 0.0005 {
            // (it starts at the tab's corner and drains from there, clockwise)
            let per = 2.0 * (w + h);
            let start = [0.0, w, w + h, 2.0 * w + h][c.corner.min(3)] / per.max(1.0);
            let from = start + (1.0 - v.rem);
            let wd = (1.5 * c.scale).round().max(1.0);
            box_run(&mut pm, l - 1.5 * c.scale, t - 1.5 * c.scale, w + 3.0 * c.scale, h + 3.0 * c.scale, wd + 3.0 * c.scale - 1.5 * c.scale, RED, (255.0 * 0.22 * v.vis) as u8, from, shown);
            box_run(&mut pm, l, t, w, h, wd, RED, (255.0 * v.vis) as u8, from, shown);
        }
    }

    /// What a recording that follows the countdown starts from: the small shape as it stands
    /// at zero (`Handoff`), with (ox, oy) the overlay's place on the screen.
    pub fn count_handoff(&self) -> Option<Handoff> {
        let c = self.count.as_ref()?;
        let mut v = c.vals();
        (v.p, v.g) = (1.0, if c.style == Style::Edge { 1.0 } else { 0.0 });
        let (cx, cy, w, h, r, _) = c.shape(&v);
        let sc = c.sc;
        let (w, h, r) = (w / sc, h / sc, r / sc);
        // (the last red: where the line ran out, or the core itself)
        let (red, red_r) = match c.style {
            Style::Bang => ((0.0, 0.0), 8.0),
            Style::Follow if c.bar() => ((r - w / 2.0, -h / 2.0), 1.5),
            Style::Follow => ((0.0, -h / 2.0), 1.5),
            Style::Edge => ((0.0, 0.0), 1.5),
        };
        Some(Handoff { x: self.shot.x + cx.round() as i32, y: self.shot.y + cy.round() as i32, w, h, r, scale: sc, red, red_r, reduced: c.reduced })
    }

    /// Draws the countdown into `buf` (premultiplied BGRA, the size of `count_pane`).
    pub fn count_paint(&self, buf: &mut [u8]) {
        buf.fill(0);
        let (Some(c), Some(pane)) = (self.count.as_ref(), self.count_pane()) else { return };
        if pane.w() <= 0 || pane.h() <= 0 || buf.len() < (pane.w() * pane.h() * 4) as usize {
            return;
        }
        let Some(mut pm) = PixmapMut::from_bytes(buf, pane.w() as u32, pane.h() as u32) else { return };
        let pm = &mut pm;
        let mut v = c.vals();
        // (the real menu is under it for a moment at each end: it fades in over it, and out)
        v.vis *= c.hand(v.t);
        if v.vis <= 0.004 {
            return;
        }
        let sc = c.sc;
        let (ox, oy) = (pane.l as f32, pane.t as f32);
        let (edge, bar, bang) = (c.style == Style::Edge, c.bar(), c.style == Style::Bang);
        let (sx, sy, w, h, r, e) = c.shape(&v);
        // Big bang: the core itself swells with every beat, plate and all. (With less motion
        // asked for it stands still: only the number changes.)
        let strains = bang && c.phase == Phase::Go && !c.reduced;
        let kick = bang.then(|| bang_vals(v.t, v.total, strains, bar, c.hub()));
        // (before a shot it draws itself in to nothing, as a breath held: the release follows)
        let held = if strains && !c.records() { eio(c01((v.t - (v.total - 300.0)) / 140.0)) } else { 0.0 };
        let (w, h, r) = (w * (1.0 - 0.45 * held), h * (1.0 - 0.45 * held), r * (1.0 - 0.45 * held));
        let (kw, kh, kr) = match &kick {
            Some(b) => (b.bump * if bar { 2.0 } else { 1.0 } * sc, b.bump * if bar { 0.4 } else { 1.0 } * sc, b.bump * if bar { 0.2 } else { 0.5 } * sc),
            None => (0.0, 0.0, 0.0),
        };
        let shake = kick.as_ref().map(|b| b.shake).unwrap_or((0.0, 0.0));
        let (cx, cy) = (sx - ox + shake.0 * sc, sy - oy + shake.1 * sc);
        let hov = c.hov.val();
        let counting = c.phase != Phase::Back;
        // The area's outline where the shape stands on it: it goes round the shape, along the
        // cut-out's edge inside the area (the strips leave the cut-out empty).
        if let (Some(s), true) = (self.sel, counting) {
            let live = (1.0 - v.dim) * v.vis;
            let n = c.notch(&v);
            let one = c.scale.round().max(1.0);
            // (the outline lies just outside the area: its middle line, half a line out)
            let (l, t, r_, b) = (s.l as f32 - one / 2.0, s.t as f32 - one / 2.0, s.r as f32 + one / 2.0, s.b as f32 + one / 2.0);
            let pts = round_points(n.0 - n.2 / 2.0, n.1 - n.3 / 2.0, n.2, n.3, n.4);
            let inside = |p: &(f32, f32)| p.0 >= l && p.0 <= r_ && p.1 >= t && p.1 <= b;
            if live > 0.01 && pts.iter().any(inside) && !pts.iter().all(inside) {
                let mut pb = tiny_skia::PathBuilder::new();
                let mut pen = false;
                // (each stretch of the cut-out's edge inside the area, cut where it leaves it)
                let cut = |a: (f32, f32), z: (f32, f32)| {
                    let (mut lo, mut hi) = (0.0f32, 1.0f32);
                    for _ in 0..12 {
                        let m = (lo + hi) / 2.0;
                        if inside(&(a.0 + (z.0 - a.0) * m, a.1 + (z.1 - a.1) * m)) {
                            lo = m;
                        } else {
                            hi = m;
                        }
                    }
                    (a.0 + (z.0 - a.0) * lo, a.1 + (z.1 - a.1) * lo)
                };
                for w2 in pts.windows(2) {
                    let (a, z) = (w2[0], w2[1]);
                    match (inside(&a), inside(&z)) {
                        (true, true) => {
                            if !pen {
                                pb.move_to(a.0 - ox, a.1 - oy);
                                pen = true;
                            }
                            pb.line_to(z.0 - ox, z.1 - oy);
                        }
                        (true, false) => {
                            if !pen {
                                pb.move_to(a.0 - ox, a.1 - oy);
                            }
                            let q = cut(a, z);
                            pb.line_to(q.0 - ox, q.1 - oy);
                            pen = false;
                        }
                        (false, true) => {
                            let q = cut(z, a);
                            pb.move_to(q.0 - ox, q.1 - oy);
                            pb.line_to(z.0 - ox, z.1 - oy);
                            pen = true;
                        }
                        _ => pen = false,
                    }
                }
                if let Some(path) = pb.finish() {
                    let (rgb, a) = if edge { (RED, 0.28) } else { (ACCENT, 0.55) };
                    stroke_path(pm, &path, one, rgb, a * live);
                }
            }
        }
        // (the plate is nearly solid: over a live screen there is no glass)
        let tint = c.solid(v.t) as u8;
        let vis = v.vis;
        // Where the command's own icon stands in the capsule, and the number beside it.
        let capsule = bar && !edge;
        let mut ix = cx;
        // (the toolbar's core comes only once the bar is all but the capsule: never both whole;
        // an upright one turns from tall to wide on its way, and waits for that too)
        let (tw, th, tr) = c.tgt();
        let (long, upright) = match &c.menu {
            Menu::Ring { ra1, .. } => (*ra1, false),
            Menu::Bar { rect, vertical, .. } => (rect.w().max(rect.h()) as f32 / 2.0 / sc, *vertical),
        };
        let gathers = bang && bar && !c.reduced;
        let kb = if bang {
            (if gathers { c01((e - if upright { 0.93 } else { 0.85 }) / if upright { 0.07 } else { 0.15 }) } else { c01((v.p - 0.75) / 0.25) })
                * vis
                * match c.phase {
                    Phase::Go => 1.0,
                    Phase::Cancel => c01(1.0 - v.t / 150.0),
                    Phase::Back => 0.0,
                }
        } else {
            0.0
        };
        // Big bang, under the menu: what is drawn in to the core as the menu collapses, the
        // glow that grows round the core, and at the release the flash, the shock line and
        // the sparks, which the menu bursts out over.
        let reach = if bar { WAVE } else { WAVE + long * 0.5 };
        if strains && bar && v.p < 1.0 {
            // (the toolbar's two ends leave a few fine lines behind them, by how fast they go)
            let speed = (std::f32::consts::PI * c01((v.p - 0.3) / 0.7)).sin();
            let (end, thick) = if upright { (h / 2.0, w) } else { (w / 2.0, h) };
            for i in 0..8usize {
                let (side, row) = (if i % 2 == 0 { 1.0 } else { -1.0 }, ((i / 2) as f32 - 1.5) / 1.5 * (thick / 2.0 - 6.0 * sc));
                let (near, far) = (end + 3.0 * sc, end + (3.0 + (8.0 + 24.0 * chance(i, 5.0)) * speed) * sc);
                let at = |d: f32| if upright { (cx + row, cy + side * d) } else { (cx + side * d, cy + row) };
                streak(pm, at(far), at(near), sc.max(1.0), RED, speed * 0.3 * vis);
            }
        } else if strains && !bar && v.t > 70.0 && v.t < LAND + 70.0 {
            for i in 0..8usize {
                let q = c01((v.t - 90.0 - 70.0 * chance(i, 5.0)) / 230.0);
                if q <= 0.0 || q >= 1.0 {
                    continue;
                }
                let head = mix(long * 1.08, tw.min(th) / 2.0, q * q) * sc;
                let tail = head + ((std::f32::consts::PI * q).sin() * 20.0 + 2.0) * sc;
                let a = ((i as f32 + 0.15 + 0.7 * chance(i, 1.0)) * 45.0).to_radians();
                let at = |d: f32| (cx + a.cos() * d, cy + a.sin() * d);
                streak(pm, at(tail), at(head), sc.max(1.0), blend(RED, 0xffffff, q * q * 0.7), (std::f32::consts::PI * q).sin() * 0.34 * vis);
            }
        }
        if let (Some(b), true) = (&kick, kb > 0.004) {
            let g = (5.0 + 9.0 * b.heat) * sc;
            let (ww, hh, rr) = (w + kw, h + kh, r + kr);
            for i in 1..=6 {
                let d = g * i as f32 / 6.0;
                fill_rrect(pm, cx - ww / 2.0 - d, cy - hh / 2.0 - d, ww + 2.0 * d, hh + 2.0 * d, rr + d, RED, (255.0 * 0.075 * kb * (0.3 + 0.7 * b.heat) * (1.0 - (i as f32 - 1.0) / 7.0)) as u8);
            }
        }
        if c.release() {
            let t = v.t;
            // (round a ring's core; wider than high, and a little smaller, round the capsule)
            let rad = mix(42.0, if bar { 78.0 } else { 92.0 }, eo(c01(t / 240.0))) * sc;
            bloom(pm, cx, cy, rad * if bar { 1.45 } else { 1.0 }, rad, (1.0 - c01(t / 280.0)).powf(1.4), 0.5 * (1.0 - c01(t / 180.0)));
            // (the shock line, and a fainter one after it)
            for (late, size, strength) in [(0.0, 1.0, 1.0), (110.0, 0.7, if bar { 0.0 } else { 0.4 })] {
                let k = c01((t - 20.0 - late) / 560.0);
                if k <= 0.0 || k >= 1.0 || strength <= 0.0 {
                    continue;
                }
                let d = eo(k) * reach * size * sc;
                let al = (1.0 - k) * 0.95 * strength;
                let (x, y, ww, hh, rr) = (cx - tw * sc / 2.0 - d, cy - th * sc / 2.0 - d, tw * sc + 2.0 * d, th * sc + 2.0 * d, tr * sc + d);
                // (its glow only while it is small and strong: round a large one it was most of
                // a millisecond for nothing that is seen)
                if k < 0.45 && strength >= 1.0 {
                    outline(pm, x, y, ww, hh, rr, mix(8.0, 4.0, k) * sc, RED, al * 0.2 * (1.0 - k / 0.45));
                }
                outline(pm, x, y, ww, hh, rr, (mix(2.4, 1.3, k) * sc).max(1.0), blend(0xffffff, RED, k * 4.0), al);
            }
            // (the sparks: white-hot as they leave, red as they slow and go out)
            let n = 10usize;
            for i in 0..n {
                let (u, speed, life) = (chance(i, 1.0), 0.5 + 0.6 * chance(i, 2.0), 380.0 + 200.0 * chance(i, 3.0));
                let k = c01(t / life);
                if k >= 1.0 {
                    continue;
                }
                let deg = if bar {
                    // (out of the toolbar's long sides: not along it, where it hides them)
                    let fan = 22.0 + 136.0 * ((i % (n / 2)) as f32 + 0.15 + 0.7 * u) / (n / 2) as f32;
                    (if i < n / 2 { -fan } else { fan }) + if upright { 90.0 } else { 0.0 }
                } else {
                    (i as f32 + 0.15 + 0.7 * u) * 360.0 / n as f32
                };
                let a = deg.to_radians();
                let head = (tw.min(th) * 0.5 + (1.0 - (1.0 - k).powi(4)) * reach * 1.1 * speed) * sc;
                let tail = (head - ((1.0 - k) * (1.0 - k) * 15.0 * speed + 1.5) * sc).max(0.0);
                streak(pm, (cx + a.cos() * tail, cy + a.sin() * tail), (cx + a.cos() * head, cy + a.sin() * head), (1.4 * sc * (1.0 - 0.4 * k)).max(1.0), blend(0xffffff, RED, k * 2.2), (1.0 - k).powf(1.2) * 0.9);
            }
        }
        match &c.menu {
            Menu::Ring { one, hub, b0, b1, a0, a1, ra0, ra1, acts, tools, sa, sb, .. } => {
                // The iris: one radius closes, and the bands are held inside it.
                let back = eio(c01(v.t / 300.0));
                let (a0, a1) = if c.phase == Phase::Go { (mix(*a0, *ra0, back), mix(*a1, *ra1, back)) } else { (*ra0, *ra1) };
                let rsm = target(c.style, false).0 / 2.0;
                let rout = mix(a1, rsm, e);
                let os = (rout / a1).max(1.0);
                let rad = |x: f32| x.min(rout) * os;
                let (hub_r, rb0, rb1, ra0n, ra1n) = (rad(*hub), rad(*b0), rad(*b1), rad(a0), rad(a1));
                let twist = if c.reduced { 0.0 } else { 14.0 * e };
                let band = |pm: &mut PixmapMut, r0: f32, r1: f32| {
                    let th = r1 - r0;
                    if th < 0.5 {
                        return;
                    }
                    let k = c01(th / 6.0) * vis;
                    // (one soft ring of shadow under it, gone with the band: more of them were
                    // most of a frame at the larger sizes)
                    stroke_circle(pm, cx, cy + 5.0 * sc, (r0 + r1) / 2.0 * sc, (th + 10.0) * sc, 0x000000, (22.0 * k * c01(th / 20.0)) as u8);
                    if let Some(path) = radial::band_path(cx, cy, r0 * sc, r1 * sc, -90.0, 270.0) {
                        pm.fill_path(&path, &paint(glass_rgb(), (tint as f32 * k) as u8), tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
                    }
                    stroke_circle(pm, cx, cy, r1 * sc - 0.5, 1.0, layer(), (la(38) as f32 * k) as u8);
                    stroke_circle(pm, cx, cy, r0 * sc + 0.5, 1.0, layer(), (la(38) as f32 * k) as u8);
                };
                if hub_r < ra1n - 0.5 {
                    band(pm, ra0n, ra1n);
                    if *one {
                        band(pm, rb0, rb1);
                    }
                    let glyph = |pm: &mut PixmapMut, icon: Icon, deg: f32, r0: f32, r1: f32, base: f32, rgb: u32, turn: bool| {
                        let th = r1 - r0;
                        let k = c01((th - 16.0) / 24.0);
                        let a = (deg - twist).to_radians();
                        let mid = (r0 + r1) / 2.0;
                        let size = 20.0 * sc * (0.55 + 0.45 * k) * base;
                        icon_a(pm, icon, cx + a.cos() * mid * sc, cy + a.sin() * mid * sc, size, rgb, k * vis, if turn { radial::icon_turn(icon, deg - twist) } else { 0.0 });
                    };
                    for (b, deg) in acts {
                        let Some(icon) = cmd_icon(*b) else { continue };
                        let rgb = match b {
                            Btn::Delay | Btn::Record | Btn::Gif => VIDEO,
                            Btn::Close => muted(),
                            Btn::Undo if !self.can_undo() => dimmed(),
                            _ => ink(),
                        };
                        let icon = if *b == Btn::Private && self.private_hidden() { Icon::Eye } else { icon };
                        glyph(pm, icon, *deg, ra0n, ra1n, *sa, rgb, false);
                    }
                    for (icon, deg) in tools {
                        glyph(pm, *icon, *deg, rb0, rb1, *sb, ink(), true);
                    }
                }
                plate(pm, cx, cy, w + kw, h + kh, r + kr, sc, tint.max(175), c01(e), vis);
            }
            Menu::Bar { rect, items, seps, vertical } => {
                // (the release is behind the toolbar, not seen through it: emptied under the
                // plate, row by row and a pixel inside its edge; a fill that clears was most
                // of a frame on a toolbar this long)
                if c.release() && vis > 0.99 {
                    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
                    let rr = r.min(w / 2.0).min(h / 2.0);
                    let (top, left) = (cy - h / 2.0, cx - w / 2.0);
                    let data = pm.data_mut();
                    for y in ((top + 1.0).ceil() as i32).max(0)..((top + h - 1.0).floor() as i32).min(ph) {
                        let dy = (rr - (y as f32 + 0.5 - top).min(top + h - y as f32 - 0.5)).max(0.0);
                        let inset = rr - (rr * rr - dy * dy).max(0.0).sqrt() + 1.0;
                        let (x0, x1) = (((left + inset).ceil() as i32).max(0), ((left + w - inset).floor() as i32).min(pw));
                        if x1 > x0 {
                            data[(y * pw + x0) as usize * 4..(y * pw + x1) as usize * 4].fill(0);
                        }
                    }
                }
                plate(pm, cx, cy, w + kw, h + kh, r + kr, sc, tint, c01(e), vis);
                let (hx, hy) = c.home();
                let (gx, gy) = (sx - hx, sy - hy);
                let others = if gathers { (1.0 - c01((e - 0.3) / 0.45)) * vis } else { (1.0 - c01(v.p / 0.5)) * vis };
                // Big bang: the bar's ends take the icons in as they pass. Each is drawn
                // toward the middle and grows smaller and fainter as its end nears, so that
                // nothing is ever squeezed and nothing stands outside the bar. `room` is how
                // much of one shows, 0 to 1, by how far along the bar it stands from the middle.
                let (pull, half) = (mix(1.0, 0.55, e.max(-0.3)), if *vertical { h } else { w } / 2.0);
                let room = |d: f32| if gathers { c01((half - d.abs() * pull - 5.0 * sc) / (20.0 * sc)) } else { 1.0 };
                for sp in seps {
                    let k = if gathers { pull } else { 1.0 - e };
                    let others = others * room(*sp as f32 - if *vertical { hy } else { hx });
                    if others <= 0.02 {
                        continue;
                    }
                    let a = (la(26) as f32 * others) as u8;
                    if *vertical {
                        let y = hy + (*sp as f32 - hy) * k + gy - oy;
                        fill_rect(pm, cx - w / 2.0 + 11.0 * sc, y, (w - 22.0 * sc).max(0.0), 1.0, layer(), a);
                    } else {
                        let x = hx + (*sp as f32 - hx) * k + gx - ox;
                        fill_rect(pm, x, cy - h / 2.0 + 11.0 * sc, 1.0, (h - 22.0 * sc).max(0.0), layer(), a);
                    }
                }
                let _ = rect;
                // (the six dots the bar is dragged by, at its near end: gone as it shortens)
                let grip = c01(1.0 - e / 0.2) * others;
                if grip > 0.02 {
                    for a in 0..2 {
                        for k in 0..3 {
                            let (along, across) = ((8.0 + a as f32 * 4.5) * sc, (k as f32 - 1.0) * 4.5 * sc);
                            let (px, py) = if *vertical { (cx + across, cy - h / 2.0 + along) } else { (cx - w / 2.0 + along, cy + across) };
                            fill_circle(pm, px, py, 1.3 * sc, layer(), (la(110) as f32 * grip) as u8);
                        }
                    }
                }
                ix = cx - 13.0 * sc * c01(e);
                // (where the command that counts is on its way: the others make room for it)
                let mine = items.iter().find(|(b, _)| *b == c.src && capsule).map(|(_, br)| {
                    let (mx, my) = ((br.l + br.r) as f32 / 2.0, (br.t + br.b) as f32 / 2.0);
                    (mix(mx + gx - ox, cx - 13.0 * sc, c01(e)), mix(my + gy - oy, cy, c01(e)))
                });
                for (b, br) in items {
                    let (mx, my) = ((br.l + br.r) as f32 / 2.0, (br.t + br.b) as f32 / 2.0);
                    let me = *b == c.src;
                    let (icon, rgb, turn) = match b {
                        Btn::Tool(t) => (t.var(self.vars[t.idx()]).0, if *t == self.tool { tool_ink() } else { ink() }, 0.0),
                        Btn::More => continue,
                        _ => match cmd_icon(*b) {
                            Some(i) => (if *b == Btn::Private && self.private_hidden() { Icon::Eye } else { i }, match b {
                                Btn::Delay | Btn::Record | Btn::Gif => VIDEO,
                                Btn::Close => muted(),
                                Btn::Undo if !self.can_undo() => dimmed(),
                                _ => ink(),
                            }, 0.0),
                            None => continue,
                        },
                    };
                    if me && capsule {
                        // (the command that counts: it goes to the capsule's left and stays)
                        let x = mix(mx + gx - ox, cx - 13.0 * sc, c01(e));
                        let y = mix(my + gy - oy, cy, c01(e));
                        ix = x;
                        icon_a(pm, icon, x, y, 20.0 * sc * mix(1.0, 0.85, c01(e)), rgb, (1.0 - hov) * vis, turn);
                    } else if gathers {
                        let shows = room(if *vertical { my - hy } else { mx - hx });
                        let (kx, ky) = if *vertical { (1.0 - c01(e), pull) } else { (pull, 1.0 - c01(e)) };
                        let (px, py) = (hx + (mx - hx) * kx + gx - ox, hy + (my - hy) * ky + gy - oy);
                        let clear = mine.map(|m| c01(((px - m.0).hypot(py - m.1) - 12.0 * sc) / (10.0 * sc)).max(c01(1.0 - e / 0.08))).unwrap_or(1.0);
                        icon_a(pm, icon, px, py, 20.0 * sc * mix(0.6, 1.0, shows), rgb, others * shows * clear, turn);
                    } else {
                        let k = 1.0 - e;
                        icon_a(pm, icon, hx + (mx - hx) * k + gx - ox, hy + (my - hy) * k + gy - oy, 20.0 * sc, rgb, others, turn);
                    }
                }
            }
        }
        // Big bang: the squeezed lines, the frame they cannot pass, the red in the core.
        let (mut w, mut h, mut r) = (w, h, r);
        if let Some(b) = kick {
            let (w0, h0) = (w, h);
            w += kw;
            h += kh;
            r += kr;
            if kb > 0.004 {
                let (x, y) = (cx - w / 2.0, cy - h / 2.0);
                // (the core itself: dark in its middle, red towards its rim and glowing inward
                // from it, hotter with every kick: the mockup's glow is nothing in the inner
                // third rising to 36 % at the rim, under an inner shadow of ten units)
                let heat = kb * (0.5 + 0.5 * b.heat);
                if let Some(path) = rrect(x, y, w, h, r) {
                    let stops = vec![tiny_skia::GradientStop::new(0.3, col(RED, 0)), tiny_skia::GradientStop::new(1.0, col(RED, (255.0 * 0.36 * heat) as u8))];
                    let half = (w.min(h) / 2.0).max(1.0);
                    // (closest side: round for the ring's core, stretched along the capsule)
                    let ts = tiny_skia::Transform::from_scale(w / 2.0 / half, h / 2.0 / half).post_translate(cx, cy);
                    if let Some(sh) = tiny_skia::RadialGradient::new(tiny_skia::Point::from_xy(0.0, 0.0), tiny_skia::Point::from_xy(0.0, 0.0), half, stops, tiny_skia::SpreadMode::Pad, ts) {
                        let mut pt = tiny_skia::Paint::default();
                        pt.anti_alias = true;
                        pt.shader = sh;
                        pm.fill_path(&path, &pt, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
                    }
                }
                for (inset, wd, f) in [(0.5, 1.0, 0.3), (1.5, 1.0, 0.24), (2.75, 1.5, 0.17), (4.5, 2.0, 0.1), (6.75, 2.5, 0.05), (9.0, 2.0, 0.02)] {
                    let d = inset * sc;
                    outline(pm, x + d, y + d, w - 2.0 * d, h - 2.0 * d, r - d, wd * sc, RED, f * heat);
                }
                // (the squeezed lines: thin, each in a soft glow of four units)
                for (i, f) in [0.8, 0.5, 0.28].into_iter().enumerate() {
                    let o = b.off[i] * sc;
                    for (wd, g) in [(8.0, 0.07), (5.0, 0.12), (3.0, 0.2)] {
                        outline(pm, x - o, y - o, w + 2.0 * o, h + 2.0 * o, r + o, wd * sc, RED, kb * f * g);
                    }
                    outline(pm, x - o, y - o, w + 2.0 * o, h + 2.0 * o, r + o, (1.25 * sc).max(1.0), RED, kb * f);
                }
                // (the frame gives a little where the lines hit it)
                let o = (b.max + 1.5 + 0.9 * b.hit) * sc;
                outline(pm, cx - w0 / 2.0 - o, cy - h0 / 2.0 - o, w0 + 2.0 * o, h0 + 2.0 * o, r + o, 1.0, if b.hit > 0.05 { RED } else { layer() }, kb * (0.5 + 0.5 * b.hit) * if b.hit > 0.05 { 1.0 } else { la(60) as f32 / 255.0 });
                // (the menu has landed: the core flashes, and throws one fine line off)
                if b.land > 0.0 {
                    fill_rrect(pm, x, y, w, h, r, 0xffe9e6, (255.0 * 0.55 * b.land * b.land * kb) as u8);
                    let d = eo(1.0 - b.land) * 20.0 * sc;
                    outline(pm, x - d, y - d, w + 2.0 * d, h + 2.0 * d, r + d, (1.5 * sc).max(1.0), blend(0xffffff, RED, (1.0 - b.land) * 3.0), b.land * 0.7 * kb);
                }
            }
        }
        let (x, y) = (cx - w / 2.0, cy - h / 2.0);
        // The red line round the shape that drains (not the edge line: the area's own drains).
        let shown = v.rem * v.arc_in;
        if !edge && counting && shown > 0.0005 {
            let a = if gathers { c01((e - if upright { 0.93 } else { 0.8 }) / if upright { 0.07 } else { 0.2 }) } else { c01((v.p - 0.35) / 0.3) } * vis;
            let d = 0.75 * sc;
            let pts = round_points(x + d, y + d, w - 2.0 * d, h - 2.0 * d, (r - d).max(0.0));
            if let Some(path) = part_path(&pts, 1.0 - v.rem, shown) {
                stroke_path(pm, &path, 4.5 * sc, RED, a * 0.22);
                stroke_path(pm, &path, (1.5 * sc).max(1.0), RED, a);
            }
        }
        // The release: the menu comes out of the core white-hot, and cools.
        if c.release() {
            fill_rrect(pm, x, y, w, h, r, 0xfff1ef, (255.0 * (1.0 - c01(v.t / 210.0)).powf(1.3)) as u8);
            let rad = mix(30.0, 46.0, eo(c01(v.t / 130.0))) * sc;
            bloom(pm, cx, cy, rad * if bar { 1.45 } else { 1.0 }, rad, 1.0 - c01(v.t / 130.0), 0.85);
        }
        // A ripple as it goes before the shot (Big bang's is drawn in, with the core).
        let rip = if !(0.0..1.0).contains(&v.rip) {
            None
        } else if bang {
            let k = c01(v.rip * 300.0 / 140.0);
            Some(((1.0 - eio(k)) * 16.0, (std::f32::consts::PI * k).sin() * 0.6))
        } else {
            Some((eo(v.rip) * 9.0, (1.0 - v.rip) * 0.55))
        };
        if let Some((d, a)) = rip {
            let d = d * sc;
            outline(pm, x - d, y - d, w + 2.0 * d, h + 2.0 * d, r + d, 1.0, RED, a * if v.rip >= 0.0 { 1.0 } else { vis });
        }
        // The seconds: each new one slides up into place as the one before leaves.
        let nx = if capsule { ix + 24.0 * sc } else { cx };
        let n_op = if gathers { c01((e - if upright { 0.9 } else { 0.75 }) / if upright { 0.1 } else { 0.25 }) } else { c01((v.p - 0.6) / 0.3) } * v.num * vis * if capsule { 1.0 } else { 1.0 - hov };
        if counting && n_op > 0.02 {
            let left = (v.total - v.t).max(0.0);
            let n = ((left / 1000.0).ceil() as u8).clamp(1, c.secs);
            // (how long this number has shown)
            let dt = if c.phase == Phase::Go { v.t - (v.total - n as f32 * 1000.0) } else { 1000.0 };
            // (the new one comes as the old one goes, the two together always one whole number's
            // worth of ink, over 110 ms: over 170 with curves of their own, two numbers stood
            // in the core at once)
            let x = c01(dt / SWAP);
            let k = if c.reduced { 1.0 } else { x * x * (3.0 - 2.0 * x) };
            // (the mockup's sizes: 15 in the ring's core, 14 in the capsule, 12.5 on the tab)
            let px = if edge { 12.5 * sc.max(c.scale) } else if capsule { 14.0 * sc } else { 15.0 * sc };
            if strains {
                // (Big bang's number is punched in: large, down past its size, and still)
                let (xk, k) = (c01(dt / 320.0), c01(dt / 60.0));
                let size = 1.0 + 0.55 * (1.0 - eo(xk * 1.25)) - 0.07 * (std::f32::consts::PI * c01((xk - 0.6) / 0.4)).sin();
                number(pm, n, nx, cy, px * size, ink(), n_op * k);
                if k < 1.0 && n < c.secs {
                    number(pm, n + 1, nx, cy, px * (1.0 - 0.3 * k), ink(), n_op * (1.0 - k));
                }
            } else {
                number(pm, n, nx, cy + 5.0 * sc * (1.0 - k), px, ink(), n_op * k);
                if k < 1.0 && n < c.secs {
                    number(pm, n + 1, nx, cy - 5.0 * sc * k, px, ink(), n_op * (1.0 - k));
                }
            }
        }
        // The red cross under the pointer: a click cancels.
        let (tw2, th2, tr2) = if edge { (22.0, 14.0, 4.5) } else if capsule { (20.0, 20.0, 10.0) } else { (26.0, 26.0, 13.0) };
        cross_tile(pm, if capsule { ix } else { cx }, cy, tw2, th2, tr2, sc, hov, if c.phase == Phase::Go { vis } else { 1.0 });
        // A check as the menu comes back with the new picture.
        if v.chk > 0.02 {
            icon_a(pm, Icon::Check, nx, cy, 14.0 * sc, ink(), v.chk * vis, 0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh(scale: f32, kind: Option<radial::Kind>) -> Overlay {
        // (a screen that many times larger, so that the menus have the same room at every scaling)
        let k = scale.round().max(1.0) as i32;
        let (w, h) = (1600 * k, 1000 * k);
        let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() };
        let mut o = Overlay::new(shot, scale, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
        o.ring_kind = kind;
        o.animate = true;
        let s = R { l: 300 * k, t: 200 * k, r: 1100 * k, b: 700 * k };
        o.lbutton_down(s.l, s.t);
        o.mouse_move((s.l + s.r) / 2, (s.t + s.b) / 2);
        o.mouse_move(s.r, s.b);
        o.lbutton_up(s.r, s.b);
        o
    }

    fn again(o: &Overlay) -> Shot {
        Shot { x: o.shot.x, y: o.shot.y, w: o.shot.w, h: o.shot.h, px: o.shot.px.iter().map(|v| 255 - *v).collect() }
    }

    fn pane(o: &Overlay) -> (R, Vec<u8>) {
        let r = o.count_pane().unwrap();
        let mut buf = vec![0u8; (r.w() * r.h() * 4) as usize];
        o.count_paint(&mut buf);
        (r, buf)
    }

    /// Big bang's release: nothing of the countdown is on the screen when the shot is taken;
    /// then, over the new picture, the flash, the shock line and the sparks reach past where
    /// the menu stands, for a moment only, and the menu is back in 700 ms. A click on the core
    /// cancels at any moment before. With less motion asked for nothing strains, shakes or
    /// bursts.
    #[test]
    fn big_bang_releases_past_the_menu_and_only_after_the_shot() {
        for kind in [None, Some(radial::Kind::One), Some(radial::Kind::Two)] {
            for scale in [1.0f32, 2.0] {
                let what = format!("{kind:?} at {scale}");
                let mut o = fresh(scale, kind);
                assert!(o.count_start(Btn::Delay, 3));
                o.count.as_mut().unwrap().style = Style::Bang;
                o.count_age(150.0);
                let big = o.count_pane().unwrap();
                // (a click on the core cancels at every moment of the count)
                for ms in [150.0, 345.0, 420.0, 1010.0, 2030.0, 2500.0, 2690.0] {
                    let mut c = fresh(scale, kind);
                    assert!(c.count_start(Btn::Delay, 3));
                    c.count.as_mut().unwrap().style = Style::Bang;
                    c.count_age(ms);
                    let hot = c.count_hot().expect("the core takes the click");
                    assert!(c.count_click((hot.l + hot.r) / 2, (hot.t + hot.b) / 2), "{what} at {ms}");
                    assert_eq!(c.count.as_ref().unwrap().phase, Phase::Cancel);
                    assert!(pane(&c).1.iter().any(|v| *v != 0), "{what} at {ms}");
                }
                // (drawn in and gone before the shot)
                for ms in [2841.0, 2900.0, 2999.0] {
                    o.count_age(ms);
                    assert!(pane(&o).1.iter().all(|v| *v == 0), "{what}: something of it at {ms}");
                }
                o.count_age(3001.0);
                assert_eq!(o.count_tick(), Step::Shoot);
                assert!(o.count_shot(Some(again(&o))));
                // (the release: red beyond where the menu's own picture ended)
                o.count_age(260.0);
                let (r, buf) = pane(&o);
                assert!(r.h() >= big.h() && r.w() >= big.w() && (kind.is_some() || r.h() > big.h()), "{what}: {r:?} against {big:?}");
                // (past the ring's own rim by a tenth of it and more, or well above and below the toolbar)
                let c = o.count.as_ref().unwrap();
                let (home, sc) = (c.home(), c.sc);
                let past = match &c.menu {
                    Menu::Ring { ra1, .. } => ra1 * 1.1 * sc,
                    Menu::Bar { rect, .. } => rect.h() as f32 / 2.0 + 40.0 * sc,
                };
                let beyond = (0..r.h())
                    .flat_map(|y| (0..r.w()).map(move |x| (x, y)))
                    .filter(|(x, y)| {
                        let (dx, dy) = ((r.l + x) as f32 - home.0, (r.t + y) as f32 - home.1);
                        let p = &buf[((y * r.w() + x) * 4) as usize..][..4];
                        (if kind.is_some() { dx.hypot(dy) } else { dy.abs() }) > past && p[3] > 8 && p[2] > p[0]
                    })
                    .count();
                assert!(beyond > 40, "{what}: the shock line stays inside the menu ({beyond})");
                // (it is over with the menu's return, and nothing lingers)
                o.count_age(640.0);
                let (r, buf) = pane(&o);
                let late = (0..r.h()).flat_map(|y| (0..r.w()).map(move |x| (x, y))).filter(|(x, y)| (r.l + x < big.l || r.t + y < big.t) && buf[((y * r.w() + x) * 4 + 3) as usize] > 8).count();
                assert_eq!(late, 0, "{what}: the release lingers");
                o.count_age(701.0);
                assert_eq!(o.count_tick(), Step::Done);
                // With less motion: no room for a shock line, and nothing bursts.
                let mut o = fresh(scale, kind);
                o.animate = false;
                assert!(o.count_start(Btn::Delay, 3));
                o.count.as_mut().unwrap().style = Style::Bang;
                assert!(o.count.as_ref().unwrap().reduced);
                o.count_age(3001.0);
                assert!(o.count_shot(Some(again(&o))));
                o.count_age(100.0);
                assert!(!o.count.as_ref().unwrap().release());
                assert_eq!((o.count_pane().unwrap().w(), o.count_pane().unwrap().h()), (big.w(), big.h()), "{what}");
            }
        }
    }

    /// The toolbar gathers into Big bang's core from where it really stands, and bursts back
    /// to exactly there: along the area's bottom or up its side, at its own place or moved
    /// along itself so that the favourite is under the pointer, at 100 % and 200 %. While the
    /// real toolbar is still under the countdown's picture of it the picture does not move;
    /// the core's red comes only once the bar is all but the capsule; and no icon is ever
    /// outside the bar.
    #[test]
    fn the_toolbar_gathers_into_the_core_from_where_it_stands_and_returns_there() {
        for scale in [1.0f32, 2.0] {
            for upright in [false, true] {
                for shift in [0, 140, -90] {
                    let what = format!("at {scale}, upright {upright}, moved {shift}");
                    let mut o = fresh(scale, None);
                    if upright {
                        o.bar_side = Some(Side::Right);
                    }
                    o.refresh();
                    let plain = o.layout().unwrap().rect;
                    o.bar_shift = shift;
                    o.refresh();
                    let bar = o.layout().unwrap();
                    let was = bar.rect;
                    assert_eq!(bar.vertical, upright, "{what}");
                    // (moved along itself, as far as its screen lets it)
                    let moved = if upright { was.t - plain.t } else { was.l - plain.l };
                    assert!((moved == 0 || moved.signum() == shift.signum()) && moved.abs() <= shift.abs(), "{what}: moved {moved}");
                    // (as it is started: the command's button, then its chip)
                    o.animate = false;
                    let (_, d) = *bar.items.iter().find(|(b, _)| *b == Btn::Delay).unwrap();
                    o.mouse_move((d.l + d.r) / 2, (d.t + d.b) / 2);
                    o.lbutton_down((d.l + d.r) / 2, (d.t + d.b) / 2);
                    o.lbutton_up((d.l + d.r) / 2, (d.t + d.b) / 2);
                    o.refresh();
                    let (_, q) = *o.row_layout().expect("the seconds").items.iter().find(|(b, _)| *b == Btn::Secs(3)).unwrap();
                    o.mouse_move((q.l + q.r) / 2, (q.t + q.b) / 2);
                    o.animate = true;
                    o.lbutton_down((q.l + q.r) / 2, (q.t + q.b) / 2);
                    assert_eq!(o.lbutton_up((q.l + q.r) / 2, (q.t + q.b) / 2), Action::Count, "{what}");
                    o.count.as_mut().unwrap().style = Style::Bang;
                    let mid = ((was.l + was.r) as f32 / 2.0, (was.t + was.b) as f32 / 2.0);
                    assert_eq!(o.count.as_ref().unwrap().home(), mid, "{what}");
                    // where the picture's plate is: solid along the bar's middle line
                    let span = |o: &Overlay| {
                        let (r, buf) = pane(o);
                        let solid = |x: i32, y: i32| x >= r.l && x < r.r && y >= r.t && y < r.b && buf[(((y - r.t) * r.w() + x - r.l) * 4 + 3) as usize] > 150;
                        let (mx, my) = (mid.0 as i32, mid.1 as i32);
                        if upright {
                            ((r.t..r.b).find(|y| solid(mx, *y)).unwrap_or(0), (r.t..r.b).rev().find(|y| solid(mx, *y)).unwrap_or(0) + 1)
                        } else {
                            ((r.l..r.r).find(|x| solid(*x, my)).unwrap_or(0), (r.l..r.r).rev().find(|x| solid(*x, my)).unwrap_or(0) + 1)
                        }
                    };
                    let ends = if upright { (was.t, was.b) } else { (was.l, was.r) };
                    let near = |a: (i32, i32), b: (i32, i32)| (a.0 - b.0).abs() <= 2 && (a.1 - b.1).abs() <= 2;
                    // (still, while the real toolbar is under it)
                    for ms in [80.0, 100.0] {
                        o.count_age(ms);
                        assert!(o.menu_shows() && near(span(&o), ends), "{what} at {ms}: {:?} against {ends:?}", span(&o));
                    }
                    // (then its ends come in, evenly from both sides, about its own middle)
                    let mut last = ends;
                    for ms in [150.0, 200.0, 250.0, 300.0, 330.0] {
                        o.count_age(ms);
                        let now = span(&o);
                        assert!(!o.menu_shows() && now.0 > last.0 && now.1 < last.1, "{what} at {ms}: {now:?} after {last:?}");
                        let (lead, trail) = (now.0 - ends.0, ends.1 - now.1);
                        assert!((lead - trail).abs() <= 3, "{what} at {ms}: {now:?} is not about the toolbar's middle");
                        // (no red of the core while the bar is long, and no icon outside the bar)
                        let (r, buf) = pane(&o);
                        let (mut red, mut out) = (0, 0);
                        for y in 0..r.h() {
                            for x in 0..r.w() {
                                let p = &buf[((y * r.w() + x) * 4) as usize..][..4];
                                let along = if upright { r.t + y } else { r.l + x };
                                let across = if upright { (r.l + x) as f32 - mid.0 } else { (r.t + y) as f32 - mid.1 };
                                // (the countdown's own red, not the softer red of the three commands' icons)
                                if p[3] > 200 && p[2] > 200 && p[1] < 90 && p[0] < 80 && across.abs() > 14.0 * scale {
                                    red += 1;
                                }
                                // (ink is far lighter than the plate or its shadow)
                                if p[3] > 60 && p[1] > 150 && across.abs() < 12.0 * scale && (along < now.0 - 1 || along > now.1 + 1) {
                                    out += 1;
                                }
                            }
                        }
                        let long = (now.1 - now.0) as f32 > 200.0 * scale;
                        assert!(!long || red == 0, "{what} at {ms}: the core's red on a bar still long ({red})");
                        assert_eq!(out, 0, "{what} at {ms}: an icon outside the bar");
                        last = now;
                    }
                    o.count_age(400.0);
                    let core = span(&o);
                    assert!(((core.0 + core.1) as f32 / 2.0 - if upright { mid.1 } else { mid.0 }).abs() <= 1.5 && (core.1 - core.0) as f32 <= 76.0 * scale, "{what}: {core:?}");
                    // Zero: it bursts back to where it stood, past its length once, and the
                    // real toolbar is under it again for the last moment, at the same place.
                    o.count_age(3001.0);
                    assert_eq!(o.count_tick(), Step::Shoot);
                    assert!(o.count_shot(Some(again(&o))));
                    let mut most = 0;
                    for ms in (70..=590).step_by(20) {
                        o.count_age(ms as f32);
                        let now = span(&o);
                        most = most.max(now.1 - now.0);
                        let (lead, trail) = (now.0 - ends.0, ends.1 - now.1);
                        assert!((lead - trail).abs() <= 3, "{what}, back at {ms}: {now:?} is not about the toolbar's middle");
                    }
                    assert!(most > ends.1 - ends.0 + 8 && (most as f32) < (ends.1 - ends.0) as f32 * 1.12, "{what}: {most} against {}", ends.1 - ends.0);
                    o.count_age(600.0);
                    assert!(o.menu_shows() && near(span(&o), ends), "{what}: back at {:?}, not {ends:?}", span(&o));
                    o.count_age(701.0);
                    assert_eq!(o.count_tick(), Step::Done);
                    assert_eq!((o.layout().unwrap().rect, o.bar_shift), (was, shift), "{what}: the toolbar is not where it was");
                }
            }
        }
    }

    /// The strain: the core lands with a flash that is soon over, the heart beats twice at a
    /// second and faster in the last one, and only the last second shakes.
    #[test]
    fn big_bang_lands_beats_and_trembles() {
        for bar in [false, true] {
            let at = |t: f32| bang_vals(t, 5000.0, true, bar, 42.0);
            assert!(at(339.0).land == 0.0 && at(345.0).land > 0.9 && at(600.0).land == 0.0);
            // (it lands a little too small, then a little too large)
            assert!(at(390.0).bump < -0.5 && at(500.0).bump > 0.1, "{} {}", at(390.0).bump, at(500.0).bump);
            // (two beats: a second swell after the first has rung out)
            let peak = |from: f32, to: f32| (from as i32..to as i32).map(|t| at(t as f32).bump).fold(f32::MIN, f32::max);
            assert!(peak(2000.0, 2060.0) > peak(2170.0, 2230.0) && peak(2170.0, 2230.0) > 2.0 * peak(2110.0, 2160.0).max(0.01), "{bar}");
            // (the last second has three pairs)
            assert!(peak(4380.0, 4440.0) > 1.0 && peak(4710.0, 4770.0) > 1.0);
            assert!((0..4000).all(|t| at(t as f32).shake == (0.0, 0.0)));
            let most = (4000..5000).map(|t| at(t as f32).shake).fold(0.0f32, |m, s| m.max(s.0.abs()).max(s.1.abs()));
            assert!(most > 0.3 && most <= 0.8, "{most}");
            // (standing still, as with less motion: nothing of it)
            let still = bang_vals(4700.0, 5000.0, false, bar, 42.0);
            assert_eq!((still.bump, still.shake, still.land, still.heat), (0.0, (0.0, 0.0), 0.0, 0.0));
        }
        // (the menu bursts back past its size once, by a tenth at the most, and ends exactly there)
        let most = (0..=1000).map(|i| burst(i as f32 / 1000.0)).fold(0.0f32, f32::max);
        assert!(most > 1.04 && most < 1.12, "{most}");
        assert!(burst(0.0).abs() < 1e-6 && (burst(1.0) - 1.0).abs() < 1e-6);
    }

    /// A picture taken again is of the screen as it is now: a window that was picked by a
    /// click keeps its shape (round corners and shadow in what goes out) only when the system
    /// has looked and found it exactly where it was. Moved, closed or covered meanwhile, or
    /// not looked for, the area is an area like any other: the new picture's square pixels are
    /// not cut round. The area and the marks stay; a picture that is not taken changes nothing.
    #[test]
    fn a_retake_keeps_a_window_only_where_it_still_is() {
        let _held = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = crate::config::get().window_shadow;
        crate::config::update(|c| c.window_shadow = true);
        let win = R { l: 300, t: 200, r: 900, b: 700 };
        let picked = || {
            let (w, h) = (1600, 1000);
            let shot = Shot { x: 0, y: 0, w, h, px: vec![90u8; (w * h * 4) as usize] };
            let mut o = Overlay::new(shot, 1.0, false, None, vec![win], vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
            o.win_round = vec![(win, 8.0)];
            o.mouse_move(500, 400);
            o.lbutton_down(500, 400);
            o.lbutton_up(500, 400);
            assert_eq!((o.sel, o.win_shadow()), (Some(win), Some(8.0)));
            o.marks.push(Mark::Rect { l: 350.0, t: 250.0, r: 500.0, b: 400.0, color: COLORS[0], width: 4.0 });
            o
        };
        let wide = picked().picture(true).unwrap().w;
        assert!(wide > 600);
        let moved = R { l: 340, t: 200, r: 940, b: 700 };
        let front = R { l: 500, t: 300, r: 800, b: 600 };
        for (what, wins, keeps) in [
            ("unchanged", Some((vec![win], vec![(win, 8.0)])), true),
            ("moved", Some((vec![moved], vec![(moved, 8.0)])), false),
            ("closed", Some((Vec::new(), Vec::new())), false),
            ("covered", Some((vec![front, win], vec![(win, 8.0)])), false),
            ("not looked for", None, false),
        ] {
            // ("Now" under Delay capture)
            let mut o = picked();
            assert!(o.retake_with(again(&o), wins.clone()), "{what}");
            assert_eq!(o.win_shadow(), if keeps { Some(8.0) } else { None }, "{what}");
            assert_eq!((o.sel, o.marks.len()), (Some(win), 1), "{what}");
            assert_eq!(o.picture(true).unwrap().w, if keeps { wide } else { 600 }, "{what}");
            // (the end of a countdown)
            let mut o = picked();
            assert!(o.count_start(Btn::Delay, 3), "{what}");
            o.count_age(3001.0);
            assert!(o.count_shot_with(Some(again(&o)), wins), "{what}");
            assert_eq!(o.count.as_ref().map(|c| c.phase), Some(Phase::Back), "{what}");
            assert_eq!(o.win_shadow(), if keeps { Some(8.0) } else { None }, "{what}");
            assert_eq!((o.sel, o.marks.len()), (Some(win), 1), "{what}");
        }
        // A picture that is not the overlay's is not taken: all is as it was.
        let mut o = picked();
        let other = Shot { x: 0, y: 0, w: 800, h: 600, px: vec![0u8; 800 * 600 * 4] };
        assert!(!o.retake_with(other, Some((Vec::new(), Vec::new()))));
        assert_eq!((o.sel, o.win_shadow(), o.wins.clone(), o.marks.len()), (Some(win), Some(8.0), vec![win], 1));
        assert!(o.count_start(Btn::Delay, 3));
        o.count_age(3001.0);
        assert!(!o.count_shot(None));
        assert_eq!((o.sel, o.win_shadow(), o.count.as_ref().map(|c| c.phase)), (Some(win), Some(8.0), Some(Phase::Cancel)));
        crate::config::update(|c| c.window_shadow = before);
    }

    /// Each second of a countdown is heard once, as its number comes: the first at once, the
    /// last a little brighter; nothing more until zero, nor while the menu grows back. The same
    /// in every style, for a capture and a recording, and with less motion.
    #[test]
    fn each_number_of_a_countdown_ticks_once() {
        use crate::sound::{asked, Sound::*};
        for style in [Style::Bang, Style::Follow, Style::Edge] {
            for (src, secs) in [(Btn::Delay, 3u8), (Btn::Record, 5), (Btn::Gif, 1)] {
                for animate in [true, false] {
                    let what = format!("{style:?}, {src:?} for {secs} s, motion {animate}");
                    let mut o = fresh(1.0, None);
                    o.animate = animate;
                    asked();
                    assert!(o.count_start(src, secs), "{what}");
                    o.count.as_mut().unwrap().style = style;
                    assert_eq!(asked(), vec![if secs == 1 { LastTick } else { Tick }], "{what}: at the start");
                    let mut heard = Vec::new();
                    // (a frame every 16 ms, and the frames of one number ask for nothing more)
                    let mut ms = 0.0;
                    while ms < secs as f32 * 1000.0 {
                        o.count_age(ms);
                        assert_eq!(o.count_tick(), Step::Run, "{what} at {ms}");
                        heard.extend(asked());
                        ms += 16.0;
                    }
                    let mut want = vec![Tick; secs.saturating_sub(2) as usize];
                    if secs > 1 {
                        want.push(LastTick);
                    }
                    assert_eq!(heard, want, "{what}");
                    o.count_age(secs as f32 * 1000.0 + 1.0);
                    assert_ne!(o.count_tick(), Step::Run, "{what}: zero");
                    if src == Btn::Delay {
                        assert!(o.count_shot(Some(again(&o))));
                        for ms in [10.0, 200.0, 900.0] {
                            o.count_age(ms);
                            o.count_tick();
                        }
                    }
                    assert!(asked().is_empty(), "{what}: heard after zero");
                }
            }
        }
    }
}
