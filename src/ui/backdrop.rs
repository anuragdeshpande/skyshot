//! Backdrop: the picture on a soft background of its own, with rounded corners and a shadow
//! under it, as a screenshot is shown in a presentation or a post. And the same shadow alone,
//! on nothing, for a window captured with its shadow (Settings > Capture).
//!
//! The choices are six soft gradients in Skyshot's colours, one plain ground (light or dark,
//! by the theme) and none at all (see-through: a PNG with alpha), each with a small, medium or
//! large margin. The picture keeps every pixel: the ground is added around it, so what goes
//! out is larger than the area by the margin on every side.
//!
//! While a backdrop is chosen the overlay shows the result in place. Where the result fits on
//! the selection's screen it is drawn around the selection, pixel for pixel, and the picture
//! with what is drawn on it stays where it is. Where it does not fit (an area near the screen's
//! edge, a whole screen, a picture marked up again that is shown smaller), the whole result is
//! shown smaller inside the selection while nothing is being drawn, and steps aside for the
//! plain picture as soon as a tool is taken. The frame's handles always stand on the area
//! that is captured.
//!
//! This is a part of the overlay (a child module: it reaches the overlay's own fields).

use super::*;
use crate::output::Image;

/// Whether this system offers Backdrop: its host must treat a picture with see-through pixels
/// that is not a freeform area as one (`Overlay::clear`, not `Overlay::shaped`) wherever it
/// copies, saves, pins and prints, and say where the larger picture lies on the screen.
pub const BACKDROPS: bool = cfg!(any(windows, target_os = "macos"));

/// Whether this system can give a captured window its rounded corners and shadow: its host
/// says how round each window's corners are (`Overlay::win_round`) and has the switch in its
/// Settings window.
pub const WIN_SHADOW: bool = cfg!(any(windows, target_os = "macos"));

/// How many grounds there are: the gradients, then the plain one, then none.
pub const KINDS: u8 = 8;
pub const PLAIN: u8 = 6;
pub const CLEAR: u8 = 7;
/// What each ground is called (its tooltip, and the ring's middle).
pub const NAMES: [&str; KINDS as usize] = ["Sky", "Dusk", "Sand", "Mint", "Graphite", "Rose", "Plain", "Transparent"];
/// The three margins.
pub const PADS: [&str; 3] = ["Small", "Medium", "Large"];

/// A backdrop chosen: its ground and its margin.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Choice {
    pub kind: u8,
    pub pad: u8,
}

impl Choice {
    /// The one used last (`config.backdrop`, `config.backdrop_pad`): the first gradient with a
    /// medium margin until one was chosen.
    pub fn last() -> Choice {
        let c = crate::config::get();
        Choice { kind: c.backdrop.min(KINDS - 1), pad: c.backdrop_pad.min(2) }
    }
}

/// What lies behind the picture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fill {
    /// From the top left corner to the bottom right one.
    Grad(u32, u32),
    Flat(u32),
    /// Nothing: see-through.
    Clear,
    /// Nothing, as the overlay shows it: light squares, `0` pixels each.
    Checker(u32),
}

/// The ground of a kind, in the light theme or a dark one (only the plain one differs).
pub fn fill_of(kind: u8, light: bool) -> Fill {
    match kind {
        0 => Fill::Grad(0x4c8dfb, 0x2ecbc3),
        1 => Fill::Grad(0x8f6ff2, 0x4a8cf7),
        2 => Fill::Grad(0xf4dfbd, 0xe6b98d),
        3 => Fill::Grad(0xb4efd6, 0x5ccaa8),
        4 => Fill::Grad(0x4b5261, 0x23272f),
        5 => Fill::Grad(0xf8bfcd, 0xe6839f),
        PLAIN => Fill::Flat(if light { 0xf2f4f7 } else { 0x1e2128 }),
        _ => Fill::Clear,
    }
}

/// How a picture is laid on its ground, in the picture's own pixels: the margin on every
/// side, how round its corners are, and its shadow (how soft, how far below, how dark).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spec {
    pub pad: u32,
    pub radius: f32,
    pub sigma: f32,
    pub drop: f32,
    pub dark: f32,
}

/// The margin of a picture of w x h at `scale`: a part of its shorter side (4, 8, 14 per cent),
/// and never less than 12, 24 or 40 units, so that a small picture has a margin to speak of.
/// That least margin grows with the screen's scaling only as far as the picture's shorter side
/// (or the least at 100 %): a sliver of a picture is not lost in a sea of margin.
pub fn pad_px(pad: u8, w: u32, h: u32, scale: f32) -> u32 {
    let (part, least) = [(0.04, 12.0), (0.08, 24.0), (0.14, 40.0)][pad.min(2) as usize];
    let short = w.min(h) as f32;
    let least = (least * scale).min(short.max(least));
    (short * part).max(least).round().max(1.0) as u32
}

/// How a picture of w x h lies on a backdrop with the margin `pad`, at `scale`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn spec(pad: u8, w: u32, h: u32, scale: f32) -> Spec {
    spec_at(pad, w, h, scale, scale)
}

/// The same with the margin at `scale` and the corners and the shadow at `look`: a picture
/// marked up again that is shown smaller has them as they look on the screen, and its margin
/// as any picture of its size has it (a long page shown at a fiftieth of its size would
/// otherwise get a margin fifty times as wide, and gigabytes for it).
pub fn spec_at(pad: u8, w: u32, h: u32, scale: f32, look: f32) -> Spec {
    let p = pad_px(pad, w, h, scale);
    // (the shadow ends inside the margin: three and a half times its softness, with its drop)
    let sigma = (p as f32 / 3.6).min(18.0 * look).max(1.0);
    Spec { pad: p, radius: (10.0 * look).min(w.min(h) as f32 / 6.0), sigma, drop: sigma * 0.45, dark: 0.34 }
}

/// The same spec for the picture made `d` times as large (smaller, for d < 1): for the result
/// shown smaller, made at the size it is seen.
pub fn spec_scaled(s: &Spec, d: f32) -> Spec {
    if d == 1.0 {
        return *s;
    }
    Spec { pad: (s.pad as f32 * d).round() as u32, radius: s.radius * d, sigma: (s.sigma * d).max(0.25), drop: s.drop * d, dark: s.dark }
}

/// The most bytes a backdrop may take while it is made (the picture on it, and for a shape the
/// two sheets of its shadow): a gigabyte. Past it, the picture is not made, and stays open.
pub const BUDGET: u64 = 1 << 30;

/// What is said when it is not made.
#[cfg_attr(not(windows), allow(dead_code))]
pub const TOO_LARGE: (&str, &str) = ("Picture too large for that backdrop", "It is still open: choose a smaller margin, or no backdrop.");

#[cfg(test)]
thread_local! {
    /// For the tests: a smaller budget, to see a picture refused without gigabytes.
    pub static BUDGET_MADE_UP: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

fn budget() -> u64 {
    #[cfg(test)]
    if let Some(b) = BUDGET_MADE_UP.with(|b| b.get()) {
        return b;
    }
    BUDGET
}

/// The bytes that a picture of w x h on a backdrop `s` takes while it is made: the result
/// (four bytes a pixel), and for a shape (`shaped`) the two sheets of its shadow. None when it
/// cannot even be counted, or a side is longer than a picture can be.
pub fn bytes(w: u32, h: u32, s: &Spec, shaped: bool) -> Option<u64> {
    let (gw, gh) = ((w as u64).checked_add(2 * s.pad as u64)?, (h as u64).checked_add(2 * s.pad as u64)?);
    if gw > i32::MAX as u64 || gh > i32::MAX as u64 {
        return None;
    }
    gw.checked_mul(gh)?.checked_mul(if shaped { 6 } else { 4 })
}

/// Whether a picture of w x h on the backdrop `s` may be made: within the budget.
pub fn fits(w: u32, h: u32, s: &Spec, shaped: bool) -> bool {
    bytes(w, h, s, shaped).is_some_and(|b| b <= budget())
}

/// A sheet of `n` bytes, all 0; None (and nothing taken) when there is not that much memory.
fn sheet(n: usize) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, 0);
    Some(v)
}

/// How a window lies on nothing: its own corners (`radius` pixels, 0 for square ones) and a
/// shadow as soft as Windows gives a window in front, with room for all of it on every side.
pub fn window_spec(radius: f32, scale: f32) -> Spec {
    let sigma = (11.0 * scale).max(1.0);
    let drop = 5.0 * scale;
    Spec { pad: (sigma * 3.2 + drop).ceil() as u32, radius, sigma, drop, dark: 0.36 }
}

/// How much of pixel (x, y) of a w x h picture lies inside its rounded corners (0 to 1).
pub fn cover(x: u32, y: u32, w: u32, h: u32, r: f32) -> f32 {
    if r <= 0.0 {
        return 1.0;
    }
    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
    let cx = if fx < r { r } else if fx > w as f32 - r { w as f32 - r } else { return 1.0 };
    let cy = if fy < r { r } else if fy > h as f32 - r { h as f32 - r } else { return 1.0 };
    (r - (fx - cx).hypot(fy - cy) + 0.5).clamp(0.0, 1.0)
}

/// The share of a bell curve that lies below `x` (in its own widths).
fn below(x: f32) -> f32 {
    // (Abramowitz and Stegun 7.1.26: to five places, far finer than a shade of grey)
    let z = x.abs() / std::f32::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * z);
    let erf = 1.0 - (((((1.061_405_4 * t - 1.453_152_1) * t) + 1.421_413_8) * t - 0.284_496_72) * t + 0.254_829_6) * t * (-z * z).exp();
    if x >= 0.0 { 0.5 + erf / 2.0 } else { 0.5 - erf / 2.0 }
}

/// How dark the soft shadow of a bar from `a` to `b` is along a line of `n` pixels (0 to 4096).
fn soft_bar(n: u32, a: f32, b: f32, sigma: f32) -> Vec<u32> {
    (0..n).map(|i| ((below((i as f32 + 0.5 - a) / sigma) - below((i as f32 + 0.5 - b) / sigma)) * 4096.0).round() as u32).collect()
}

/// Blurs a sheet of w x h bytes with a box of `r` pixels to each side, three times over: as
/// good as a bell curve. None when there is no memory for it.
fn blur(a: &mut [u8], w: usize, h: usize, r: usize) -> Option<()> {
    if r == 0 || w == 0 || h == 0 {
        return Some(());
    }
    let n = (2 * r + 1) as u32;
    let mut b = sheet(a.len())?;
    for _ in 0..3 {
        // (along the rows)
        for y in 0..h {
            let row = &a[y * w..(y + 1) * w];
            let out = &mut b[y * w..(y + 1) * w];
            let mut sum: u32 = (0..=r.min(w - 1)).map(|x| row[x] as u32).sum();
            for x in 0..w {
                out[x] = (sum / n) as u8;
                if x + r + 1 < w {
                    sum += row[x + r + 1] as u32;
                }
                if x >= r {
                    sum -= row[x - r] as u32;
                }
            }
        }
        // (down the columns: one running sum for each, a row at a time)
        let mut sums = vec![0u32; w];
        for y in 0..=r.min(h - 1) {
            for (s, v) in sums.iter_mut().zip(&b[y * w..(y + 1) * w]) {
                *s += *v as u32;
            }
        }
        for y in 0..h {
            for (o, s) in a[y * w..(y + 1) * w].iter_mut().zip(&sums) {
                *o = (*s / n) as u8;
            }
            if y + r + 1 < h {
                for (s, v) in sums.iter_mut().zip(&b[(y + r + 1) * w..(y + r + 2) * w]) {
                    *s += *v as u32;
                }
            }
            if y >= r {
                for (s, v) in sums.iter_mut().zip(&b[(y - r) * w..(y - r + 1) * w]) {
                    *s -= *v as u32;
                }
            }
        }
    }
    Some(())
}

const BAYER: [[u16; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// The ground for a picture of w x h, with the picture's shadow on it and the picture itself
/// not yet: (w + 2 pad) x (h + 2 pad). `mask` is the picture's own shape (a freeform area's
/// alpha, w x h); without it the picture is the whole rounded rectangle, and what it will
/// cover is left unshaded. None, before anything is taken, when it would not fit the budget
/// (`fits`), and when the memory is not there.
pub fn ground(w: u32, h: u32, mask: Option<&[u8]>, s: &Spec, fill: Fill) -> Option<Image> {
    if !fits(w, h, s, mask.is_some()) {
        return None;
    }
    let p = s.pad as usize;
    let (pw, ph) = (w as usize, h as usize);
    let (gw, gh) = (pw + 2 * p, ph + 2 * p);
    let mut px = sheet(gw * gh * 4)?;
    let bgr = |c: u32| [c as u8, (c >> 8) as u8, (c >> 16) as u8, 255];
    match fill {
        Fill::Grad(c0, c1) => {
            // (the colours along the way, sixteen times as fine as a byte, and laid down with a
            // pattern of sixteen steps: a soft gradient over thousands of pixels shows no bands)
            const N: usize = 2048;
            let (a, b) = (bgr(c0), bgr(c1));
            let lut: Vec<[u16; 3]> = (0..N).map(|i| std::array::from_fn(|k| ((a[k] as f32 + (b[k] as f32 - a[k] as f32) * i as f32 / (N - 1) as f32) * 16.0).round() as u16)).collect();
            let (kx, ky) = ((((N as u64) << 16) / (2 * gw as u64)) as u32, (((N as u64) << 16) / (2 * gh as u64)) as u32);
            for (y, row) in px.chunks_exact_mut(gw * 4).enumerate() {
                let base = y as u32 * ky;
                let bay = BAYER[y & 3];
                for (x, q) in row.chunks_exact_mut(4).enumerate() {
                    let c = lut[(((base + x as u32 * kx) >> 16) as usize).min(N - 1)];
                    let d = bay[x & 3];
                    q[0] = ((c[0] + d) >> 4).min(255) as u8;
                    q[1] = ((c[1] + d) >> 4).min(255) as u8;
                    q[2] = ((c[2] + d) >> 4).min(255) as u8;
                    q[3] = 255;
                }
            }
        }
        Fill::Flat(c) => {
            let c = bgr(c);
            px.chunks_exact_mut(4).for_each(|q| q.copy_from_slice(&c));
        }
        Fill::Checker(n) => {
            let (n, c) = (n.max(1) as usize, [bgr(0xf6f7f9), bgr(0xe1e4e9)]);
            for (y, row) in px.chunks_exact_mut(gw * 4).enumerate() {
                for (x, q) in row.chunks_exact_mut(4).enumerate() {
                    q.copy_from_slice(&c[(x / n + y / n) & 1]);
                }
            }
        }
        Fill::Clear => {}
    }
    let clear = fill == Fill::Clear;
    let dark = (s.dark.clamp(0.0, 1.0) * 255.0).round() as u32;
    let shade = |q: &mut [u8], a: u32| {
        if a == 0 {
        } else if clear {
            q[3] = a as u8;
        } else {
            let k = 255 - a;
            q[0] = ((q[0] as u32 * k + 127) / 255) as u8;
            q[1] = ((q[1] as u32 * k + 127) / 255) as u8;
            q[2] = ((q[2] as u32 * k + 127) / 255) as u8;
        }
    };
    match mask {
        Some(m) if m.len() == pw * ph => {
            // The shadow of the shape itself: its alpha, moved down and blurred.
            let drop = s.drop.round() as usize;
            let mut a = sheet(gw * gh)?;
            for y in 0..ph {
                let ty = y + p + drop;
                if ty < gh {
                    a[ty * gw + p..ty * gw + p + pw].copy_from_slice(&m[y * pw..(y + 1) * pw]);
                }
            }
            // (three boxes of this reach are as soft as a bell curve of `sigma`)
            let r = (((4.0 * s.sigma * s.sigma + 1.0).sqrt() - 1.0) / 2.0).round().max(1.0) as usize;
            blur(&mut a, gw, gh, r)?;
            for (q, v) in px.chunks_exact_mut(4).zip(&a) {
                shade(q, (*v as u32 * dark + 127) / 255);
            }
        }
        _ => {
            // The shadow of a rectangle: soft across times soft down. What the picture will
            // cover (all of it but its corners) is skipped.
            let fx = soft_bar(gw as u32, p as f32, (p + pw) as f32, s.sigma);
            let fy = soft_bar(gh as u32, p as f32 + s.drop, (p + ph) as f32 + s.drop, s.sigma);
            let rc = s.radius.ceil() as usize;
            let (ix0, ix1, iy0, iy1) = (p + rc, (p + pw).saturating_sub(rc), p + rc, (p + ph).saturating_sub(rc));
            for (y, row) in px.chunks_exact_mut(gw * 4).enumerate() {
                let vy = fy[y] * dark;
                if vy == 0 {
                    continue;
                }
                let mut run = |x0: usize, x1: usize| {
                    for x in x0..x1 {
                        shade(&mut row[x * 4..x * 4 + 4], (fx[x] * vy + (1 << 23)) >> 24);
                    }
                };
                if y >= iy0 && y < iy1 && ix0 < ix1 {
                    // (beside the picture; under its rounded corners' rows all of the row)
                    run(0, p);
                    run(p + pw, gw);
                } else if y >= p && y < p + ph && ix0 < ix1 {
                    run(0, ix0);
                    run(ix1, gw);
                } else {
                    run(0, gw);
                }
            }
        }
    }
    Some(Image { w: gw as u32, h: gh as u32, px })
}

/// One pixel of the picture laid over one of the ground: `a` of it (0 to 255).
#[inline]
fn over(d: &mut [u8], s: &[u8], a: u32) {
    if a == 0 {
        return;
    }
    if d[3] == 255 {
        let k = 255 - a;
        d[0] = ((s[0] as u32 * a + d[0] as u32 * k + 127) / 255) as u8;
        d[1] = ((s[1] as u32 * a + d[1] as u32 * k + 127) / 255) as u8;
        d[2] = ((s[2] as u32 * a + d[2] as u32 * k + 127) / 255) as u8;
    } else {
        // (on a see-through ground: colours are kept as they are, not multiplied by their alpha)
        let (af, ab) = (a as f32 / 255.0, d[3] as f32 / 255.0);
        let ao = af + ab * (1.0 - af);
        for k in 0..3 {
            d[k] = ((s[k] as f32 * af + d[k] as f32 * ab * (1.0 - af)) / ao).round().clamp(0.0, 255.0) as u8;
        }
        d[3] = (ao * 255.0).round().clamp(0.0, 255.0) as u8;
    }
}

/// Lays the picture on its ground (`ground` of the same size and spec), inside its rounded
/// corners. `shaped`: the picture has see-through pixels of its own (a freeform area).
pub fn put(out: &mut Image, img: &Image, s: &Spec, shaped: bool) {
    let (p, w, h, gw) = (s.pad as usize, img.w as usize, img.h as usize, out.w as usize);
    if out.w as usize != w + 2 * p || out.h as usize != h + 2 * p {
        return;
    }
    let rc = (s.radius.ceil() as usize).min(w / 2).min(h / 2);
    for y in 0..h {
        let src = &img.px[y * w * 4..(y + 1) * w * 4];
        let o = ((y + p) * gw + p) * 4;
        let dst = &mut out.px[o..o + w * 4];
        let corner = y < rc || y >= h - rc;
        if shaped {
            for x in 0..w {
                let c = if corner { cover(x as u32, y as u32, img.w, img.h, s.radius) } else { 1.0 };
                over(&mut dst[x * 4..x * 4 + 4], &src[x * 4..x * 4 + 4], (src[x * 4 + 3] as f32 * c).round() as u32);
            }
            continue;
        }
        let (x0, x1) = if corner { (rc, w - rc) } else { (0, w) };
        for x in (0..x0).chain(x1..w) {
            over(&mut dst[x * 4..x * 4 + 4], &src[x * 4..x * 4 + 4], (cover(x as u32, y as u32, img.w, img.h, s.radius) * 255.0).round() as u32);
        }
        dst[x0 * 4..x1 * 4].copy_from_slice(&src[x0 * 4..x1 * 4]);
        // (a picture of the screen says nothing of its alpha: it is solid)
        dst[x0 * 4..x1 * 4].chunks_exact_mut(4).for_each(|q| q[3] = 255);
    }
}

/// A freeform picture's own shape: its alpha.
fn alpha_of(img: &Image) -> Vec<u8> {
    img.px.chunks_exact(4).map(|q| q[3]).collect()
}

/// The picture on its backdrop: larger by the margin on every side, the picture inside it
/// pixel for pixel, its corners rounded and its shadow under it. `shaped`: a freeform area,
/// whose shadow follows its outline. With `Fill::Clear` everything around the picture is
/// see-through but the shadow. None when it would take more than the budget (`fits`).
pub fn frame(img: &Image, shaped: bool, s: &Spec, fill: Fill) -> Option<Image> {
    if !fits(img.w, img.h, s, shaped) {
        return None;
    }
    let mask = shaped.then(|| alpha_of(img));
    let mut out = ground(img.w, img.h, mask.as_deref(), s, fill)?;
    put(&mut out, img, s, shaped);
    Some(out)
}

/// A window with its corners rounded by `radius` pixels and a soft shadow, on nothing.
pub fn window(img: &Image, radius: f32, scale: f32) -> Option<Image> {
    frame(img, false, &window_spec(radius.min(img.w.min(img.h) as f32 / 2.0), scale), Fill::Clear)
}

/// The picture made smaller to tw x th, every new pixel the true average of what it covers
/// (the parts of pixels counted as parts): for the result shown smaller in the overlay, where
/// small text must stay as calm as it is.
pub fn smaller(img: &Image, tw: u32, th: u32) -> Image {
    let (tw, th) = (tw.clamp(1, img.w.max(1)), th.clamp(1, img.h.max(1)));
    if (tw, th) == (img.w, img.h) {
        return img.clone();
    }
    // (for each new pixel: the first old one it covers, and how much of each it takes)
    let spans = |src: u32, dst: u32| -> Vec<(usize, Vec<f32>)> {
        let k = src as f64 / dst as f64;
        (0..dst)
            .map(|i| {
                let (a, b) = (i as f64 * k, (i as f64 + 1.0) * k);
                let (i0, i1) = (a.floor() as u32, (b.ceil() as u32).min(src));
                (i0 as usize, (i0..i1).map(|j| ((b.min(j as f64 + 1.0) - a.max(j as f64)) / k) as f32).collect())
            })
            .collect()
    };
    let (sw, sh, tw_, th_) = (img.w as usize, img.h as usize, tw as usize, th as usize);
    // (a large picture is shared out over the processor's cores, a band of rows to each: a
    // whole 4K screen took a tenth of a second on one)
    let cores = if sw * sh < 400_000 { 1 } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 8) };
    let xs = spans(img.w, tw);
    let mut mid = vec![0f32; tw_ * sh * 4];
    let across = |y: usize, out: &mut [f32]| {
        let row = &img.px[y * sw * 4..(y + 1) * sw * 4];
        for (x, (x0, ws)) in xs.iter().enumerate() {
            let mut acc = [0f32; 4];
            for (j, wgt) in ws.iter().enumerate() {
                let q = &row[(x0 + j) * 4..(x0 + j) * 4 + 4];
                for k in 0..4 {
                    acc[k] += q[k] as f32 * wgt;
                }
            }
            out[x * 4..x * 4 + 4].copy_from_slice(&acc);
        }
    };
    let per = sh.div_ceil(cores).max(1);
    std::thread::scope(|sc| {
        for (b, band) in mid.chunks_mut(per * tw_ * 4).enumerate() {
            let across = &across;
            sc.spawn(move || band.chunks_exact_mut(tw_ * 4).enumerate().for_each(|(i, out)| across(b * per + i, out)));
        }
    });
    let ys = spans(img.h, th);
    let mut px = vec![0u8; tw_ * th_ * 4];
    let down = |y: usize, out: &mut [u8], acc: &mut [f32]| {
        let (y0, ws) = &ys[y];
        acc.iter_mut().for_each(|v| *v = 0.0);
        for (j, wgt) in ws.iter().enumerate() {
            for (a, v) in acc.iter_mut().zip(&mid[(y0 + j) * tw_ * 4..(y0 + j + 1) * tw_ * 4]) {
                *a += v * wgt;
            }
        }
        for (o, v) in out.iter_mut().zip(acc.iter()) {
            *o = v.round().clamp(0.0, 255.0) as u8;
        }
    };
    let per = th_.div_ceil(cores).max(1);
    std::thread::scope(|sc| {
        for (b, band) in px.chunks_mut(per * tw_ * 4).enumerate() {
            let down = &down;
            sc.spawn(move || {
                let mut acc = vec![0f32; tw_ * 4];
                band.chunks_exact_mut(tw_ * 4).enumerate().for_each(|(i, out)| down(b * per + i, out, &mut acc));
            });
        }
    });
    Image { w: tw, h: th, px }
}

/// A small sample of a ground, for its chip: a rounded square of `size` centred on (cx, cy).
pub fn swatch(pm: &mut PixmapMut, cx: f32, cy: f32, size: f32, kind: u8, alpha: f32) {
    let (x, y, r) = (cx - size / 2.0, cy - size / 2.0, size * 0.28);
    let Some(path) = rrect(x, y, size, size, r) else { return };
    let a = (alpha.clamp(0.0, 1.0) * 255.0) as u8;
    let col = |c: u32| tiny_skia::Color::from_rgba8(c as u8, (c >> 8) as u8, (c >> 16) as u8, a);
    match fill_of(kind, theme() == 1) {
        Fill::Grad(c0, c1) => {
            // (the buffer is BGRA: `col` swaps red and blue, as `paint` does)
            let stops = vec![tiny_skia::GradientStop::new(0.0, col(c0)), tiny_skia::GradientStop::new(1.0, col(c1))];
            if let Some(shader) = tiny_skia::LinearGradient::new((x, y).into(), (x + size, y + size).into(), stops, tiny_skia::SpreadMode::Pad, tiny_skia::Transform::identity()) {
                let p = tiny_skia::Paint { shader, anti_alias: true, ..Default::default() };
                pm.fill_path(&path, &p, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
            }
        }
        Fill::Flat(c) => fill_rrect(pm, x, y, size, size, r, c, a),
        _ => {
            // (none: four squares, light and grey, as see-through is shown everywhere)
            fill_rrect(pm, x, y, size, size, r, 0xf6f7f9, a);
            let (h, e) = (size / 2.0, size * 0.14);
            fill_rect(pm, x + h, y + e, h - e, h - e, 0xc3c8d0, a);
            fill_rect(pm, x + e, y + h, h - e, h - e, 0xc3c8d0, a);
        }
    }
    stroke_rrect(pm, x, y, size, size, r, 1.0, layer(), (la(70) as f32 * alpha.clamp(0.0, 1.0)) as u8);
}

/// How the result shows in the overlay (see the top of this file).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
    /// Around the selection, pixel for pixel: the picture stays where it is.
    Around,
    /// All of it made smaller, drawn in this rectangle.
    Whole(R),
}

/// The backdrop as the overlay shows it, worked out once while nothing about it changes.
pub struct Kept {
    key: u64,
    /// Around: the ground with the shadow, the size of the result. Whole: the result, smaller.
    pub img: Image,
    spec: Spec,
    /// Around a freeform area: the picture's own shape (the selection's size).
    mask: Option<Vec<u8>>,
}

impl Overlay {
    /// How many pixels of what goes out make one unit: the screen's scaling, times how much
    /// larger than shown a picture marked up again is (for the corners and the shadow: they
    /// look on the screen as on any capture).
    fn back_scale(&self) -> f32 {
        self.scale * self.laid_whole().map(|(_, kx, _)| kx).unwrap_or(1.0)
    }

    /// How a picture of w x h that goes out lies on the backdrop `c`: its margin by the
    /// screen's scaling alone (`spec_at`), its corners and shadow as they look.
    fn back_spec(&self, c: Choice, w: u32, h: u32) -> Spec {
        spec_at(c.pad, w, h, self.scale, self.back_scale())
    }

    /// Whether what goes out has see-through pixels of its own, that a backdrop lays by their
    /// alpha: a freeform area, a see-through picture marked up again.
    fn see_through(&self) -> bool {
        self.shaped() || self.laid_clear()
    }

    /// The selection is a window that was picked by a click on it while it was lit, and such
    /// captures are given their shadow (Settings > Capture): how round its corners are, in
    /// pixels. None for every other area, and with a backdrop, which has a shadow of its own.
    pub fn win_shadow(&self) -> Option<f32> {
        if !WIN_SHADOW || self.backdrop.is_some() || self.shape.is_some() || self.laid.is_some() || !crate::config::get().window_shadow {
            return None;
        }
        let s = self.sel.filter(|s| self.win_pick == Some(*s))?;
        Some(self.win_round.iter().find(|(r, _)| *r == s).map(|(_, v)| *v).unwrap_or(0.0))
    }

    /// Whether the picture that goes out (`picture(true)`) has see-through pixels: a freeform
    /// area without a backdrop, a see-through backdrop, a window with its shadow. Such a
    /// picture is copied and saved as a PNG with alpha, and laid on white for whatever has no
    /// use for see-through pixels (`output::on_white`).
    /// A picture marked up again that has see-through pixels keeps them (laid.rs).
    pub fn clear(&self) -> bool {
        match self.backdrop {
            Some(c) => c.kind == CLEAR,
            None => self.see_through() || self.win_shadow().is_some(),
        }
    }

    /// The picture as it goes out: on its backdrop when one is chosen, with its shadow when it
    /// is a window that gets one, else as it is. (One that would take more than the budget is
    /// given back plain: what goes out from a host is made by `picture_out`, which says so.)
    pub(super) fn dressed(&self, img: Image) -> Image {
        self.dress(img).unwrap_or_else(|img| img)
    }

    /// The same, or the plain picture back when its backdrop (or shadow) would take more than
    /// the budget (`fits`) or the memory is not there.
    fn dress(&self, img: Image) -> Result<Image, Image> {
        let made = if let Some(c) = self.backdrop {
            let s = self.back_spec(c, img.w, img.h);
            frame(&img, self.see_through(), &s, fill_of(c.kind, theme() == 1))
        } else {
            match self.win_shadow() {
                Some(r) => window(&img, r, self.scale),
                None => return Ok(img),
            }
        };
        made.ok_or(img)
    }

    /// What goes out (copied, saved, pinned, printed): `picture(true)`, made once. None when
    /// there is no picture, or its backdrop would take more than the budget: then nothing goes
    /// out and the picture stays open, to be told so (`TOO_LARGE`) and given a smaller margin.
    pub fn picture_out(&self) -> Option<Image> {
        self.dress(self.picture_bare(true)?).ok()
    }

    /// How much larger than the area the picture that goes out is on every side, in pixels:
    /// the backdrop's margin, the room for a window's shadow. 0 for a plain capture.
    pub fn outset(&self) -> i32 {
        let Some(s) = self.sel else { return 0 };
        if self.laid.is_some() {
            return 0;
        }
        let (w, h) = ((s.r.min(self.shot.w) - s.l.max(0)).max(0) as u32, (s.b.min(self.shot.h) - s.t.max(0)).max(0) as u32);
        match (self.backdrop, self.win_shadow()) {
            (Some(c), _) => pad_px(c.pad, w, h, self.scale) as i32,
            (None, Some(r)) => window_spec(r, self.scale).pad as i32,
            _ => 0,
        }
    }

    /// Backdrop, the command: on with the choice used last, or off again.
    pub fn backdrop_toggle(&mut self) {
        self.backdrop = match self.backdrop {
            Some(_) => None,
            None => Some(Choice::last()),
        };
        self.back_changed();
    }

    /// A ground was picked from the choices: it is the backdrop (and the one used next time);
    /// picked again while it is on, the backdrop goes.
    pub fn backdrop_pick(&mut self, kind: u8) {
        let kind = kind.min(KINDS - 1);
        if self.backdrop.map(|c| c.kind) == Some(kind) {
            self.backdrop = None;
        } else {
            self.backdrop = Some(Choice { kind, pad: Choice::last().pad });
            if crate::config::get().backdrop != kind {
                crate::config::update(|c| c.backdrop = kind);
            }
        }
        self.back_changed();
    }

    /// The margin's chip: the next of small, medium and large (kept for next time); with no
    /// backdrop on, the one used last comes on with it.
    pub fn backdrop_pad_next(&mut self) {
        let last = Choice::last();
        let pad = (self.backdrop.map(|c| c.pad).unwrap_or(last.pad) + 1) % 3;
        crate::config::update(|c| c.backdrop_pad = pad);
        self.backdrop = Some(Choice { kind: self.backdrop.map(|c| c.kind).unwrap_or(last.kind), pad });
        self.back_changed();
    }

    /// The margin in use, or the one a backdrop would come on with, by its name.
    pub(super) fn back_pad_word(&self) -> &'static str {
        PADS[self.backdrop.map(|c| c.pad).unwrap_or_else(|| Choice::last().pad).min(2) as usize]
    }

    fn back_changed(&mut self) {
        *self.back_kept.borrow_mut() = None;
        self.inval = Some(self.bounds());
    }

    /// Opens Backdrop's choices and keeps them open (its key): on the ring, opened first if it
    /// is away, or in the toolbar's row; the keys are on the choice in use.
    pub fn backdrop_open(&mut self) {
        if !BACKDROPS || self.back_area().is_none() || self.count.is_some() {
            return;
        }
        if self.ring_mode() {
            if !self.ring_live() {
                let (x, y) = self.mouse;
                let s = self.sel.unwrap_or(R { l: x, t: y, r: x, b: y });
                let at = if s.has(x, y) { (x, y) } else { ((s.l + s.r) / 2, (s.t + s.b) / 2) };
                self.open_ring(at.0, at.1);
            }
            self.ring_secs(Btn::Backdrop, true);
        } else {
            self.row_peek = None;
            if self.row_cmd != Some(Btn::Backdrop) {
                self.row_open = Glide::at(0.0);
            }
            (self.row_cmd, self.cmd_sticky, self.cmd_dwell) = (Some(Btn::Backdrop), true, None);
        }
        self.chips_focus(self.backdrop.map(|c| c.kind).unwrap_or(Choice::last().kind) as usize);
    }

    /// The part of the selection that is a picture (kept to the screen), and the size of what
    /// goes out before its backdrop. Any area of a pixel or more has one: the choices, the
    /// result shown and what goes out all go by this (a sliver 3 pixels wide shows the backdrop
    /// it goes out with).
    fn back_area(&self) -> Option<(R, u32, u32)> {
        let s = self.sel?;
        let s = R { l: s.l.clamp(0, self.shot.w), t: s.t.clamp(0, self.shot.h), r: s.r.clamp(0, self.shot.w), b: s.b.clamp(0, self.shot.h) };
        if s.w() < 1 || s.h() < 1 {
            return None;
        }
        let (w, h) = self.laid_whole().map(|(p, _, _)| (p.full.w, p.full.h)).unwrap_or((s.w() as u32, s.h() as u32));
        Some((s, w, h))
    }

    /// How the backdrop shows now; None while it does not: none chosen, the area still being
    /// drawn or resized, or (where it would be shown smaller) something being drawn.
    pub fn back_view(&self) -> Option<(Choice, View)> {
        if self.words.is_some() || self.text || self.video || self.count.is_some() || matches!(self.drag, Drag::New { .. } | Drag::Lasso | Drag::Resize { .. }) {
            return None;
        }
        let (c, v) = self.back_geom()?;
        // (shown smaller, the marks are part of the picture shown: while one is being made or
        // changed the plain picture is there, at its own size, under the pointer)
        if matches!(v, View::Whole(_)) && (self.tool != Tool::None || !matches!(self.drag, Drag::None) || self.typing.is_some() || self.selected.is_some() || self.cur.is_some() || self.cur_blur.is_some() || self.cur_pen.is_some() || self.dropper) {
            return None;
        }
        Some((c, v))
    }

    /// Where the backdrop chosen shows, whatever is being done: around the selection, or all of
    /// it smaller, in a rectangle.
    fn back_geom(&self) -> Option<(Choice, View)> {
        let c = self.backdrop?;
        let (s, w, h) = self.back_area()?;
        let p = self.back_spec(c, w, h).pad as i32;
        let m = self.monitor_of(s);
        let same = (w as i32, h as i32) == (s.w(), s.h());
        if same && s.l - p >= m.l && s.t - p >= m.t && s.r + p <= m.r && s.b + p <= m.b {
            return Some((c, View::Around));
        }
        // (as large as it is shown: by how much the picture is, times what makes it fit)
        let d = s.w() as f64 / w as f64;
        let (gw, gh) = ((w as i32 + 2 * p) as f64 * d, (h as i32 + 2 * p) as f64 * d);
        let (cx, cy) = ((s.l + s.r) as f64 / 2.0, (s.t + s.b) as f64 / 2.0);
        let fits = cx - gw / 2.0 >= m.l as f64 && cy - gh / 2.0 >= m.t as f64 && cx + gw / 2.0 <= m.r as f64 && cy + gh / 2.0 <= m.b as f64;
        let f = if fits { 1.0 } else { (s.w() as f64 / gw).min(s.h() as f64 / gh).min(1.0) };
        let (tw, th) = (((gw * f).round() as i32).max(1), ((gh * f).round() as i32).max(1));
        let (l, t) = ((cx - tw as f64 / 2.0).round() as i32, (cy - th as f64 / 2.0).round() as i32);
        Some((c, View::Whole(R { l, t, r: l + tw, b: t + th })))
    }

    /// What the backdrop covers on the overlay, for what is painted again.
    pub(super) fn back_extent(&self) -> Option<R> {
        let (c, v) = self.back_view()?;
        match v {
            View::Whole(r) => Some(r),
            View::Around => {
                let (s, w, h) = self.back_area()?;
                let p = self.back_spec(c, w, h).pad as i32;
                Some(R { l: s.l - p, t: s.t - p, r: s.r + p, b: s.b + p })
            }
        }
    }

    /// Where what goes out shows on the overlay, when that is not at its own size where it
    /// lies: the result shown smaller, or a picture marked up again that is shown smaller. The
    /// card's flight starts there, from what was seen (what goes out keeps its full size).
    /// None where it shows at its own size.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn shown_out(&self) -> Option<R> {
        if let Some((_, View::Whole(r))) = self.back_geom() {
            return Some(r);
        }
        self.laid_whole().map(|(p, _, _)| p.rect)
    }

    /// The ground as the overlay shows it: see-through is shown as light squares.
    fn back_fill(&self, c: Choice) -> Fill {
        match fill_of(c.kind, theme() == 1) {
            Fill::Clear => Fill::Checker((8.0 * self.scale).round().max(2.0) as u32),
            f => f,
        }
    }

    /// The picture of the backdrop for the view `v`, kept until something about it changes.
    fn back_picture(&self, c: Choice, v: View) -> Option<std::rc::Rc<Kept>> {
        use std::hash::{Hash, Hasher};
        let (s, w, h) = self.back_area()?;
        let mut hs = std::collections::hash_map::DefaultHasher::new();
        (c.kind, c.pad, w, h, theme(), (self.back_scale() * 100.0) as i32).hash(&mut hs);
        if let Some(pts) = &self.shape {
            for (x, y) in pts {
                (x.to_bits(), y.to_bits()).hash(&mut hs);
            }
        }
        match v {
            View::Around => 0u8.hash(&mut hs),
            // (shown smaller, the marks and the picture itself are in it)
            View::Whole(r) => (1u8, r.w(), r.h(), s.l, s.t, self.marks_key(), self.privates.len()).hash(&mut hs),
        }
        let key = hs.finish();
        if let Some(k) = self.back_kept.borrow().as_ref().filter(|k| k.key == key) {
            return Some(k.clone());
        }
        let sp = self.back_spec(c, w, h);
        let fill = self.back_fill(c);
        let kept = match v {
            View::Around => {
                // (the shape of a freeform area; a see-through picture marked up again has its
                // own alpha for one)
                let mask = self.outline().and_then(|pts| outline_cover(&pts, -(s.l as f32), -(s.t as f32), w, h)).or_else(|| self.laid_alpha());
                Kept { key, img: ground(w, h, mask.as_deref(), &sp, fill)?, spec: sp, mask }
            }
            View::Whole(r) => {
                // (made at the size the picture is seen, not at the size it goes out: a long
                // page shown smaller costs what the screen shows of it)
                let (bare, d) = match self.laid_seen() {
                    Some(seen) => seen,
                    None => (self.picture_bare(true)?, 1.0),
                };
                let whole = frame(&bare, self.see_through(), &spec_scaled(&sp, d), fill)?;
                Kept { key, img: smaller(&whole, r.w() as u32, r.h() as u32), spec: sp, mask: None }
            }
        };
        let kept = std::rc::Rc::new(kept);
        *self.back_kept.borrow_mut() = Some(kept.clone());
        Some(kept)
    }

    /// Whether the whole result is shown smaller now: then the picture at its own size and
    /// what is drawn on it are not painted (they are in the result shown).
    pub(super) fn back_whole(&self) -> bool {
        matches!(self.back_view(), Some((_, View::Whole(_))))
    }

    /// Whether the backdrop is drawn around the selection now: then the frame's own line is
    /// left out (its handles stay), and a freeform area is not dimmed outside its outline.
    pub(super) fn back_around(&self) -> bool {
        matches!(self.back_view(), Some((_, View::Around)))
    }

    /// Draws the backdrop into the frame, inside `clip`: after the picture and what is drawn
    /// on it, before the frame's handles and the menus.
    pub(super) fn back_paint(&self, frame: &mut [u8], clip: R) {
        let Some((c, v)) = self.back_view() else { return };
        let Some(kept) = self.back_picture(c, v) else { return };
        let (fw, fh) = (self.shot.w, self.shot.h);
        let clip = R { l: clip.l.clamp(0, fw), t: clip.t.clamp(0, fh), r: clip.r.clamp(0, fw), b: clip.b.clamp(0, fh) };
        let (kw, kh) = (kept.img.w as i32, kept.img.h as i32);
        // (a run of the kept picture's row `ky`, from the overlay's x0 to x1, laid at (x0, y))
        let at = |x: i32, y: i32| ((y * fw + x) * 4) as usize;
        match v {
            View::Whole(r) => {
                // (the picture at its own size has made way: `compose` left the dimmed screen
                // in the area, and drew no marks on it)
                for y in r.t.max(clip.t)..(r.t + kh).min(r.b).min(clip.b) {
                    let (x0, x1) = (r.l.max(clip.l), (r.l + kw).min(r.r).min(clip.r));
                    if x1 > x0 {
                        let k = (((y - r.t) * kw + (x0 - r.l)) * 4) as usize;
                        frame[at(x0, y)..at(x1, y)].copy_from_slice(&kept.img.px[k..k + ((x1 - x0) * 4) as usize]);
                    }
                }
            }
            View::Around => {
                let Some((s, w, h)) = self.back_area() else { return };
                let p = kept.spec.pad as i32;
                if (kw, kh) != (s.w() + 2 * p, s.h() + 2 * p) {
                    return;
                }
                let (ol, ot) = (s.l - p, s.t - p);
                let copy = |frame: &mut [u8], y: i32, x0: i32, x1: i32| {
                    let (x0, x1) = (x0.max(clip.l), x1.min(clip.r));
                    if x1 > x0 {
                        let k = (((y - ot) * kw + (x0 - ol)) * 4) as usize;
                        frame[at(x0, y)..at(x1, y)].copy_from_slice(&kept.img.px[k..k + ((x1 - x0) * 4) as usize]);
                    }
                };
                // (one pixel of the picture, `a` of 255 of it kept, the ground under the rest)
                let mix = |frame: &mut [u8], x: i32, y: i32, a: u32| {
                    if a >= 255 || x < clip.l || x >= clip.r {
                        return;
                    }
                    let (i, k) = (at(x, y), (((y - ot) * kw + (x - ol)) * 4) as usize);
                    for n in 0..3 {
                        frame[i + n] = ((frame[i + n] as u32 * a + kept.img.px[k + n] as u32 * (255 - a) + 127) / 255) as u8;
                    }
                };
                let rc = (kept.spec.radius.ceil() as i32).min(s.w() / 2).min(s.h() / 2);
                for y in ot.max(clip.t)..(ot + kh).min(clip.b) {
                    if y < s.t || y >= s.b {
                        copy(frame, y, ol, ol + kw);
                        continue;
                    }
                    copy(frame, y, ol, s.l);
                    copy(frame, y, s.r, ol + kw);
                    let py = (y - s.t) as u32;
                    if let Some(m) = &kept.mask {
                        for x in s.l.max(clip.l)..s.r.min(clip.r) {
                            let px = (x - s.l) as u32;
                            let a = m[(py * w + px) as usize] as f32 * cover(px, py, w, h, kept.spec.radius);
                            mix(frame, x, y, a.round() as u32);
                        }
                    } else if (y - s.t) < rc || (s.b - 1 - y) < rc {
                        for x in (s.l..s.l + rc).chain(s.r - rc..s.r) {
                            mix(frame, x, y, (cover((x - s.l) as u32, py, w, h, kept.spec.radius) * 255.0).round() as u32);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: R = R { l: 0, t: 0, r: 1600, b: 1000 };
    const SEL: R = R { l: 400, t: 250, r: 1000, b: 650 };

    fn shot() -> Shot {
        Shot { x: 0, y: 0, w: 1600, h: 1000, px: (0..1600 * 1000).flat_map(|i| [(i % 251) as u8, (i / 1600 % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() }
    }

    fn pic(w: u32, h: u32) -> Image {
        Image { w, h, px: (0..w * h).flat_map(|i| [(i % 199) as u8, 255 - (i / w % 211) as u8, ((i * 3) % 233) as u8, 255]).collect() }
    }

    fn drag(o: &mut Overlay, s: R) {
        o.lbutton_down(s.l, s.t);
        o.mouse_move((s.l + s.r) / 2, (s.t + s.b) / 2);
        o.mouse_move(s.r, s.b);
        o.lbutton_up(s.r, s.b);
    }

    fn ov(wins: Vec<R>) -> Overlay {
        Overlay::new(shot(), 1.0, false, None, wins, vec![SCREEN], COLORS[0], 5.0)
    }

    fn at(img: &Image, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * img.w + x) * 4) as usize;
        [img.px[i], img.px[i + 1], img.px[i + 2], img.px[i + 3]]
    }

    #[test]
    fn each_margin_makes_the_picture_that_much_larger_on_every_side() {
        // (a part of the shorter side: 4, 8, 14 per cent)
        assert_eq!([0, 1, 2].map(|p| pad_px(p, 800, 600, 1.0)), [24, 48, 84]);
        // (and never less than 12, 24, 40 units: a small picture, and one at 200 %)
        assert_eq!([0, 1, 2].map(|p| pad_px(p, 100, 100, 1.0)), [12, 24, 40]);
        assert_eq!([0, 1, 2].map(|p| pad_px(p, 100, 100, 2.0)), [24, 48, 80]);
        let img = pic(800, 600);
        for (pad, p) in [(0u8, 24u32), (1, 48), (2, 84)] {
            for kind in 0..KINDS {
                let out = frame(&img, false, &spec(pad, 800, 600, 1.0), fill_of(kind, false)).unwrap();
                assert_eq!((out.w, out.h), (800 + 2 * p, 600 + 2 * p), "{} {}", NAMES[kind as usize], PADS[pad as usize]);
            }
        }
    }

    #[test]
    fn the_picture_keeps_every_pixel_and_its_corners_are_round() {
        let img = pic(800, 600);
        let s = spec(1, 800, 600, 1.0);
        let p = s.pad;
        let plain = ground(800, 600, None, &s, fill_of(0, false)).unwrap();
        let out = frame(&img, false, &s, fill_of(0, false)).unwrap();
        // (solid everywhere on a gradient)
        assert!(out.px.chunks_exact(4).all(|q| q[3] == 255));
        // (inside the rounding: the picture's own pixels, at their place)
        for (x, y) in [(400, 300), (0, 300), (799, 300), (400, 0), (400, 599), (12, 12), (790, 590)] {
            assert_eq!(at(&out, x + p, y + p)[..3], at(&img, x, y)[..3], "({x}, {y})");
        }
        // (the very corners: the ground, not the picture)
        for (x, y) in [(0, 0), (799, 0), (0, 599), (799, 599)] {
            assert_eq!(at(&out, x + p, y + p), at(&plain, x + p, y + p), "corner ({x}, {y})");
        }
        // (along the rounding: something of both)
        assert!(cover(2, 3, 800, 600, s.radius) > 0.0 && cover(2, 3, 800, 600, s.radius) < 1.0);
        assert_eq!(cover(0, 0, 800, 600, s.radius), 0.0);
        assert_eq!(cover(10, 10, 800, 600, s.radius), 1.0);
    }

    #[test]
    fn the_shadow_is_soft_lies_under_the_picture_and_ends_inside_the_margin() {
        let img = pic(800, 600);
        for pad in 0..3u8 {
            let s = spec(pad, 800, 600, 1.0);
            let p = s.pad;
            let out = frame(&img, false, &s, Fill::Clear).unwrap();
            // (the picture is solid, its corner see-through but for the shadow under it)
            assert_eq!(at(&out, p + 400, p + 300)[3], 255);
            assert!(at(&out, p, p)[3] < 120, "{:?}", at(&out, p, p));
            // (just under the picture: shadow, black, neither solid nor nothing; darker than
            // just above it, since it lies a little below)
            let under = at(&out, p + 400, p + 600 + 1);
            let above = at(&out, p + 400, p - 2);
            assert!(under[3] > 20 && under[3] < 128 && under[..3] == [0, 0, 0], "{under:?}");
            assert!(above[3] < under[3], "{above:?} {under:?}");
            // (it fades away from the picture, and is gone at the edge of what goes out)
            let further = at(&out, p + 400, p + 600 + p / 2);
            assert!(further[3] < under[3]);
            for (x, y) in [(0, 0), (out.w - 1, 0), (0, out.h - 1), (out.w - 1, out.h - 1), (out.w / 2, 0), (0, out.h / 2), (out.w / 2, out.h - 1)] {
                assert!(at(&out, x, y)[3] <= 3, "pad {pad} at ({x}, {y}): {:?}", at(&out, x, y));
            }
        }
    }

    #[test]
    fn a_freeform_area_casts_the_shadow_of_its_own_shape() {
        // (the left half of the picture is the shape)
        let mut img = pic(400, 300);
        for (i, q) in img.px.chunks_exact_mut(4).enumerate() {
            if i % 400 >= 200 {
                q.copy_from_slice(&[255, 255, 255, 0]);
            }
        }
        let s = spec(1, 400, 300, 1.0);
        let p = s.pad;
        let out = frame(&img, true, &s, Fill::Clear).unwrap();
        assert_eq!(at(&out, p + 100, p + 150)[3], 255);
        // (just right of the shape's edge: its shadow; far right, where the rectangle would
        // still be: nothing)
        let near = at(&out, p + 203, p + 150)[3];
        assert!(near > 10 && near < 128, "{near}");
        assert_eq!(at(&out, p + 380, p + 150)[3], 0);
        // (on a gradient the same picture is solid all over)
        assert!(frame(&img, true, &s, fill_of(2, false)).unwrap().px.chunks_exact(4).all(|q| q[3] == 255));
    }

    #[test]
    fn a_window_gets_its_own_corners_and_a_shadow_on_nothing() {
        let img = pic(640, 480);
        let out = window(&img, 8.0, 1.0).unwrap();
        let p = window_spec(8.0, 1.0).pad;
        assert_eq!((out.w, out.h), (640 + 2 * p, 480 + 2 * p));
        assert_eq!(at(&out, p + 320, p + 240), at(&img, 320, 240));
        assert!(at(&out, p, p)[3] < 120);
        assert_eq!(at(&out, p + 8, p + 8)[3], 255);
        assert!(at(&out, p + 320, p + 480 + 2)[3] > 20);
        assert!(at(&out, 0, 0)[3] <= 3 && at(&out, out.w / 2, out.h - 1)[3] <= 3);
        // (a square window, as on Windows 10: every pixel of it, to the corner)
        let sq = window(&img, 0.0, 1.0).unwrap();
        assert_eq!(at(&sq, p, p), at(&img, 0, 0));
    }

    #[test]
    fn a_picture_shown_smaller_keeps_its_average() {
        let img = Image { w: 400, h: 200, px: (0..400 * 200).flat_map(|i| if i % 2 == 0 { [0, 0, 0, 255] } else { [200, 100, 50, 255] }).collect() };
        let small = smaller(&img, 300, 150);
        assert_eq!((small.w, small.h), (300, 150));
        let mean = |im: &Image, k: usize| im.px.chunks_exact(4).map(|q| q[k] as f64).sum::<f64>() / (im.w * im.h) as f64;
        for k in 0..3 {
            assert!((mean(&img, k) - mean(&small, k)).abs() < 1.0);
        }
        assert!(smaller(&img, 400, 200).px == img.px);
    }

    #[test]
    fn backdrop_goes_on_with_the_choice_used_last_and_off_again() {
        let mut o = ov(Vec::new());
        drag(&mut o, SEL);
        assert_eq!(o.backdrop, None, "every capture starts without one");
        // (the first time: the first gradient, medium)
        assert_eq!(o.click(Btn::Backdrop), Action::None);
        assert_eq!(o.backdrop, Some(Choice { kind: 0, pad: 1 }));
        assert_eq!(o.click(Btn::Backdrop), Action::None);
        assert_eq!(o.backdrop, None);
        // (a ground and a margin chosen are kept, for this capture and the next)
        o.click(Btn::Back(4));
        o.click(Btn::BackPad);
        assert_eq!(o.backdrop, Some(Choice { kind: 4, pad: 2 }));
        assert_eq!((crate::config::get().backdrop, crate::config::get().backdrop_pad), (4, 2));
        let mut next = ov(Vec::new());
        drag(&mut next, SEL);
        assert_eq!(next.backdrop, None);
        next.click(Btn::Backdrop);
        assert_eq!(next.backdrop, Some(Choice { kind: 4, pad: 2 }));
        // (the ground in use picked again takes the backdrop off; the margin goes round)
        next.click(Btn::Back(4));
        assert_eq!(next.backdrop, None);
        next.click(Btn::BackPad);
        assert_eq!(next.backdrop, Some(Choice { kind: 4, pad: 0 }));
        next.click(Btn::BackPad);
        assert_eq!(next.backdrop.map(|c| c.pad), Some(1));
        // (none of it took the picture)
        assert!(next.sel.is_some() && next.pending == Action::None);
    }

    #[test]
    fn the_choices_open_as_the_seconds_do_and_the_keys_go_through_them() {
        assert!(chipped(Btn::Backdrop) && !trio(Btn::Backdrop));
        let all = chips(Btn::Backdrop);
        assert_eq!(all.len(), KINDS as usize + 1);
        assert!(all.iter().all(|b| chip(*b)) && all.last() == Some(&Btn::BackPad));
        // The toolbar: its key opens the row, the keys on the first ground.
        let mut o = ov(Vec::new());
        drag(&mut o, SEL);
        assert!(o.layout().unwrap().items.iter().any(|(b, _)| *b == Btn::Backdrop));
        assert_eq!(o.key_down(Key::Letter(b'B'), true, false), Action::None);
        assert_eq!((o.row_cmd, o.chip_focus), (Some(Btn::Backdrop), Some(0)));
        o.tick();
        let row = o.row_layout().expect("the row of choices");
        assert_eq!(row.items.iter().map(|(b, _)| *b).collect::<Vec<_>>(), all);
        o.key_down(Key::Right, false, false);
        o.key_down(Key::Right, false, false);
        assert_eq!(o.chip_focus, Some(2));
        o.key_down(Key::Left, false, false);
        assert_eq!(o.key_down(Key::Enter, false, false), Action::None);
        assert_eq!(o.backdrop.map(|c| c.kind), Some(1));
        assert_eq!(o.row_cmd, Some(Btn::Backdrop), "the choices stay for the next one");
        // (Left from the first goes round to the margin; Enter there takes the next margin)
        o.key_down(Key::Left, false, false);
        o.key_down(Key::Left, false, false);
        assert_eq!(o.chip_focus, Some(KINDS as usize));
        o.key_down(Key::Enter, false, false);
        assert_eq!(o.backdrop, Some(Choice { kind: 1, pad: 2 }));
        assert_eq!(o.key_down(Key::Esc, false, false), Action::None);
        assert_eq!((o.row_cmd, o.sel.is_some()), (None, true));
        // (opened again, the keys are on the ground in use)
        o.key_down(Key::Letter(b'B'), true, false);
        assert_eq!(o.chip_focus, Some(1));
        // The rings: Backdrop stands right before the three in red, opens its arc, and a
        // click on it keeps the ring.
        for kind in [radial::Kind::One, radial::Kind::Two] {
            let mut o = ov(Vec::new());
            o.ring_kind = Some(kind);
            drag(&mut o, SEL);
            o.rbutton_up(700, 450);
            let acts = o.ring_acts(kind);
            let i = acts.iter().position(|b| *b == Btn::Backdrop).expect("Backdrop on the ring");
            // (Backdrop stands just before the red ones; without Delay capture, a scrolling
            // capture may stand among them on the Mac, so only the last three are sure there)
            if DELAYS {
                assert!(trio(acts[i + 1]), "{:?}", acts[i + 1]);
                assert_eq!(acts.iter().rev().take(4).rev().copied().collect::<Vec<_>>(), vec![Btn::Delay, Btn::Record, Btn::Gif, Btn::Close]);
            } else {
                assert_eq!(acts.iter().rev().take(3).rev().copied().collect::<Vec<_>>(), vec![Btn::Record, Btn::Gif, Btn::Close], "{acts:?}");
            }
            o.key_down(Key::Letter(b'B'), true, false);
            assert_eq!(o.chips_of(), Some(Btn::Backdrop));
            o.key_down(Key::Right, false, false);
            assert_eq!(o.key_down(Key::Enter, false, false), Action::None);
            assert!(o.backdrop.is_some() && o.ring_live(), "{kind:?}");
        }
        // (most used first moves it as the others, never the three in red or Close)
        let v = vec![Btn::Copy, Btn::Save, Btn::Backdrop, Btn::Delay, Btn::Record, Btn::Gif, Btn::Close];
        assert_eq!(radial::by_rank(v, &["backdrop".to_string()]), vec![Btn::Backdrop, Btn::Copy, Btn::Save, Btn::Delay, Btn::Record, Btn::Gif, Btn::Close]);
    }

    #[test]
    fn what_goes_out_wears_the_backdrop_with_the_marks_under_its_rounding() {
        let mut o = ov(Vec::new());
        drag(&mut o, SEL);
        o.marks.push(Mark::Arrow(Arrow::new(450.0, 300.0, 700.0, 500.0, COLORS[0], 5.0)));
        // (one that reaches the very corner of the area)
        o.marks.push(Mark::Arrow(Arrow::new(600.0, 400.0, 401.0, 251.0, COLORS[2], 9.0)));
        let (bare, plain) = (o.picture_bare(true).unwrap(), o.picture_bare(false).unwrap());
        assert!(bare.px != plain.px);
        for pad in 0..3u8 {
            o.backdrop = Some(Choice { kind: 1, pad });
            let p = pad_px(pad, 600, 400, 1.0);
            assert_eq!(o.outset(), p as i32);
            let out = o.picture(true).unwrap();
            assert_eq!((out.w, out.h), (600 + 2 * p, 400 + 2 * p));
            // (the marks are on it: every pixel inside the rounding is the marked picture's)
            let mut same = 0;
            for y in 0..400 {
                for x in 0..600 {
                    if cover(x, y, 600, 400, 10.0) == 1.0 {
                        assert_eq!(at(&out, x + p, y + p)[..3], at(&bare, x, y)[..3]);
                        same += 1;
                    }
                }
            }
            assert!(same > 600 * 400 - 400);
            // (and the mark that reaches the corner is cut by the rounding, as the picture is)
            let ground = ground(600, 400, None, &spec(pad, 600, 400, 1.0), fill_of(1, false)).unwrap();
            assert_eq!(at(&out, p, p), at(&ground, p, p));
            // (what is read, the text of the area, never wears it)
            assert!(o.picture(false).unwrap().px == plain.px);
            assert!(!o.clear());
        }
        // (see-through: a picture with alpha, which the host copies as PNG and on white)
        o.backdrop = Some(Choice { kind: CLEAR, pad: 1 });
        assert!(o.clear());
        let out = o.picture(true).unwrap();
        assert_eq!(at(&out, 0, 0)[3], 0);
        let png = crate::output::encode_png_clear(&out).unwrap();
        let (back, clear) = crate::output::decode_png_clear(&png).unwrap();
        assert!(clear && (back.w, back.h) == (out.w, out.h));
        let white = crate::output::on_white(&out);
        assert_eq!(at(&white, 0, 0), [255, 255, 255, 255]);
    }

    #[test]
    fn a_picture_marked_up_again_wears_it_at_its_full_size() {
        // (larger than the screen: shown smaller, copied whole)
        let img = pic(3000, 1500);
        let mut o = Overlay::with_picture(shot(), img.clone(), SCREEN, 1.0, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
        o.click(Btn::Backdrop);
        let c = o.backdrop.unwrap();
        let out = o.picture(true).unwrap();
        // (the margin is that of the picture's own size: it was shown at about half)
        let p = pad_px(c.pad, 3000, 1500, o.back_scale());
        assert!(o.back_scale() > 1.8);
        assert_eq!((out.w, out.h), (3000 + 2 * p, 1500 + 2 * p));
        assert_eq!(at(&out, p + 1500, p + 700)[..3], at(&img, 1500, 700)[..3]);
        // (it shows smaller, all of it, inside the screen)
        match o.back_view() {
            Some((_, View::Whole(r))) => assert!(r.l >= 0 && r.t >= 0 && r.r <= 1600 && r.b <= 1000 && r.w() > 800, "{r:?}"),
            v => panic!("{v:?}"),
        }
    }

    #[test]
    fn the_overlay_shows_what_goes_out() {
        let mut o = ov(Vec::new());
        o.animate = false;
        drag(&mut o, SEL);
        o.marks.push(Mark::Arrow(Arrow::new(450.0, 300.0, 700.0, 500.0, COLORS[0], 5.0)));
        o.backdrop = Some(Choice { kind: 0, pad: 1 });
        o.mouse_move(1500, 900);
        assert_eq!(o.back_view().map(|v| v.1), Some(View::Around));
        let mut frame = vec![0u8; 1600 * 1000 * 4];
        o.compose(&mut frame, o.bounds());
        let out = o.picture(true).unwrap();
        let p = pad_px(1, 600, 400, 1.0) as i32;
        // (around the area, pixel for pixel: the ground, the shadow, and the picture with its
        // mark; away from the handles, the size's label and the toolbar)
        let mut seen = 0;
        for (x, y) in [(SEL.l - 30, 400), (SEL.l - 5, 500), (SEL.r + 5, 320), (SEL.r + 20, 500), (600, SEL.t - 20), (880, SEL.t - 4), (600, 400), (455, 305), (575, 400), (900, 600)] {
            let i = ((y * 1600 + x) * 4) as usize;
            assert_eq!(frame[i..i + 3], at(&out, (x - SEL.l + p) as u32, (y - SEL.t + p) as u32)[..3], "({x}, {y})");
            seen += 1;
        }
        assert_eq!(seen, 10);
        // (what is painted again reaches all of it)
        let e = o.extent().unwrap();
        assert!(e.l <= SEL.l - p && e.t <= SEL.t - p && e.r >= SEL.r + p && e.b >= SEL.b + p);
        // (while the area is resized it steps aside; and it is back after)
        o.drag = Drag::Resize { mask: 1, orig: SEL };
        assert_eq!(o.back_view(), None);
        o.drag = Drag::None;
        // A whole screen has no room around it: the result shows smaller inside the area,
        // and makes way for the plain picture while something is drawn.
        let mut o = ov(Vec::new());
        o.animate = false;
        drag(&mut o, SCREEN);
        o.backdrop = Some(Choice { kind: 2, pad: 2 });
        let Some((_, View::Whole(r))) = o.back_view() else { panic!("{:?}", o.back_view()) };
        assert!(r.l >= 0 && r.t >= 0 && r.r <= 1600 && r.b <= 1000 && (r.w() == 1600 || r.h() == 1000), "{r:?}");
        let mut frame = vec![0u8; 1600 * 1000 * 4];
        o.compose(&mut frame, o.bounds());
        let small = smaller(&o.picture(true).unwrap(), r.w() as u32, r.h() as u32);
        for (x, y) in [(r.l + 3, r.t + 300), (800, 300), (r.r - 4, 500), (700, r.t + 40)] {
            let i = ((y * 1600 + x) * 4) as usize;
            assert_eq!(frame[i..i + 3], at(&small, (x - r.l) as u32, (y - r.t) as u32)[..3], "({x}, {y})");
        }
        o.tool = Tool::Arrow;
        assert_eq!(o.back_view(), None);
        assert_eq!(o.picture(true).map(|i| i.w), Some(1600 + 2 * pad_px(2, 1600, 1000, 1.0)), "it still goes out with it");
    }

    #[test]
    fn only_a_window_picked_by_a_click_gets_its_shadow() {
        let win = R { l: 300, t: 200, r: 900, b: 700 };
        let pick = || {
            let mut o = ov(vec![win]);
            o.win_round = vec![(win, 8.0)];
            o
        };
        // (off, as it is until it is switched on: the window as it always was)
        let mut o = pick();
        o.mouse_move(500, 400);
        assert_eq!(o.rbutton_up(500, 400), Action::Copy);
        assert_eq!((o.win_shadow(), o.clear(), o.outset()), (None, false, 0));
        assert_eq!(o.picture(true).map(|i| (i.w, i.h)), Some((600, 500)));
        crate::config::update(|c| c.window_shadow = true);
        let p = window_spec(8.0, 1.0).pad;
        // (the right-click copy of a lit window)
        let mut o = pick();
        o.mouse_move(500, 400);
        assert_eq!(o.rbutton_up(500, 400), Action::Copy);
        assert_eq!((o.win_shadow(), o.clear(), o.outset()), (Some(8.0), true, p as i32));
        let out = o.picture(true).unwrap();
        assert_eq!((out.w, out.h), (600 + 2 * p, 500 + 2 * p));
        assert!(at(&out, 0, 0)[3] <= 3 && at(&out, p, p)[3] < 120 && at(&out, p + 300, p + 250)[3] == 255);
        assert!(at(&out, p + 300, p + 500 + 2)[3] > 20);
        // (what is read from it has no shadow)
        assert_eq!(o.picture(false).map(|i| (i.w, i.h)), Some((600, 500)));
        // (a click on the lit window, then Copy from the menu)
        let mut o = pick();
        o.mouse_move(500, 400);
        o.lbutton_down(500, 400);
        o.lbutton_up(500, 400);
        assert_eq!(o.sel, Some(win));
        assert_eq!(o.win_shadow(), Some(8.0));
        // (a backdrop on it wins: its own margin, corners and shadow, and nothing see-through)
        o.backdrop = Some(Choice { kind: 0, pad: 1 });
        assert_eq!((o.win_shadow(), o.clear()), (None, false));
        assert_eq!(o.picture(true).map(|i| i.w), Some(600 + 2 * pad_px(1, 600, 500, 1.0)));
        o.backdrop = None;
        // (nudged, it is an area like any other)
        o.nudge(1, 0);
        assert_eq!(o.win_shadow(), None);
        // (an area dragged, even over the window; the whole screen; a freeform area)
        let mut o = pick();
        drag(&mut o, R { l: 320, t: 220, r: 800, b: 600 });
        assert_eq!((o.win_shadow(), o.clear()), (None, false));
        assert_eq!(o.picture(true).map(|i| (i.w, i.h)), Some((480, 380)));
        let mut o = pick();
        drag(&mut o, R { l: 320, t: 220, r: 800, b: 600 });
        o.menu_pick(Mi::Full);
        assert_eq!(o.sel, Some(SCREEN));
        assert_eq!(o.win_shadow(), None);
        // (a window with no rounding told, as on Windows 10: square, with its shadow)
        let mut o = ov(vec![win]);
        o.mouse_move(500, 400);
        o.rbutton_up(500, 400);
        assert_eq!(o.win_shadow(), Some(0.0));
        crate::config::update(|c| c.window_shadow = false);
    }

    /// A long page marked up again is shown at a sliver of its size: its margin is that of a
    /// picture of its own size, not grown by how much smaller it shows (480 x 60,000 shown 80
    /// times smaller asked for 3,200 pixels on every side, 1.7 GB). And what would still pass
    /// the budget is refused before anything is taken.
    #[test]
    fn a_long_page_gets_a_margin_of_its_size_within_a_budget() {
        // (the audit's pages: Large, at 100 % and at 200 %)
        assert_eq!(pad_px(2, 480, 60_000, 1.0), 67);
        assert_eq!(pad_px(2, 480, 120_000, 2.0), 80);
        assert!(fits(480, 60_000, &spec(2, 480, 60_000, 1.0), false));
        assert!(bytes(480, 120_000, &spec(2, 480, 120_000, 2.0), false).unwrap() < 400 << 20);
        // (the old margin of 3,200 pixels: over the budget, refused before it is made)
        let old = Spec { pad: 3200, ..spec(2, 480, 60_000, 1.0) };
        assert!(!fits(480, 60_000, &old, false));
        assert!(bytes(u32::MAX, u32::MAX, &old, true).is_none());
        // (the least margin grows with the scaling, but not past the picture's shorter side)
        assert_eq!(pad_px(1, 3, 100, 2.0), 24);
        assert_eq!(pad_px(1, 100, 100, 2.0), 48);
        assert_eq!(pad_px(1, 3, 100, 1.0), 24);
        // A page shown about eight times smaller: its margin is its own, and the result shown
        // is made at the size it is seen.
        let img = pic(200, 8000);
        let mut o = Overlay::with_picture(shot(), img.clone(), R { l: 0, t: 0, r: 1600, b: 952 }, 1.0, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
        o.ring = None;
        o.backdrop = Some(Choice { kind: 0, pad: 2 });
        assert!(o.back_scale() > 8.0);
        let out = o.picture_out().expect("what goes out");
        assert_eq!((out.w, out.h), (200 + 80, 8000 + 80));
        assert_eq!(at(&out, 40 + 100, 40 + 4000)[..3], at(&img, 100, 4000)[..3]);
        let Some((c, View::Whole(r))) = o.back_view() else { panic!("{:?}", o.back_view()) };
        let kept = o.back_picture(c, View::Whole(r)).unwrap();
        assert!(kept.img.w <= r.w() as u32 && kept.img.h <= r.h() as u32 && kept.img.h + 2 >= r.h() as u32, "{r:?} {} x {}", kept.img.w, kept.img.h);
    }

    /// A backdrop that would take more than the budget is not made: nothing goes out, and the
    /// picture stays as it was, to be given a smaller margin.
    #[test]
    fn a_backdrop_over_the_budget_leaves_the_picture_open() {
        let img = pic(640, 400);
        let mut o = Overlay::with_picture(shot(), img.clone(), SCREEN, 1.0, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
        let rect = o.sel.unwrap();
        o.backdrop = Some(Choice { kind: 1, pad: 2 });
        assert!(o.picture_out().is_some());
        BUDGET_MADE_UP.with(|b| b.set(Some(1 << 20)));
        assert!(frame(&img, false, &spec(2, 640, 400, 1.0), Fill::Clear).is_none());
        assert!(o.picture_out().is_none(), "made past the budget");
        assert!(o.sel == Some(rect) && o.laid.is_some() && o.backdrop.is_some());
        assert!(o.picture(false).unwrap().px == img.px, "the picture itself is still there");
        // (a smaller margin, or none, goes out again)
        o.backdrop = None;
        assert!(o.picture_out().unwrap().px == img.px);
        BUDGET_MADE_UP.with(|b| b.set(None));
    }

    /// A sliver of a selection (1 to 4 pixels wide) shows the backdrop it goes out with, and so
    /// does a picture shown so much smaller that it is a sliver on the screen.
    #[test]
    fn a_sliver_shows_the_backdrop_it_goes_out_with() {
        for w in [1, 2, 3, 4, 5, 10] {
            let mut o = ov(Vec::new());
            o.animate = false;
            o.ring = None;
            let sel = R { l: 700, t: 400, r: 700 + w, b: 500 };
            o.sel = Some(sel);
            o.key_down(Key::Letter(b'B'), true, false);
            assert!(o.backdrop.is_some() || o.chips_of() == Some(Btn::Backdrop) || o.row_cmd == Some(Btn::Backdrop), "{w}: the choices did not open");
            o.backdrop = Some(Choice { kind: 0, pad: 1 });
            assert_eq!(o.back_view().map(|v| v.1), Some(View::Around), "{w}: not shown");
            let out = o.picture(true).unwrap();
            assert_eq!((out.w, out.h), (w as u32 + 48, 148), "{w}");
            let mut frame = vec![0u8; 1600 * 1000 * 4];
            o.compose(&mut frame, o.bounds());
            // (the margin on the overlay is the margin that goes out)
            for (x, y) in [(700 - 20, 450), (700 + w + 10, 430), (700 - 5, 470), (700 + w + 3, 410)] {
                let i = ((y * 1600 + x) * 4) as usize;
                assert_eq!(frame[i..i + 3], at(&out, (x - 700 + 24) as u32, (y - 400 + 24) as u32)[..3], "{w}: ({x}, {y})");
            }
        }
        // (a picture shown two pixels wide)
        let o = {
            let mut o = Overlay::with_picture(shot(), pic(10, 4000), R { l: 0, t: 0, r: 1600, b: 952 }, 1.0, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
            o.ring = None;
            o.backdrop = Some(Choice { kind: 0, pad: 1 });
            o
        };
        assert!(o.sel.unwrap().w() < 4);
        let Some((c, v @ View::Whole(r))) = o.back_view() else { panic!("{:?}", o.back_view()) };
        assert!(r.w() > o.sel.unwrap().w() && r.h() > 500 && r.l >= 0 && r.t >= 0 && r.r <= 1600 && r.b <= 1000, "{r:?}");
        assert!(o.back_picture(c, v).is_some());
        assert_eq!(o.picture(true).map(|i| (i.w, i.h)), Some((10 + 48, 4000 + 2 * pad_px(1, 10, 4000, 1.0))));
    }

    /// What goes out from the host is made once (`picture_out`), and is what `picture(true)`
    /// gives, byte for byte: a freeform area, a see-through backdrop, a window with its shadow.
    #[test]
    fn what_goes_out_is_made_once_and_is_the_same_picture() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut o = ov(Vec::new());
        drag(&mut o, SEL);
        o.marks.push(Mark::Arrow(Arrow::new(450.0, 300.0, 700.0, 500.0, COLORS[0], 5.0)));
        o.backdrop = Some(Choice { kind: CLEAR, pad: 1 });
        let (a, b) = (o.picture_out().unwrap(), o.picture(true).unwrap());
        assert!(o.clear() && a.px == b.px && (a.w, a.h) == (b.w, b.h));
        o.backdrop = Some(Choice { kind: 3, pad: 0 });
        assert!(o.picture_out().unwrap().px == o.picture(true).unwrap().px);
        let win = R { l: 300, t: 200, r: 900, b: 700 };
        let mut o = ov(vec![win]);
        o.win_round = vec![(win, 8.0)];
        crate::config::update(|c| c.window_shadow = true);
        o.mouse_move(500, 400);
        o.rbutton_up(500, 400);
        let (a, b) = (o.picture_out().unwrap(), o.picture(true).unwrap());
        crate::config::update(|c| c.window_shadow = false);
        assert!(a.px == b.px && a.w == 600 + 2 * window_spec(8.0, 1.0).pad);
    }

    /// A picture marked up again that is shown smaller flies to its card from where it is seen,
    /// at the size it is seen (2400 x 1200 shown at 1200 x 600 started at 2400 x 1200).
    #[test]
    fn a_picture_shown_smaller_flies_from_where_it_is_seen() {
        let area = R { l: 0, t: 0, r: 1200, b: 800 };
        let mut o = Overlay::with_picture(shot(), pic(2400, 1200), area, 1.0, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
        let rect = o.sel.unwrap();
        assert_eq!(rect, R { l: 0, t: 100, r: 1200, b: 700 });
        assert_eq!(o.shown_out(), Some(rect));
        let to = [1300.0, 820.0, 230.0, 115.0];
        let f = crate::ui::thumb::flight(o.shown_out().map(|r| [r.l as f32, r.t as f32, r.w() as f32, r.h() as f32]), (2400, 1200), to, false).unwrap();
        assert_eq!(f.from, [0.0, 100.0, 1200.0, 600.0]);
        assert_eq!(f.at(crate::ui::thumb::FLY_MS as f32), to);
        assert_eq!(o.picture(true).map(|i| (i.w, i.h)), Some((2400, 1200)), "what goes out keeps its size");
        // (with a backdrop: from the result shown smaller, about the picture's middle)
        o.backdrop = Some(Choice { kind: 0, pad: 1 });
        let r = o.shown_out().unwrap();
        assert_eq!(o.back_view().map(|v| v.1), Some(View::Whole(r)));
        assert!(r.l >= rect.l && r.r <= rect.r && r.t >= rect.t && r.b <= rect.b && r.w() > 1000, "{r:?}");
        assert!(((r.l + r.r) / 2 - 600).abs() <= 1 && ((r.t + r.b) / 2 - 400).abs() <= 1, "{r:?}");
        // (an area at its own size flies from where it lies: the host's own place for it)
        let mut plain = ov(Vec::new());
        drag(&mut plain, SEL);
        assert_eq!(plain.shown_out(), None);
        plain.backdrop = Some(Choice { kind: 0, pad: 1 });
        assert_eq!(plain.shown_out(), None);
    }

    /// How long the backdrop takes at 200 % on a 4K screen: a frame of the overlay with it
    /// shown (120 pictures a second leave 8.3 ms), the first frame after it is chosen, and
    /// what goes out (`cargo test --release backdrop_frame_time -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn backdrop_frame_time() {
        let (w, h) = (3840, 2160);
        let ms = |t: std::time::Instant| crate::ui::anim::since(&t).as_secs_f64() * 1000.0;
        for (name, sel, kind) in [("an area, no backdrop (for comparison)", R { l: 600, t: 400, r: 2600, b: 1700 }, 255u8), ("the whole screen, no backdrop (for comparison)", R { l: 0, t: 0, r: w, b: h }, 255), ("an area, around it", R { l: 600, t: 400, r: 2600, b: 1700 }, 0), ("an area, see-through", R { l: 600, t: 400, r: 2600, b: 1700 }, CLEAR), ("the whole screen, shown smaller", R { l: 0, t: 0, r: w, b: h }, 0)] {
            let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() };
            let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
            o.animate = true;
            drag(&mut o, sel);
            let mut frame = vec![0u8; (w * h * 4) as usize];
            o.compose(&mut frame, o.bounds());
            o.key_down(Key::Letter(b'B'), true, false);
            if kind < KINDS {
                o.click(Btn::Back(kind));
            }
            let t0 = crate::ui::anim::now();
            o.compose(&mut frame, o.bounds());
            let first = ms(t0);
            std::thread::sleep(std::time::Duration::from_millis(500));
            o.tick();
            o.take_inval();
            let mut times = Vec::new();
            let row = o.row_layout().map(|r| r.rect).unwrap_or(sel);
            for k in 0..60 {
                // (the pointer along the choices, and Left and Right through them)
                o.mouse_move(row.l + 10 + k * (row.w() - 20).max(1) / 60, (row.t + row.b) / 2);
                if k % 7 == 0 {
                    o.key_down(Key::Right, false, false);
                }
                o.tick();
                let Some(dirty) = o.take_inval() else { continue };
                let t0 = crate::ui::anim::now();
                o.compose(&mut frame, dirty);
                times.push(ms(t0));
            }
            times.sort_by(|a, b| a.total_cmp(b));
            let t0 = crate::ui::anim::now();
            let out = o.picture(true).unwrap();
            let export = ms(t0);
            eprintln!("{name}: first frame {first:.1} ms; then {} frames, median {:.1} ms, 90th {:.1} ms, worst {:.1} ms; what goes out ({} x {}) {export:.1} ms", times.len(), times[times.len() / 2], times[times.len() * 9 / 10], times[times.len() - 1], out.w, out.h);
        }
    }
}
