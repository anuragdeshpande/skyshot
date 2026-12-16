//! The see-through material from Skyfold: what is behind shows through, blurred, under a dark
//! tint with a hairline edge and a soft shadow.

use crate::draw::*;
use tiny_skia::*;

// (the layered-window surface the glass is shown on, on Windows)
#[cfg(windows)]
pub use crate::win::layer::Layer;

const DOWN: usize = 4;

/// A blurred, quarter-size copy of the rectangle (x, y, w, h) of a BGRA image.
pub fn backdrop(src: &[u8], sw: usize, sh: usize, x: i32, y: i32, w: i32, h: i32) -> Option<Pixmap> {
    if w <= 0 || h <= 0 || sw == 0 || sh == 0 {
        return None;
    }
    let (bw, bh) = ((w as usize).div_ceil(DOWN), (h as usize).div_ceil(DOWN));
    let mut a = vec![[0f32; 3]; bw * bh];
    // (the rows are shared out over the helper threads when there are many: the first frame of
    // a large ring or toolbar waited 2 to 3 ms for this on one core)
    let split = |a: &mut [[f32; 3]], f: &(dyn Fn(usize, &mut [[f32; 3]]) + Sync)| {
        let per = if bw * bh < 20_000 { bh } else { bh.div_ceil(helpers::count() + 1) }.max(1);
        let parts: Vec<std::sync::Mutex<&mut [[f32; 3]]>> = a.chunks_mut(bw * per).map(std::sync::Mutex::new).collect();
        helpers::run(parts.len(), &|k| {
            let Ok(mut part) = parts[k].lock() else { return };
            for (j, line) in part.chunks_mut(bw).enumerate() {
                f(k * per + j, line);
            }
        });
    };
    split(&mut a, &|by, line| {
        for (bx, cell) in line.iter_mut().enumerate() {
            let mut acc = [0u32; 3];
            for (oy, ox) in [(0usize, 0usize), (0, 2), (2, 0), (2, 2), (1, 1), (3, 3), (1, 3), (3, 1)] {
                let px = (x + (bx * DOWN + ox) as i32).clamp(0, sw as i32 - 1) as usize;
                let py = (y + (by * DOWN + oy) as i32).clamp(0, sh as i32 - 1) as usize;
                let i = (py * sw + px) * 4;
                acc[0] += src[i] as u32;
                acc[1] += src[i + 1] as u32;
                acc[2] += src[i + 2] as u32;
            }
            *cell = [acc[0] as f32 / 8.0, acc[1] as f32 / 8.0, acc[2] as f32 / 8.0];
        }
    });
    // Three box passes each way come close to a Gaussian. A large surface is blurred more: over
    // a whole window, desktop icons and edges behind it would otherwise stay as smudges. (A
    // running sum: the cost does not grow with the radius. Fractions are kept, so that smooth
    // backgrounds do not come out in steps.)
    let r = (bw.min(bh) as i32 / 7).clamp(5, 22);
    let n = (2 * r + 1) as f32;
    let mut next = vec![[0f32; 3]; bw * bh];
    for _ in 0..3 {
        // along each row
        split(&mut a, &|_, line| {
            let at = |i: i32| line[i.clamp(0, bw as i32 - 1) as usize];
            let mut acc = [0f32; 3];
            for d in -r..=r {
                let p = at(d);
                acc = [acc[0] + p[0], acc[1] + p[1], acc[2] + p[2]];
            }
            let mut out = vec![[0f32; 3]; bw];
            for i in 0..bw as i32 {
                out[i as usize] = [acc[0] / n, acc[1] / n, acc[2] / n];
                let (old, new) = (at(i - r), at(i + r + 1));
                acc = [acc[0] - old[0] + new[0], acc[1] - old[1] + new[1], acc[2] - old[2] + new[2]];
            }
            line.copy_from_slice(&out);
        });
        // down each column: all columns together, a row at a time (the same sums in the same
        // order as one column after the other, without striding through the picture)
        let row_at = |i: i32| i.clamp(0, bh as i32 - 1) as usize * bw;
        let mut acc = vec![[0f32; 3]; bw];
        for d in -r..=r {
            for (s, p) in acc.iter_mut().zip(&a[row_at(d)..][..bw]) {
                *s = [s[0] + p[0], s[1] + p[1], s[2] + p[2]];
            }
        }
        for i in 0..bh as i32 {
            let (old, new) = (row_at(i - r), row_at(i + r + 1));
            for (k, s) in acc.iter_mut().enumerate() {
                next[i as usize * bw + k] = [s[0] / n, s[1] / n, s[2] / n];
                let (o, p) = (a[old + k], a[new + k]);
                *s = [s[0] - o[0] + p[0], s[1] - o[1] + p[1], s[2] - o[2] + p[2]];
            }
        }
        std::mem::swap(&mut a, &mut next);
    }
    // (rounded with a little noise, different for each pixel: no bands on a smooth background)
    let mut data = Vec::with_capacity(bw * bh * 4);
    for (i, p) in a.iter().enumerate() {
        let h = (i as u32).wrapping_mul(2654435761).rotate_left(13).wrapping_mul(0x9E3779B1);
        let noise = (h >> 24) as f32 / 255.0;
        let q = |v: f32| (v + noise).floor().clamp(0.0, 255.0) as u8;
        data.extend_from_slice(&[q(p[0]), q(p[1]), q(p[2]), 255]);
    }
    Pixmap::from_vec(data, IntSize::from_wh(bw as u32, bh as u32)?)
}

/// A glass panel: shadow, the blurred backdrop, Skyfold's dark tint, a light hairline.
///
/// `tint` is how dense the dark layer is (185 on the desktop; more over bright pages).
pub fn panel(pm: &mut PixmapMut, bd: Option<&Pixmap>, x: f32, y: f32, w: f32, h: f32, r: f32, sc: f32, tint: u8) {
    // A soft shadow that fades out with no visible edge, and a thin contact line.
    shadow(pm, x, y, w, h, r, sc);
    stroke_rrect(pm, x - 1.0, y - 1.0, w + 2.0, h + 2.0, r + 1.0, 1.0, 0x000000, 70);
    let Some(path) = rrect(x, y, w, h, r) else { return };
    fill(pm, bd, &path, x, y, w, h, sc, tint);
    // One hairline of one physical pixel, which also follows the rounded corners.
    stroke_rrect(pm, x, y, w, h, r, 1.0, layer(), la(30));
}

/// The glass of a panel alone (what `panel` fills between its shadow and its hairline), in a
/// picture of pw by ph pixels of its own: the costly part of a large panel, which a window
/// that is drawn again and again keeps (`panel_kept`).
pub fn panel_glass(pw: i32, ph: i32, bd: Option<&Pixmap>, x: f32, y: f32, w: f32, h: f32, r: f32, sc: f32, tint: u8) -> Vec<u8> {
    let mut px = vec![0u8; (pw.max(1) * ph.max(1) * 4) as usize];
    if let (Some(mut pm), Some(path)) = (PixmapMut::from_bytes(&mut px, pw.max(1) as u32, ph.max(1) as u32), rrect(x, y, w, h, r)) {
        fill(&mut pm, bd, &path, x, y, w, h, sc, tint);
    }
    px
}

/// `panel` for a panel `h` high, with its glass taken from `kept`: the glass of a panel at the
/// same place, as wide, with the same corners and at least as high, from `panel_glass` for a
/// picture as wide as this one. A window whose height glides, or that is drawn again for
/// every frame of something moving in it, fills its glass once and not every time (the glass
/// of the Settings window at 200 % was half of each of its frames). The glass of a point does
/// not depend on how high the panel is, as long as both are large surfaces (`fill_lit` calms
/// those alike), so only the lower corners are cut anew here.
pub fn panel_kept(pm: &mut PixmapMut, kept: &[u8], x: f32, y: f32, w: f32, h: f32, r: f32, sc: f32) {
    shadow(pm, x, y, w, h, r, sc);
    stroke_rrect(pm, x - 1.0, y - 1.0, w + 2.0, h + 2.0, r + 1.0, 1.0, 0x000000, 70);
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let (x0, x1) = ((x.floor() as i32).clamp(0, pw), ((x + w).ceil() as i32).clamp(0, pw));
    let (y0, y1) = ((y.floor() as i32).clamp(0, ph), ((y + h).ceil() as i32).clamp(0, ph));
    let rows = (kept.len() / (pw.max(1) as usize * 4)) as i32;
    let data = pm.data_mut();
    // (how far into a row the edge's soft pixels reach: laid over what is there; between
    // them the glass is solid and simply copied)
    let soft = 3.min((x1 - x0) / 2);
    for yy in y0..y1.min(rows) {
        let row = (yy * pw) as usize * 4;
        // (the lower corners: how much of each pixel of this row the panel covers)
        let dy = (yy as f32 + 0.5) - (y + h - r);
        let cut = if dy > 0.0 { (r - (r * r - dy * dy).max(0.0).sqrt()).ceil() as i32 + 2 } else { 0 }.min((x1 - x0) / 2);
        // (the upper corners: the kept glass is already cut there, see-through outside its
        // round; it is laid over the shadow as the edges are, not copied onto it, or the
        // shadow outside the round is wiped and what lies behind the window shows through,
        // which only a light page makes plain)
        let up = (y + r) - (yy as f32 + 0.5);
        let cut_up = if up > 0.0 { (r - (r * r - up * up).max(0.0).sqrt()).ceil() as i32 + 2 } else { 0 }.min((x1 - x0) / 2);
        let edge = soft.max(cut).max(cut_up);
        let (a, b) = (row + (x0 + edge) as usize * 4, row + (x1 - edge) as usize * 4);
        if b > a {
            data[a..b].copy_from_slice(&kept[a..b]);
        }
        for xx in (x0..x0 + edge).chain(x1 - edge..x1) {
            let i = row + xx as usize * 4;
            let cover = if dy > 0.0 {
                let dx = ((x + r) - (xx as f32 + 0.5)).max((xx as f32 + 0.5) - (x + w - r)).max(0.0);
                (r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let k = (cover * 256.0) as u32;
            let sa = (kept[i + 3] as u32 * k) >> 8;
            for c in 0..4 {
                data[i + c] = (((kept[i + c] as u32 * k) >> 8) + (data[i + c] as u32 * (255 - sa) + 127) / 255).min(255) as u8;
            }
        }
    }
    // One hairline of one physical pixel, which also follows the rounded corners.
    stroke_rrect(pm, x, y, w, h, r, 1.0, layer(), la(30));
}

/// The panel's shadow: fourteen soft layers, each drawn round the panel only (the glass covers
/// all of the inside; a hole 2 pixels in from its edge keeps that soft edge on its shadow).
///
/// It is drawn once and kept, as how dense it is at each pixel, and laid down from there:
/// drawn every frame it was most of a frame of the toolbar at the larger sizes (fourteen fills
/// the size of the panel and more). Between its corners a shadow is the same all along each
/// side, so the one kept is that of the smallest panel with these corners, and a longer or
/// taller panel repeats its middle column and row: a toolbar growing open, or a window whose
/// height glides, asks for a new size every frame and still draws no new shadow.
fn shadow(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, sc: f32) {
    thread_local! {
        static KEPT: std::cell::RefCell<Vec<([i32; 8], usize, Vec<u8>)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let reach = 28.0 * sc;
    let (ox, oy) = ((x - reach).floor(), (y - reach).floor());
    let (fx, fy) = (x - reach - ox, y - reach - oy);
    // (where the panel lies in the shadow's own picture)
    let (px, py) = (reach + fx, reach + fy);
    // How much shorter and lower the kept panel is: whole pixels, so that its far edges fall
    // on the pixels as this one's do. (A panel too small to have a straight middle is kept as
    // it is.)
    let (min_w, min_h) = (2.0 * r.ceil() + 4.0, 2.0 * r.ceil() + (8.0 * sc).ceil() + 4.0);
    let (cut_w, cut_h) = ((w.floor() - min_w).max(0.0), (h.floor() - min_h).max(0.0));
    let (kw, kh) = (w - cut_w, h - cut_h);
    let size = |w: f32, h: f32| ((w + 2.0 * reach + 2.0).ceil().max(1.0) as usize, (h + 2.0 * reach + 8.0 * sc + 2.0).ceil().max(1.0) as usize);
    let ((sw, sh), (cw, ch)) = (size(w, h), size(kw, kh));
    let q = |v: f32| (v * 64.0).round() as i32;
    // (the kept picture's own size is in the key too: two widths a hair apart round to one
    // key and still fill a different number of pixels, and the rows of the one would be read
    // with the other's width, past the end of the picture)
    let key = [q(kw), q(kh), q(r), q(sc), q(fx), q(fy), cw as i32, ch as i32];
    KEPT.with(|k| {
        let mut k = k.borrow_mut();
        if let Some(i) = k.iter().position(|(kk, _, _)| *kk == key) {
            let e = k.remove(i);
            k.insert(0, e);
        } else {
            let Some(mut pix) = Pixmap::new(cw as u32, ch as u32) else { return };
            {
                let mut p = pix.as_mut();
                let (x, y, w, h) = (px, py, kw, kh);
                let hole = rrect(x + 2.0, y + 2.0, (w - 4.0).max(0.1), (h - 4.0).max(0.1), (r - 2.0).max(0.01));
                for i in (1..=14).rev() {
                    let g = i as f32 * 2.0 * sc;
                    let f = 1.0 - i as f32 / 15.0;
                    let a = (14.0 * f * f).round().max(1.0) as u8;
                    match (rrect(x - g, y - g + 8.0 * sc, w + 2.0 * g, h + 2.0 * g, r + g), &hole) {
                        (Some(outer), Some(hole)) => {
                            let mut pb = PathBuilder::new();
                            pb.push_path(&outer);
                            pb.push_path(hole);
                            if let Some(ring) = pb.finish() {
                                p.fill_path(&ring, &paint(0x000000, a), FillRule::EvenOdd, Transform::identity(), None);
                            }
                        }
                        _ => fill_rrect(&mut p, x - g, y - g + 8.0 * sc, w + 2.0 * g, h + 2.0 * g, r + g, 0x000000, a),
                    }
                }
            }
            // (the shadow is black: only how dense it is at each pixel is kept)
            let dense: Vec<u8> = pix.data().as_chunks::<4>().0.iter().map(|q| q[3]).collect();
            k.insert(0, (key, cw, dense));
            // (a few: the toolbar, its row, the colour panel and a tooltip are on screen
            // together, and windows have their own)
            k.truncate(8);
        }
        let Some((_, _, dense)) = k.first() else { return };
        // The kept picture's columns and rows for this panel's: the near side as it is, the
        // far side counted from the far end, and the one middle column or row between them.
        let fold = |n: usize, kept: usize, near: f32, far: f32| {
            let (a, b) = ((near.ceil() as usize + 1).min(kept - 1), (far.floor().max(0.0) as usize).saturating_sub(1));
            (0..n).map(|i| if i < a || n == kept { i.min(kept - 1) } else if i >= b { (kept + i).saturating_sub(n).max(a) } else { a }).collect::<Vec<usize>>()
        };
        let cols = fold(sw, cw, px + r, px + w - r);
        let rows = fold(sh, ch, py + r + 8.0 * sc, py + h - r);
        // Laid down by darkening each pixel it touches, on all cores when it is large (as a
        // picture drawn over the frame it was 7 ms of the toolbar's frame at 140 % on 4K).
        let (ox, oy) = (ox as i32, oy as i32);
        let (pw, ph) = (pm.width() as i32, pm.height() as i32);
        let (l, t, rt, b) = (ox.max(0), oy.max(0), (ox + sw as i32).min(pw), (oy + sh as i32).min(ph));
        if rt <= l || b <= t {
            return;
        }
        let cols = &cols[(l - ox) as usize..(rt - ox) as usize];
        rows_par(pm.data_mut(), pw, [l, t, rt, b], |i, line| {
            let from = &dense[rows[(t - oy) as usize + i] * cw..][..cw];
            for (px, &c) in line.chunks_exact_mut(4).zip(cols) {
                let a = from[c];
                if a == 0 {
                    continue;
                }
                let keep = 255 - a as u32;
                for (c, add) in px.iter_mut().zip([0, 0, 0, a]) {
                    let v = *c as u32 * keep + 128;
                    *c = (((v + (v >> 8)) >> 8) as u8).saturating_add(add);
                }
            }
        });
    });
}

/// The glass itself in any shape (`path`), without the shadow and the edge: the blurred backdrop
/// `bd` (taken at (x, y), w by h) under the tint. The round menu is drawn with this.
pub fn fill(pm: &mut PixmapMut, bd: Option<&Pixmap>, path: &Path, x: f32, y: f32, w: f32, h: f32, sc: f32, tint: u8) {
    fill_lit(pm, bd, path, x, y, w, h, sc, tint, None);
}

/// `fill` with a sheen over it, as light falls on the glass from above: white, `sheen.2` of 255
/// strong at the height `sheen.0` and gone four tenths of `sheen.1` further down.
///
/// The shape is drawn once, as how much of each pixel it covers; the backdrop, the calming and
/// the tint are then worked out for each pixel in one pass, on all cores when the shape is
/// large. (They were three fills one after the other, the first of them a scaled picture: at
/// the larger menu sizes on a 4K screen that was most of a frame of the ring's opening and of
/// the toolbar.) The result is what the three fills gave, to within a rounding.
pub fn fill_lit(pm: &mut PixmapMut, bd: Option<&Pixmap>, path: &Path, x: f32, y: f32, w: f32, h: f32, sc: f32, tint: u8, sheen: Option<(f32, f32, u8)>) {
    fill_lit_with(pm, bd.map(|b| (b, stats(b))), path, x, y, w, h, sc, tint, sheen)
}

/// What the glass takes from a backdrop before it draws on it: the average of its colours, and
/// how bright it is.
#[derive(Clone, Copy)]
pub struct Stats {
    avg: [u32; 4],
    lum: u32,
}

/// The `Stats` of a backdrop: worked out once where one backdrop serves several shapes (the
/// round menu's bands, arcs and hub), and not again for each of them.
pub fn stats(bd: &Pixmap) -> Stats {
    let d = bd.data();
    let n = (d.len() / 4).max(1) as u32;
    let (mut m, mut lum) = ([0u64; 3], 0u32);
    for q in d.as_chunks::<4>().0 {
        m = [m[0] + q[0] as u64, m[1] + q[1] as u64, m[2] + q[2] as u64];
        lum += (q[0] as u32 + q[1] as u32 * 2 + q[2] as u32) / 4;
    }
    Stats { avg: [(m[0] / n as u64) as u32, (m[1] / n as u64) as u32, (m[2] / n as u64) as u32, 255], lum: lum / n }
}

/// `fill_lit` with the backdrop's `Stats` already worked out.
pub fn fill_lit_with(pm: &mut PixmapMut, bd: Option<(&Pixmap, Stats)>, path: &Path, x: f32, y: f32, w: f32, h: f32, sc: f32, tint: u8, sheen: Option<(f32, f32, u8)>) {
    let Some((bd, st)) = bd else {
        fill_plain(pm, path, sheen);
        return;
    };
    let lit = Lit::new(bd, st, x, y, w, h, sc, tint, sheen);
    // The part of the picture the shape can touch, and how much of each pixel there it covers.
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let [l, t, r, bt] = reach(std::slice::from_ref(path), pw, ph);
    if r <= l || bt <= t {
        return;
    }
    let (mw, mh) = ((r - l) as usize, (bt - t) as usize);
    let Some(mut mask) = Mask::new(mw as u32, mh as u32) else { return };
    mask.fill_path(path, FillRule::Winding, true, Transform::from_translate(-l as f32, -t as f32));
    let cover = mask.data();
    rows_par(pm.data_mut(), pw, [l, t, r, bt], |i, line| lit.row(line, &cover[i * mw..(i + 1) * mw], t + i as i32, l));
}

/// The glass where there is no backdrop to show through it: the plain colour, and the sheen.
fn fill_plain(pm: &mut PixmapMut, path: &Path, sheen: Option<(f32, f32, u8)>) {
    pm.fill_path(path, &paint(solid_rgb(), 255), FillRule::Winding, Transform::identity(), None);
    if let Some((top, height, a)) = sheen {
        let stops = vec![GradientStop::new(0.0, col(0xffffff, a)), GradientStop::new(0.4, col(0xffffff, 0))];
        let mid = path.bounds().x() + path.bounds().width() / 2.0;
        if let Some(sh) = LinearGradient::new(Point::from_xy(mid, top), Point::from_xy(mid, top + height), stops, SpreadMode::Pad, Transform::identity()) {
            let mut pt = Paint::default();
            pt.anti_alias = true;
            pt.shader = sh;
            pm.fill_path(path, &pt, FillRule::Winding, Transform::identity(), None);
        }
    }
}

/// The part of a picture `pw` by `ph` that the shapes can touch (left, top, right, bottom).
fn reach(paths: &[Path], pw: i32, ph: i32) -> [i32; 4] {
    let (mut l, mut t, mut r, mut b) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for p in paths {
        let q = p.bounds();
        (l, t, r, b) = (l.min(q.left().floor() as i32 - 1), t.min(q.top().floor() as i32 - 1), r.max(q.right().ceil() as i32 + 1), b.max(q.bottom().ceil() as i32 + 1));
    }
    [l.max(0), t.max(0), r.min(pw), b.min(ph)]
}

/// (x * y / 255, rounded)
fn mul(a: u32, b: u32) -> u32 {
    let v = a * b + 128;
    (v + (v >> 8)) >> 8
}

/// The glass of `fill_lit` for one backdrop, ready to be laid down row by row (`row`).
struct Lit<'a> {
    d: &'a [u8],
    bw: i32,
    bh: i32,
    x: f32,
    y: f32,
    calm: u32,
    tint: u32,
    avg_pre: [u32; 3],
    glass_pre: [u32; 3],
    sheen: Option<(f32, f32, u8)>,
}

impl<'a> Lit<'a> {
    fn new(bd: &'a Pixmap, st: Stats, x: f32, y: f32, w: f32, h: f32, sc: f32, tint: u8, sheen: Option<(f32, f32, u8)>) -> Lit<'a> {
        // A large surface is calmed: its colours are pulled towards their average, so that
        // a bright window or a strong colour behind it shows as a hint and not as a cloud.
        // A small panel keeps what is behind it. (Measured in units, not pixels: the same
        // on every screen.)
        let keep = (1.0 - (w.min(h) / sc - 192.0) / 288.0).clamp(0.22, 1.0);
        let avg = st.avg;
        let calm = if keep < 1.0 { ((1.0 - keep) * 255.0) as u32 } else { 0 };
        // Over a bright page the tint gets denser, so the text keeps its contrast.
        let lum = st.lum;
        // (the light theme does the opposite: denser over a dark page)
        let lum = if theme() == 1 { 255 - lum } else { lum };
        let tint = if theme() == 2 {
            // OLED is black glass: only a trace of what is behind shows, on any page.
            238 + 10 * lum / 255
        } else {
            (tint as u32 + (215u32.saturating_sub(tint as u32)) * lum / 255).min(240)
        };
        let g = glass_rgb();
        let glass = [g & 0xff, (g >> 8) & 0xff, (g >> 16) & 0xff, 255];
        // A plain colour laid over a pixel, `alpha` of 255 strong: the arithmetic of the fill
        // this stands for, to the last bit.
        let pre = |rgb: &[u32; 4], alpha: u32| [0, 1, 2].map(|k| (rgb[k] * alpha + 127) / 255);
        Lit { d: bd.data(), bw: bd.width() as i32, bh: bd.height() as i32, x, y, calm, tint, avg_pre: pre(&avg, calm), glass_pre: pre(&glass, tint), sheen }
    }

    /// One row of it: `line` are the pixels from the column `l` on in the row `yy` of the
    /// picture, `cov` how much of each the shape covers.
    fn row(&self, line: &mut [u8], cov: &[u8], yy: i32, l: i32) {
        let (d, bw, bh) = (self.d, self.bw, self.bh);
        let (calm, tint) = (self.calm, self.tint);
        let toward = |px: &mut [u8], to: &[u32; 4], k: u32| {
            for c in 0..4 {
                let v = px[c] as u32;
                px[c] = (mul(v, 255 - k) + mul(to[c], k)).min(255) as u8;
            }
        };
        // (where the shape covers `c` of 255 of the pixel)
        let over = |px: &mut [u8], pre: &[u32; 3], alpha: u32, c: u32| {
            let part = |v: u32| if c == 255 { v } else { (v * c + 255) >> 8 };
            let a = part(alpha);
            for k in 0..4 {
                let s = if k < 3 { part(pre[k]) } else { a };
                px[k] = (s + ((px[k] as u32 * (255 - a) + 255) >> 8)).min(255) as u8;
            }
        };
        // (the backdrop is a quarter the size: each pixel lies between four of its points)
        let v = (yy as f32 + 0.5 - self.y) / DOWN as f32 - 0.5;
        let (v0, fy) = (v.floor() as i32, ((v - v.floor()) * 256.0) as u32);
        let (ra, rb) = ((v0.clamp(0, bh - 1) * bw) as usize * 4, ((v0 + 1).clamp(0, bh - 1) * bw) as usize * 4);
        let lit = self.sheen.map(|(top, height, a)| (a as f32 * (1.0 - ((yy as f32 + 0.5 - top) / height.max(0.001)).max(0.0) / 0.4)).max(0.0).round() as u32).unwrap_or(0);
        // (eight pixels the shape does not touch are passed over at once: a band of the ring
        // is a thin curve, and most of its box is none of it)
        for (n, (px8, c8)) in line.chunks_mut(32).zip(cov.chunks(8)).enumerate() {
            if c8.iter().all(|c| *c == 0) {
                continue;
            }
            for (q, (px, &c)) in px8.chunks_exact_mut(4).zip(c8).enumerate() {
                let j = n * 8 + q;
                if c == 0 {
                    continue;
                }
                let u = ((l + j as i32) as f32 + 0.5 - self.x) / DOWN as f32 - 0.5;
                let (u0, fx) = (u.floor() as i32, ((u - u.floor()) * 256.0) as u32);
                let (ca, cb) = (u0.clamp(0, bw - 1) as usize * 4, (u0 + 1).clamp(0, bw - 1) as usize * 4);
                let mut back = [0u32; 4];
                for k in 0..3 {
                    let top = d[ra + ca + k] as u32 * (256 - fx) + d[ra + cb + k] as u32 * fx;
                    let low = d[rb + ca + k] as u32 * (256 - fx) + d[rb + cb + k] as u32 * fx;
                    back[k] = (top * (256 - fy) + low * fy + 32768) >> 16;
                }
                back[3] = 255;
                let c = c as u32;
                if c == 255 {
                    px.copy_from_slice(&[back[0] as u8, back[1] as u8, back[2] as u8, 255]);
                } else {
                    toward(px, &back, c);
                }
                if calm > 0 {
                    over(px, &self.avg_pre, calm, c);
                }
                over(px, &self.glass_pre, tint, c);
                if lit > 0 {
                    toward(px, &[255; 4], mul(lit, c));
                }
            }
        }
    }
}

/// Soft layers of shadow, one over the other: each shape in `layers` darkens what it covers by
/// `alpha` of 255, as if filled with black one after the other. The shapes are worked out side
/// by side on the helper threads and laid down in one pass (six fills the size of an arc of
/// the ring, one after the other, were most of a frame while the arc opened).
pub fn shade(pm: &mut PixmapMut, layers: &[Path], alpha: u8) {
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let [l, t, r, b] = reach(layers, pw, ph);
    if layers.is_empty() || alpha == 0 || r <= l || b <= t {
        return;
    }
    let (mw, mh) = ((r - l) as usize, (b - t) as usize);
    let covers: Vec<std::sync::Mutex<Option<Mask>>> = layers.iter().map(|_| std::sync::Mutex::new(None)).collect();
    helpers::run(layers.len(), &|k| {
        let mut m = Mask::new(mw as u32, mh as u32);
        if let Some(m) = m.as_mut() {
            m.fill_path(&layers[k], FillRule::EvenOdd, true, Transform::from_translate(-l as f32, -t as f32));
        }
        if let Ok(mut slot) = covers[k].lock() {
            *slot = m;
        }
    });
    let covers: Vec<Mask> = covers.into_iter().filter_map(|m| m.into_inner().ok().flatten()).collect();
    let alpha = alpha as u32;
    rows_par(pm.data_mut(), pw, [l, t, r, b], |i, line| {
        let rows: Vec<&[u8]> = covers.iter().map(|m| &m.data()[i * mw..(i + 1) * mw]).collect();
        shade_row(line, &rows, alpha);
    });
}

/// One row of `shade`: `rows` say how much of each pixel of `line` each layer covers.
fn shade_row(line: &mut [u8], rows: &[&[u8]], alpha: u32) {
    let mw = line.len() / 4;
    // (eight pixels no layer touches are passed over at once: a shadow is a thin rim, and
    // most of its box is none of it; each pixel takes the layers in their order)
    for (j, px8) in line.chunks_mut(32).enumerate() {
        let (c0, c1) = (j * 8, (j * 8 + 8).min(mw));
        if rows.iter().all(|cov| cov[c0..c1].iter().all(|c| *c == 0)) {
            continue;
        }
        for (q, px) in px8.chunks_exact_mut(4).enumerate() {
            for cov in rows {
                let c = cov[c0 + q];
                if c == 0 {
                    continue;
                }
                // (the arithmetic of the fills this stands for, to the last bit: a whole
                // pixel takes the layer as it is, a part of one its share)
                let a = if c == 255 { alpha } else { (alpha * c as u32 + 255) >> 8 };
                for (c, add) in px.iter_mut().zip([0, 0, 0, a as u8]) {
                    *c = (((*c as u32 * (255 - a) + 255) >> 8) as u8).saturating_add(add);
                }
            }
        }
    }
}

/// A shape of glass and the layers of its shadow, each worked out as how much of every pixel
/// it covers (`covers`), ready to be laid down (`shade_lit`).
pub struct Cover {
    /// Where the shadow lies and where the glass (left, top, right, bottom).
    sh: [i32; 4],
    gl: [i32; 4],
    shadow: Vec<Mask>,
    glass: Option<Mask>,
}

/// Pictures to work shapes out in (`covers`), kept from one frame to the next: an arc that
/// folds asks for fourteen of them every frame, each some hundred thousand pixels, and new
/// memory for all of them at once, on as many threads, took longer than working the shapes
/// out. A kept one is at least as large as what is asked for (the shape then lies in its top
/// left corner). `forget_covers` lets them go.
static SPARE: std::sync::Mutex<Vec<Mask>> = std::sync::Mutex::new(Vec::new());

/// A cleared picture of at least `w` by `h`: a spare one, or a new one with some room to grow.
/// `exact`: of just that size, a new one. (A shape that reaches past the picture is cut off at
/// its edge, and where it is cut decides a trace of how its edges come out: only in a picture
/// of the very size is it then the shape that `shade` and `fill_lit` work out.)
fn spare(w: u32, h: u32, exact: bool) -> Option<Mask> {
    if exact {
        return Mask::new(w, h);
    }
    let kept = SPARE.lock().ok().and_then(|mut s| s.iter().position(|m| m.width() >= w && m.height() >= h && (m.width() as u64 * m.height() as u64) <= 3 * (w as u64 + 128) * (h as u64 + 128)).map(|i| s.swap_remove(i)));
    match kept {
        Some(mut m) => {
            let n = m.width() as usize * h as usize;
            m.data_mut()[..n].fill(0);
            Some(m)
        }
        None => Mask::new(w.div_ceil(128) * 128, h.div_ceil(128) * 128),
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        if let Ok(mut s) = SPARE.lock() {
            s.extend(self.shadow.drain(..).chain(self.glass.take()));
            // (two arcs' worth, and the oldest go first)
            let over = s.len().saturating_sub(28);
            s.drain(..over);
        }
    }
}

/// Lets the pictures kept for `covers` go (the capture is over: some megabytes).
pub fn forget_covers() {
    if let Ok(mut s) = SPARE.lock() {
        s.clear();
    }
}

/// The `Cover` of each of `shapes` (the layers of a shadow, as for `shade`, and the glass over
/// it), for a picture `pw` by `ph`: every layer and every glass of all of them is worked out
/// at the same time, each on a thread of its own. (One after the other, an arc's glass after
/// its shadow and the second arc after the first, they were a third of the time two arcs of
/// the ring took to fold.) Each is the shape whole, exactly as `shade` and `fill_lit` work it out.
pub fn covers(pw: i32, ph: i32, shapes: &[(&[Path], &Path)]) -> Vec<Cover> {
    let has = |r: [i32; 4]| r[2] > r[0] && r[3] > r[1];
    let boxes: Vec<([i32; 4], [i32; 4])> = shapes.iter().map(|(layers, path)| (reach(layers, pw, ph), reach(std::slice::from_ref(*path), pw, ph))).collect();
    // (what there is to work out: of which shape, and which layer of its shadow, or its glass)
    let mut jobs: Vec<(usize, Option<usize>)> = Vec::new();
    for (i, (layers, _)) in shapes.iter().enumerate() {
        if has(boxes[i].0) {
            jobs.extend((0..layers.len()).map(|k| (i, Some(k))));
        }
        if has(boxes[i].1) {
            jobs.push((i, None));
        }
    }
    let made: Vec<std::sync::Mutex<Option<Mask>>> = jobs.iter().map(|_| std::sync::Mutex::new(None)).collect();
    helpers::run(jobs.len(), &|j| {
        let (i, k) = jobs[j];
        let (r, path, rule) = match k {
            Some(k) => (boxes[i].0, &shapes[i].0[k], FillRule::EvenOdd),
            None => (boxes[i].1, shapes[i].1, FillRule::Winding),
        };
        // (cut off at the picture's edge: see `spare`)
        let all: &[Path] = if k.is_some() { shapes[i].0 } else { std::slice::from_ref(path) };
        let cut = all.iter().any(|p| {
            let q = p.bounds();
            q.left().floor() < 1.0 || q.top().floor() < 1.0 || q.right().ceil() as i32 + 1 > pw || q.bottom().ceil() as i32 + 1 > ph
        });
        let mut m = spare((r[2] - r[0]) as u32, (r[3] - r[1]) as u32, cut);
        if let Some(m) = m.as_mut() {
            m.fill_path(path, rule, true, Transform::from_translate(-r[0] as f32, -r[1] as f32));
        }
        if let Ok(mut slot) = made[j].lock() {
            *slot = m;
        }
    });
    let mut out: Vec<Cover> = boxes.iter().map(|(sh, gl)| Cover { sh: *sh, gl: *gl, shadow: Vec::new(), glass: None }).collect();
    for ((i, k), m) in jobs.into_iter().zip(made) {
        let Some(m) = m.into_inner().ok().flatten() else { continue };
        match k {
            Some(_) => out[i].shadow.push(m),
            None => out[i].glass = Some(m),
        }
    }
    out
}

/// `shade` (each layer darkening by `alpha` of 255) and then `fill_lit_with` over it, from a
/// `Cover` worked out before, in one pass over the picture: each pixel takes the layers of
/// the shadow and then the glass, as it does when the two are laid down one after the other,
/// to the last bit.
pub fn shade_lit(pm: &mut PixmapMut, cover: &Cover, alpha: u8, bd: (&Pixmap, Stats), x: f32, y: f32, w: f32, h: f32, sc: f32, tint: u8, sheen: Option<(f32, f32, u8)>) {
    let lit = Lit::new(bd.0, bd.1, x, y, w, h, sc, tint, sheen);
    let pw = pm.width() as i32;
    let (sh, gl) = (cover.sh, cover.gl);
    let shadow: &[Mask] = if alpha == 0 { &[] } else { &cover.shadow };
    let (t, b, l, r) = match (!shadow.is_empty(), cover.glass.is_some()) {
        (true, true) => (sh[1].min(gl[1]), sh[3].max(gl[3]), sh[0].min(gl[0]), sh[2].max(gl[2])),
        (true, false) => (sh[1], sh[3], sh[0], sh[2]),
        (false, true) => (gl[1], gl[3], gl[0], gl[2]),
        (false, false) => return,
    };
    let (sw, gw) = ((sh[2] - sh[0]).max(0) as usize, (gl[2] - gl[0]).max(0) as usize);
    let alpha = alpha as u32;
    rows_par(pm.data_mut(), pw, [l, t, r, b], |i, line| {
        let yy = t + i as i32;
        if !shadow.is_empty() && yy >= sh[1] && yy < sh[3] {
            let k = (yy - sh[1]) as usize;
            // (a picture may be wider than the shape: its rows are as long as it is wide)
            let rows: Vec<&[u8]> = shadow.iter().map(|m| &m.data()[k * m.width() as usize..][..sw]).collect();
            shade_row(&mut line[(sh[0] - l) as usize * 4..(sh[2] - l) as usize * 4], &rows, alpha);
        }
        if let (Some(m), true) = (cover.glass.as_ref(), yy >= gl[1] && yy < gl[3]) {
            let k = (yy - gl[1]) as usize;
            lit.row(&mut line[(gl[0] - l) as usize * 4..(gl[2] - l) as usize * 4], &m.data()[k * m.width() as usize..][..gw], yy, gl[0]);
        }
    });
}

/// Whether the rectangle `r` (left, top, right, bottom) of `data`, a picture `w` pixels wide,
/// holds just what `kept` holds (its rows one after the other): looked at on all cores, without
/// a copy made first.
pub fn rows_same(data: &[u8], w: i32, r: [i32; 4], kept: &[u8]) -> bool {
    let [l, t, rr, b] = r;
    let (stride, row, h) = ((w * 4) as usize, ((rr - l).max(0) * 4) as usize, (b - t).max(0) as usize);
    if kept.len() != row * h || h == 0 || row == 0 {
        return false;
    }
    let from = |i: usize| &data[(t as usize + i) * stride + l as usize * 4..][..row];
    let parts = if row * h < 600_000 { 1 } else { helpers::count() + 1 };
    let per = h.div_ceil(parts);
    let differ = std::sync::atomic::AtomicBool::new(false);
    helpers::run(parts, &|k| {
        for i in (k * per..((k + 1) * per).min(h)).take_while(|_| !differ.load(std::sync::atomic::Ordering::Relaxed)) {
            if from(i) != &kept[i * row..(i + 1) * row] {
                differ.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    });
    !differ.into_inner()
}

/// Runs `f` on each row of the rectangle `r` (left, top, right, bottom) of `data`, a picture
/// `w` pixels wide with 4 bytes a pixel: `f(i, row)`, `i` counted from the rectangle's top. A
/// large area's rows are shared out over the processor's cores (the glass of a big ring at
/// 200 % is millions of pixels a frame, and one core alone made it lag at the larger menu
/// sizes); a small one is done here, where starting threads would cost more than it saves.
pub fn rows_par(data: &mut [u8], w: i32, r: [i32; 4], f: impl Fn(usize, &mut [u8]) + Sync) {
    let [l, t, rr, b] = r;
    let (stride, row, h) = ((w * 4) as usize, ((rr - l).max(0) * 4) as usize, (b - t).max(0) as usize);
    if h == 0 || row == 0 {
        return;
    }
    let (start, lx) = ((t * w) as usize * 4, (l * 4) as usize);
    let end = (start + stride * h).min(data.len());
    let region = &mut data[start..end];
    let cores = if row * h < 600_000 { 1 } else { helpers::count() + 1 };
    let per = h.div_ceil(cores);
    let parts: Vec<std::sync::Mutex<&mut [u8]>> = region.chunks_mut(stride * per).map(std::sync::Mutex::new).collect();
    let band = |k: usize| {
        // (each part is taken by one thread only: the lock is never waited for)
        let Ok(mut chunk) = parts[k].lock() else { return };
        for (j, line) in chunk.chunks_mut(stride).enumerate() {
            f(k * per + j, &mut line[lx..lx + row]);
        }
    };
    helpers::run(parts.len(), &band);
}

/// Has the helpers that draw rows started, should they have ended at rest, without waiting
/// for them: called as a window is about to be drawn (the screen is taken for its glass
/// first), so that its first frame finds them there.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn wake_helpers() {
    helpers::wake();
}

/// Threads that wait for rows to work on. They are started once and kept while there is work:
/// a frame asks for them several times (the ring's shadow, each of its bands, its see-through
/// far side), and starting eight threads each time cost more than the rows themselves. At rest
/// they end (`REST`: 30 s without work, on Windows), and are started again as a window is about
/// to be drawn (`wake_helpers`) or by the next work, one thread starting the others, so that
/// the caller pays for one start and is not kept waiting even for that: it does the rows no
/// helper has taken yet itself.
mod helpers {
    use std::collections::VecDeque;
    use std::sync::{Arc, Condvar, Mutex, OnceLock};
    use std::time::Duration;

    /// How long a helper waits for work before it ends. (On Windows, whose windows wake them
    /// as the screen is taken for their glass, `wake_helpers`; on the Mac they stay, as they
    /// always did, until it does the same: docs/MAC-TODO-PERF.md.)
    const REST: Option<Duration> = if cfg!(windows) { Some(Duration::from_secs(30)) } else { None };

    /// One part of a `run`: the work, which part of it, and where to say that it is done.
    struct Job(*const (dyn Fn(usize) + Sync), usize, Arc<Done>);
    // SAFETY: the work behind the pointer is `Sync`, and `run` does not return before every
    // job that holds the pointer has finished (`Wait` below), so it never outlives the borrow.
    unsafe impl Send for Job {}

    #[derive(Default)]
    struct Done {
        left: Mutex<usize>,
        all: Condvar,
    }

    struct Wait<'a>(&'a Done);
    impl Drop for Wait<'_> {
        // (in `drop`, so that a panic in the caller's own part still waits for the others)
        fn drop(&mut self) {
            let mut left = self.0.left.lock().unwrap_or_else(|e| e.into_inner());
            while *left > 0 {
                left = self.0.all.wait(left).unwrap_or_else(|e| e.into_inner());
            }
        }
    }

    /// The work waiting, and how many helpers there are (or are being started).
    #[derive(Default)]
    struct State {
        jobs: VecDeque<Job>,
        helpers: usize,
    }

    #[derive(Default)]
    struct Queue {
        state: Mutex<State>,
        more: Condvar,
    }

    fn queue() -> &'static Arc<Queue> {
        static Q: OnceLock<Arc<Queue>> = OnceLock::new();
        Q.get_or_init(|| Arc::new(Queue::default()))
    }

    /// How many threads there are beside the caller's own, when there is work.
    pub fn count() -> usize {
        static N: OnceLock<usize> = OnceLock::new();
        *N.get_or_init(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 16) - 1)
    }

    /// A helper: the work as it comes; it ends after `REST` without any.
    fn helper(q: Arc<Queue>) {
        loop {
            let job = {
                let mut st = q.state.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(j) = st.jobs.pop_front() {
                        break j;
                    }
                    let timed_out;
                    (st, timed_out) = match REST {
                        Some(rest) => {
                            let (g, waited) = q.more.wait_timeout(st, rest).unwrap_or_else(|e| e.into_inner());
                            (g, waited.timed_out())
                        }
                        None => (q.more.wait(st).unwrap_or_else(|e| e.into_inner()), false),
                    };
                    // (counted off while the queue is held: work put in after this starts
                    // another, see `run`)
                    if timed_out && st.jobs.is_empty() {
                        st.helpers -= 1;
                        return;
                    }
                }
            };
            let Job(work, k, done) = job;
            // SAFETY: see `Job`. (A panic in the work is kept in this thread; the rows it was
            // to do stay as they were.)
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { (*work)(k) }));
            *done.left.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
            done.all.notify_all();
        }
    }

    /// Starts `n` helpers: one thread, which starts the others and then is one of them.
    fn start(q: &Arc<Queue>, n: usize) {
        let q2 = q.clone();
        let first = std::thread::Builder::new().name("rows".into()).spawn(move || {
            for _ in 1..n {
                let q3 = q2.clone();
                if std::thread::Builder::new().name("rows".into()).spawn(move || helper(q3)).is_err() {
                    q2.state.lock().unwrap_or_else(|e| e.into_inner()).helpers -= 1;
                }
            }
            helper(q2)
        });
        if first.is_err() {
            q.state.lock().unwrap_or_else(|e| e.into_inner()).helpers -= n;
        }
    }

    /// Starts the helpers that are missing (all of them after a rest), and returns at once.
    pub fn wake() {
        let q = queue();
        let missing = {
            let mut st = q.state.lock().unwrap_or_else(|e| e.into_inner());
            let missing = count().saturating_sub(st.helpers);
            st.helpers += missing;
            missing
        };
        if missing > 0 {
            start(q, missing);
        }
    }

    /// Calls `work(0)` to `work(n - 1)`, each once, on the caller's thread and the helpers, and
    /// returns when all are done.
    pub fn run(n: usize, work: &(dyn Fn(usize) + Sync)) {
        let q = queue();
        if n <= 1 || count() == 0 {
            (0..n).for_each(work);
            return;
        }
        let done = Arc::new(Done::default());
        *done.left.lock().unwrap_or_else(|e| e.into_inner()) = n - 1;
        // SAFETY: only the lifetime is changed, for the queue; see `Job`.
        let ptr: *const (dyn Fn(usize) + Sync) = unsafe { std::mem::transmute::<&(dyn Fn(usize) + Sync), &'static (dyn Fn(usize) + Sync)>(work) };
        let missing = {
            let mut st = q.state.lock().unwrap_or_else(|e| e.into_inner());
            for k in 1..n {
                st.jobs.push_back(Job(ptr, k, done.clone()));
            }
            let missing = count().saturating_sub(st.helpers);
            st.helpers += missing;
            missing
        };
        if missing > 0 {
            start(q, missing);
        }
        q.more.notify_all();
        let _wait = Wait(&done);
        work(0);
        // (and whatever no helper has taken yet is done here: with the helpers busy for
        // another caller, or not started yet, this one does not stand waiting)
        loop {
            let mine = {
                let mut st = q.state.lock().unwrap_or_else(|e| e.into_inner());
                match st.jobs.iter().position(|j| Arc::ptr_eq(&j.2, &done)) {
                    Some(i) => st.jobs.remove(i),
                    None => None,
                }
            };
            let Some(Job(_, k, _)) = mine else { break };
            // (counted off first: this thread is the one that waits, so nothing waits on it
            // meanwhile, and a panic in `work` then cannot leave `Wait` waiting for ever)
            *done.left.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
            work(k);
        }
    }

    /// How many helpers there are now (for the tests).
    #[cfg(test)]
    pub fn alive() -> usize {
        queue().state.lock().unwrap_or_else(|e| e.into_inner()).helpers
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::atomic::{AtomicUsize, Ordering};

        /// Every part is done once, whether the helpers are there yet or not; and once started
        /// they stay for the next work, as many as there are cores beside the caller's.
        #[test]
        fn every_part_is_done_once_and_the_helpers_stay_while_there_is_work() {
            for _ in 0..50 {
                let hits: Vec<AtomicUsize> = (0..37).map(|_| AtomicUsize::new(0)).collect();
                run(hits.len(), &|k| {
                    hits[k].fetch_add(1, Ordering::SeqCst);
                });
                assert!(hits.iter().all(|h| h.load(Ordering::SeqCst) == 1));
            }
            assert_eq!(alive(), count());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up picture with colour and contrast in it.
    fn page(w: u32, h: u32) -> Pixmap {
        let mut p = Pixmap::new(w, h).unwrap();
        for (i, q) in p.data_mut().chunks_exact_mut(4).enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            q.copy_from_slice(&[(x * 3 % 251) as u8, (y * 5 % 241) as u8, ((x + y) * 2 % 239) as u8, 255]);
        }
        p
    }

    fn worst(a: &Pixmap, b: &Pixmap) -> i32 {
        a.data().iter().zip(b.data()).map(|(p, q)| (*p as i32 - *q as i32).abs()).max().unwrap_or(0)
    }

    /// The glass worked out pixel by pixel is the glass of the three fills it replaced (the
    /// backdrop as a scaled picture, the calming, the tint), to within a rounding: in a round
    /// shape and a large calmed one, with the sheen and without.
    #[test]
    fn the_one_pass_glass_is_the_three_fills() {
        for (w, h, sheen) in [(120.0f32, 90.0f32, None), (700.0, 520.0, Some((40.0f32, 500.0f32, 70u8)))] {
            let (mut a, mut b) = (page(800, 600), page(800, 600));
            let bd = backdrop(a.data(), 800, 600, 30, 20, w as i32, h as i32).unwrap();
            let path = rrect(30.3, 20.6, w, h, 18.0).unwrap();
            fill_lit(&mut a.as_mut(), Some(&bd), &path, 30.0, 20.0, w, h, 1.0, 160, sheen);
            // the three fills, as they were
            let mut pm = b.as_mut();
            let mut p = Paint::default();
            p.anti_alias = true;
            p.shader = Pattern::new(bd.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, 1.0, Transform::from_scale(DOWN as f32, DOWN as f32).post_translate(30.0, 20.0));
            pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
            let d = bd.data();
            let n = (d.len() / 4) as u64;
            let keep = (1.0 - (w.min(h) - 192.0) / 288.0).clamp(0.22, 1.0);
            let mut m = [0u64; 3];
            for q in d.chunks_exact(4) {
                m = [m[0] + q[0] as u64, m[1] + q[1] as u64, m[2] + q[2] as u64];
            }
            if keep < 1.0 {
                let mut avg = Paint::default();
                avg.anti_alias = true;
                avg.set_color_rgba8((m[0] / n) as u8, (m[1] / n) as u8, (m[2] / n) as u8, ((1.0 - keep) * 255.0) as u8);
                pm.fill_path(&path, &avg, FillRule::Winding, Transform::identity(), None);
            }
            let lum = d.chunks_exact(4).map(|p| (p[0] as u32 + p[1] as u32 * 2 + p[2] as u32) / 4).sum::<u32>() / n as u32;
            let lum = if theme() == 1 { 255 - lum } else { lum };
            let tint = if theme() == 2 { 238 + 10 * lum / 255 } else { (160 + (215 - 160) * lum / 255).min(240) };
            pm.fill_path(&path, &paint(glass_rgb(), tint as u8), FillRule::Winding, Transform::identity(), None);
            if let Some((top, height, alpha)) = sheen {
                let stops = vec![GradientStop::new(0.0, col(0xffffff, alpha)), GradientStop::new(0.4, col(0xffffff, 0))];
                let mut pt = Paint::default();
                pt.anti_alias = true;
                pt.shader = LinearGradient::new(Point::from_xy(0.0, top), Point::from_xy(0.0, top + height), stops, SpreadMode::Pad, Transform::identity()).unwrap();
                pm.fill_path(&path, &pt, FillRule::Winding, Transform::identity(), None);
            }
            assert!(worst(&a, &b) <= 2, "{w} by {h}: off by {}", worst(&a, &b));
            assert!(a.data() != page(800, 600).data(), "and something was drawn");
        }
    }

    /// The shadow laid down from the smallest panel with the same corners is the shadow drawn
    /// for the panel itself: at whole and broken sizes and places, and for a panel too small
    /// to have a straight middle.
    #[test]
    fn a_shadow_repeats_its_middle() {
        for (x, y, w, h, r, sc) in [(60.0f32, 50.0f32, 400.0f32, 84.0f32, 12.0f32, 1.0f32), (61.4, 50.7, 613.3, 240.6, 16.0, 1.5), (70.0, 64.0, 900.0, 126.0, 24.0, 2.0), (50.0, 40.0, 20.0, 18.0, 7.0, 1.0)] {
            let (pw, ph) = ((w + 2.0 * x + 80.0) as u32, (h + 2.0 * y + 80.0) as u32);
            let mut a = Pixmap::new(pw, ph).unwrap();
            shadow(&mut a.as_mut(), x, y, w, h, r, sc);
            // the fourteen layers drawn for this very panel, as they were
            let mut b = Pixmap::new(pw, ph).unwrap();
            let mut p = b.as_mut();
            let hole = rrect(x + 2.0, y + 2.0, (w - 4.0).max(0.1), (h - 4.0).max(0.1), (r - 2.0).max(0.01)).unwrap();
            for i in (1..=14).rev() {
                let g = i as f32 * 2.0 * sc;
                let f = 1.0 - i as f32 / 15.0;
                let alpha = (14.0 * f * f).round().max(1.0) as u8;
                let mut pb = PathBuilder::new();
                pb.push_path(&rrect(x - g, y - g + 8.0 * sc, w + 2.0 * g, h + 2.0 * g, r + g).unwrap());
                pb.push_path(&hole);
                p.fill_path(&pb.finish().unwrap(), &paint(0x000000, alpha), FillRule::EvenOdd, Transform::identity(), None);
            }
            assert!(worst(&a, &b) <= 1, "{w} by {h} at {sc}: off by {}", worst(&a, &b));
            assert!(a.data().iter().any(|v| *v > 20));
        }
    }

    /// Layers of shadow laid down in one pass darken as the same shapes filled one after the
    /// other.
    #[test]
    fn shade_is_the_fills_one_after_the_other() {
        let layers: Vec<Path> = (1..=6).rev().map(|k| rrect(200.0 - k as f32 * 3.0, 150.0 - k as f32 * 2.0, 300.0 + k as f32 * 6.0, 200.0 + k as f32 * 5.0, 20.0 + k as f32).unwrap()).collect();
        let (mut a, mut b) = (page(800, 600), page(800, 600));
        shade(&mut a.as_mut(), &layers, 6);
        for l in &layers {
            b.as_mut().fill_path(l, &paint(0x000000, 6), FillRule::EvenOdd, Transform::identity(), None);
        }
        assert!(worst(&a, &b) <= 1, "off by {}", worst(&a, &b));
        assert!(a.data() != page(800, 600).data());
    }

    /// Rows are done once each, whether on one thread or shared out; and a kept copy is told
    /// from a changed picture.
    #[test]
    fn rows_are_each_done_once_and_compared() {
        for (w, h) in [(40i32, 30i32), (900, 700)] {
            let mut data = vec![0u8; (w * h * 4) as usize];
            let r = [3, 2, w - 5, h - 4];
            rows_par(&mut data, w, r, |i, line| line.iter_mut().for_each(|v| *v += 1 + (i % 7) as u8));
            for y in 0..h {
                for x in 0..w {
                    let inside = x >= r[0] && x < r[2] && y >= r[1] && y < r[3];
                    let want = if inside { 1 + ((y - r[1]) % 7) as u8 } else { 0 };
                    assert_eq!(data[((y * w + x) * 4) as usize], want, "{x}, {y} of {w} by {h}");
                }
            }
            let row = ((r[2] - r[0]) * 4) as usize;
            let mut kept = Vec::new();
            for y in r[1]..r[3] {
                kept.extend_from_slice(&data[((y * w + r[0]) * 4) as usize..][..row]);
            }
            assert!(rows_same(&data, w, r, &kept));
            let last = kept.len() - 1;
            kept[last] ^= 1;
            assert!(!rows_same(&data, w, r, &kept));
            assert!(!rows_same(&data, w, r, &kept[..last]));
        }
    }

    /// The blur worked out on several threads, row by row, is to the last bit the blur worked
    /// out the plain way: each row and then each column on its own, one after the other.
    #[test]
    fn the_backdrop_is_the_same_however_its_rows_are_shared_out() {
        let p = page(800, 600);
        for (x, y, w, h) in [(10, 10, 60, 40), (0, 0, 780, 560), (300, 200, 499, 399)] {
            let bd = backdrop(p.data(), 800, 600, x, y, w, h).unwrap();
            let (bw, bh) = ((w as usize).div_ceil(DOWN), (h as usize).div_ceil(DOWN));
            assert_eq!((bd.width() as usize, bd.height() as usize), (bw, bh));
            let src = p.data();
            let mut a = vec![[0f32; 3]; bw * bh];
            for by in 0..bh {
                for bx in 0..bw {
                    let mut acc = [0u32; 3];
                    for (oy, ox) in [(0usize, 0usize), (0, 2), (2, 0), (2, 2), (1, 1), (3, 3), (1, 3), (3, 1)] {
                        let px = (x + (bx * DOWN + ox) as i32).clamp(0, 799) as usize;
                        let py = (y + (by * DOWN + oy) as i32).clamp(0, 599) as usize;
                        let i = (py * 800 + px) * 4;
                        acc = [acc[0] + src[i] as u32, acc[1] + src[i + 1] as u32, acc[2] + src[i + 2] as u32];
                    }
                    a[by * bw + bx] = [acc[0] as f32 / 8.0, acc[1] as f32 / 8.0, acc[2] as f32 / 8.0];
                }
            }
            let r = (bw.min(bh) as i32 / 7).clamp(5, 22);
            let n = (2 * r + 1) as f32;
            let mut line = vec![[0f32; 3]; bw.max(bh)];
            for _ in 0..3 {
                for (len, stride, starts) in [(bw, 1usize, bh), (bh, bw, bw)] {
                    for k in 0..starts {
                        let base = if stride == 1 { k * bw } else { k };
                        let at = |i: i32| a[base + (i.clamp(0, len as i32 - 1) as usize) * stride];
                        let mut acc = [0f32; 3];
                        for d in -r..=r {
                            let p = at(d);
                            acc = [acc[0] + p[0], acc[1] + p[1], acc[2] + p[2]];
                        }
                        for i in 0..len as i32 {
                            line[i as usize] = [acc[0] / n, acc[1] / n, acc[2] / n];
                            let (out, inn) = (at(i - r), at(i + r + 1));
                            acc = [acc[0] - out[0] + inn[0], acc[1] - out[1] + inn[1], acc[2] - out[2] + inn[2]];
                        }
                        for i in 0..len {
                            a[base + i * stride] = line[i];
                        }
                    }
                }
            }
            for (i, (p, q)) in a.iter().zip(bd.data().chunks_exact(4)).enumerate() {
                let h = (i as u32).wrapping_mul(2654435761).rotate_left(13).wrapping_mul(0x9E3779B1);
                let noise = (h >> 24) as f32 / 255.0;
                let want = [0, 1, 2].map(|c| (p[c] + noise).floor().clamp(0.0, 255.0) as u8);
                assert_eq!(&q[..3], &want, "{w} by {h}, cell {i}");
                assert_eq!(q[3], 255);
            }
        }
    }
}
