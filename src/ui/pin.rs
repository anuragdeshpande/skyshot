//! A pinned screenshot as a picture: the selection, with its marks, kept on the screen above the
//! windows. It has a soft shadow and a hairline; under the pointer, three small buttons at its
//! top right (copy, save, close). The same on every system; the window itself is each system's
//! own (src/win/pin.rs). Dragged, it moves; the wheel makes it larger or smaller, and so does
//! a drag of one of its corners (the corner across stays where it is); a double click closes it.

use crate::draw::*;
use crate::output::Image;
use tiny_skia::{FillRule, FilterQuality, Paint, Pattern, Pixmap, PixmapMut, SpreadMode, Transform};

/// Room around the picture for its shadow, in units.
pub const M: f32 = 34.0;
/// The smallest and the largest a pinned picture is shown, against its own size.
/// The smallest zoom of all, for a very large picture (see `least_zoom`).
pub const ZOOM_MIN: f32 = 0.02;
pub const ZOOM_MAX: f32 = 4.0;
/// How many pictures can be pinned at once.
pub const MAX: usize = 12;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    Copy,
    Save,
    Close,
    /// Pins the picture on another computer of the group too.
    Send,
    /// Prints the picture (where the system prints: ui/print.rs).
    Print,
    /// Opens the picture in the overlay, to be marked up (where `MARK_UP`).
    MarkUp,
}

/// Whether a pinned picture has the Mark up button: where the history and the capture's card
/// have it (ui/history.rs), for the same reason.
pub const MARK_UP: bool = crate::ui::history::MARK_UP;

/// What is written under the button the pointer is on: only the pen says what it does (as on
/// the card, "Mark up"); the others are the toolbar's own icons and say nothing, as before.
pub fn says(item: Item) -> Option<&'static str> {
    (item == Item::MarkUp).then_some("Mark up")
}

/// Where that is written for the button at `b` ([x, y, w, h] from `items_with`) on a picture
/// of pw x ph pixels: a small plate under the button, within the picture; None when the
/// picture has no room for it. `tw` is how wide the words are, in pixels.
pub fn says_at(b: [f32; 4], tw: f32, pw: i32, ph: i32, s: f32) -> Option<[f32; 4]> {
    let (pad, w, h) = ((6.0 * s).round(), (tw + 16.0 * s).round(), (22.0 * s).round());
    let y = b[1] + b[3] + (4.0 * s).round();
    if w + 2.0 * pad > pw as f32 || y + h + pad > ph as f32 {
        return None;
    }
    Some([(b[0] + b[2] / 2.0 - w / 2.0).round().clamp(pad, pw as f32 - pad - w), y, w, h])
}

pub struct View<'a> {
    /// The picture, as `prepare` made it.
    pub pm: &'a Pixmap,
    /// Screen pixels to a pixel of the picture.
    pub zoom: f32,
    /// The pointer is on the picture: its buttons show.
    pub over: bool,
    pub hover: Option<Item>,
    /// There is another computer the picture can be pinned on: the button for it shows.
    pub send: bool,
}

/// The picture ready to be drawn (opaque, whatever the capture left in its fourth byte).
pub fn prepare(img: &Image) -> Option<Pixmap> {
    let mut pm = Pixmap::new(img.w, img.h)?;
    let d = pm.data_mut();
    if d.len() != img.px.len() {
        return None;
    }
    d.copy_from_slice(&img.px);
    for p in d.chunks_exact_mut(4) {
        p[3] = 255;
    }
    Some(pm)
}

/// A freeform area ready to be drawn: its see-through pixels stay see-through (the picture
/// keeps its alpha, made premultiplied as drawing wants it).
pub fn prepare_clear(img: &Image) -> Option<Pixmap> {
    let mut pm = Pixmap::new(img.w, img.h)?;
    let d = pm.data_mut();
    if d.len() != img.px.len() {
        return None;
    }
    for (o, p) in d.chunks_exact_mut(4).zip(img.px.chunks_exact(4)) {
        let a = p[3] as u32;
        for k in 0..3 {
            o[k] = ((p[k] as u32 * a + 127) / 255) as u8;
        }
        o[3] = p[3];
    }
    Some(pm)
}

/// The next zoom for a turn of the wheel, kept so that the picture stays at least 48 pixels on
/// its shorter side (and within the limits).
#[cfg_attr(windows, allow(dead_code))]
pub fn zoomed(zoom: f32, up: bool, w: u32, h: u32) -> f32 {
    zoomed_by(zoom, if up { 1.0 } else { -1.0 }, w, h)
}

/// The same for `notches` of the wheel, whole or in parts (a touchpad's pinch and its fine
/// scrolling come as parts of a notch): 1.1 times larger for each.
pub fn zoomed_by(zoom: f32, notches: f32, w: u32, h: u32) -> f32 {
    (zoom * 1.1f32.powf(notches)).clamp(least_zoom(w, h), most_zoom(w, h))
}

/// How large a pinned picture of w x h pixels can be made: until its longer side is
/// `MOST_PX` pixels, and never more than `ZOOM_MAX`. A long page pinned and zoomed to four
/// times made a window of 12000 x 27000 pixels on a Mac: over a gigabyte, and every drawing
/// of it held Skyshot up.
pub fn most_zoom(w: u32, h: u32) -> f32 {
    // (and no more than `MOST_AREA` pixels in all: a 4K picture at 6144 across was still 21
    // million pixels, 85 MB to draw, and as much again while it is being zoomed)
    let by_area = (MOST_AREA / (w.max(1) as f32 * h.max(1) as f32)).sqrt();
    (MOST_PX / w.max(h).max(1) as f32).min(by_area).clamp(least_zoom(w, h), ZOOM_MAX)
}

/// The most pixels a pinned picture can cover when zoomed in (about 4000 x 3000: 48 MB to
/// draw). A picture pinned larger than that at its own size is not made larger still.
pub const MOST_AREA: f32 = 12_000_000.0;

/// The longest side a pinned picture can be made, in pixels (see `most_zoom`).
pub const MOST_PX: f32 = 6144.0;

/// How small a pinned picture of w x h pixels can be made: until its longer side is 200
/// pixels (and its shorter one 48, to be held), whatever its size: a full screen pinned can
/// be made as small as a small capture. A picture smaller than that stays as it is.
pub fn least_zoom(w: u32, h: u32) -> f32 {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    (200.0 / w.max(h)).max(48.0 / w.min(h)).max(ZOOM_MIN).min(1.0)
}

/// How long (ms) after the last step of a zoom the picture is drawn again properly; till then
/// what was drawn last is shown stretched (`stretch`), so that zooming a large picture keeps up.
pub const SETTLE_MS: u32 = 120;

/// `src` (sw x sh BGRA pixels) stretched to fill `dst` (dw x dh), pixel for nearest pixel: fast
/// enough to follow every step of a zoom.
pub fn stretch(src: &[u8], sw: i32, sh: i32, dst: &mut [u8], dw: i32, dh: i32) {
    if sw <= 0 || sh <= 0 || dw <= 0 || dh <= 0 {
        return;
    }
    let xs: Vec<usize> = (0..dw).map(|x| (((x as i64 * 2 + 1) * sw as i64 / (dw as i64 * 2)) as usize).min(sw as usize - 1) * 4).collect();
    for y in 0..dh as usize {
        let sy = (((y as i64 * 2 + 1) * sh as i64 / (dh as i64 * 2)) as usize).min(sh as usize - 1);
        let row = &src[sy * sw as usize * 4..(sy + 1) * sw as usize * 4];
        let out = &mut dst[y * dw as usize * 4..(y + 1) * dw as usize * 4];
        for (o, &sx) in out.chunks_exact_mut(4).zip(&xs) {
            o.copy_from_slice(&row[sx..sx + 4]);
        }
    }
}

/// How near a corner of the picture a press takes hold of the corner, in units.
pub const GRIP: f32 = 18.0;

/// A corner of the picture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// The corner of a picture of pw x ph pixels that the point (x, y) is on, in pixels from the
/// picture's top-left corner; None in the middle and on a picture too small to have a middle.
/// (The buttons at the top right come first in a hit test: they lie on that corner.)
pub fn corner_at(x: f32, y: f32, pw: i32, ph: i32, s: f32) -> Option<Corner> {
    let (w, h) = (pw as f32, ph as f32);
    let g = (GRIP * s).min(w / 3.0).min(h / 3.0);
    if x < 0.0 || y < 0.0 || x >= w || y >= h {
        return None;
    }
    match (x < g, x >= w - g, y < g, y >= h - g) {
        (true, _, true, _) => Some(Corner::TopLeft),
        (_, true, true, _) => Some(Corner::TopRight),
        (true, _, _, true) => Some(Corner::BottomLeft),
        (_, true, _, true) => Some(Corner::BottomRight),
        _ => None,
    }
}

/// The zoom at which a picture of iw x ih pixels fills a box of w x h screen pixels dragged out
/// by a corner: its shape is kept, the larger of the two wishes counts, and it stays within
/// the same limits as with the wheel.
pub fn zoom_for(w: f32, h: f32, iw: u32, ih: u32) -> f32 {
    let (iw, ih) = (iw.max(1) as f32, ih.max(1) as f32);
    (w / iw).max(h / ih).clamp(least_zoom(iw as u32, ih as u32), most_zoom(iw as u32, ih as u32))
}

/// Where the picture's top-left corner goes when it is resized by `corner` to nw x nh pixels:
/// the corner across from it stays where it is. (x, y) and pw x ph are where and how large
/// the picture is now.
pub fn anchored(corner: Corner, x: i32, y: i32, pw: i32, ph: i32, nw: i32, nh: i32) -> (i32, i32) {
    match corner {
        Corner::BottomRight => (x, y),
        Corner::BottomLeft => (x + pw - nw, y),
        Corner::TopRight => (x, y + ph - nh),
        Corner::TopLeft => (x + pw - nw, y + ph - nh),
    }
}

/// How large the picture is on the screen, in pixels.
pub fn size(w: u32, h: u32, zoom: f32) -> (i32, i32) {
    (((w as f32 * zoom).round() as i32).max(1), ((h as f32 * zoom).round() as i32).max(1))
}

/// The buttons and where they are, in pixels from the picture's top-left corner: as many as fit
/// across it, the close button first.
#[allow(dead_code)]
pub fn items(pw: i32, ph: i32, s: f32) -> Vec<(Item, [f32; 4])> {
    items_with(pw, ph, s, false)
}

/// The same, with the button that pins the picture on another computer when `send`.
pub fn items_with(pw: i32, ph: i32, s: f32, send: bool) -> Vec<(Item, [f32; 4])> {
    let (b, gap, pad) = ((26.0 * s).round(), (4.0 * s).round(), (6.0 * s).round());
    let mut out = Vec::new();
    if (ph as f32) < b + 2.0 * pad {
        return out;
    }
    let all: Vec<Item> = [Item::Close, Item::Save, Item::Copy, Item::Print, Item::MarkUp, Item::Send]
        .into_iter()
        .filter(|it| (*it != Item::Print || crate::ui::print::PRINTS) && (*it != Item::MarkUp || MARK_UP) && (*it != Item::Send || send))
        .collect();
    // (a picture too narrow for all of them keeps only the ×: buttons that drop away one by
    // one as it is made smaller looked as if they jumped about)
    let fits = |n: usize| pw as f32 - pad - b - (n as f32 - 1.0) * (b + gap) >= pad;
    let shown = if fits(all.len()) { all.len() } else { 1 };
    let mut x = pw as f32 - pad - b;
    for it in all.into_iter().take(shown) {
        if x < pad {
            break;
        }
        out.push((it, [x, pad, b, b]));
        x -= b + gap;
    }
    out
}

/// One layer of the shadow: a rounded rectangle of black, left empty where `hole` is (the
/// middle of the picture, which is drawn over it).
#[allow(clippy::too_many_arguments)]
fn shadow_ring(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, hole: Option<tiny_skia::Rect>, a: u8) {
    let Some(outer) = rrect(x, y, w, h, r) else { return };
    let mut pb = tiny_skia::PathBuilder::new();
    pb.push_path(&outer);
    // (a hole that does not lie inside this layer is no hole: the layer is filled whole)
    if let Some(hole) = hole.filter(|q| q.left() > x && q.top() > y && q.right() < x + w && q.bottom() < y + h) {
        pb.push_rect(hole);
    }
    if let Some(path) = pb.finish() {
        pm.fill_path(&path, &paint(0x000000, a), FillRule::EvenOdd, Transform::identity(), None);
    }
}

/// How opaque (of 255) the see-through part of a pinned freeform area is: too little to see,
/// enough that the pointer over it is over the pin.
pub const HOLD_ALPHA: u8 = 3;

/// How much of a pinned picture shows while the pointer is elsewhere (the owner's wish, 6 Dec
/// 2026): a little see-through, so what lies under it shows through; all of it under the
/// pointer. (A freeform pin's `HOLD_ALPHA` rectangle still holds the pointer at this.)
pub const REST: f32 = 0.8;
/// How long (ms) the fade between the two takes.
pub const FADE_MS: f32 = 150.0;
/// How long (ms) a new pin stays whole before it fades, when the pointer is not on it.
pub const REST_AFTER_MS: f32 = 1200.0;

/// How much of the pin shows `ms` after a fade from `from` to `to` began (eased, so that it
/// comes to rest softly).
pub fn faded(from: f32, to: f32, ms: f32) -> f32 {
    let t = (ms / FADE_MS).clamp(0.0, 1.0);
    from + (to - from) * crate::ui::anim::ease_out(t)
}

/// How lit the buttons of a pin (or of the corner card) are at a moment, eased (audit P06, C04):
/// `tools`, how much of them shows (they fade in as the pointer comes and out as it goes), the
/// one under the pointer fading in over `HOVER_IN`, the one it left fading out over
/// `HOVER_OUT` (`anim::Leave`), and the one held down, firmer at once and easing back once let
/// go (`anim::Press`). A host keeps one per window, `step`s it before each drawing and asks for
/// frames while it is `busy`; `still` is the look without any easing (a picture only drawn).
#[derive(Clone, Copy)]
pub struct Lit<T: Copy + PartialEq> {
    pub tools: f32,
    hot: Option<T>,
    hot_a: f32,
    leave: crate::ui::anim::Leave<T>,
    pub press: crate::ui::anim::Press<T>,
    at: Option<std::time::Instant>,
}

impl<T: Copy + PartialEq> Lit<T> {
    /// As it is at rest: the buttons whole when `over`, `hot` fully lit.
    pub const fn still(over: bool, hot: Option<T>) -> Lit<T> {
        Lit { tools: if over { 1.0 } else { 0.0 }, hot, hot_a: 1.0, leave: crate::ui::anim::Leave::new(), press: crate::ui::anim::Press::new(), at: None }
    }

    /// Moves on to where the pointer is now (`over` the picture, on `hot`); true while
    /// something is still on its way.
    pub fn step(&mut self, over: bool, hot: Option<T>) -> bool {
        use crate::ui::anim::{approach, now, since, HOVER_IN, HOVER_OUT};
        let dt = self.at.map(|t| since(t).as_secs_f32().min(0.05)).unwrap_or(0.0);
        self.at = Some(now());
        if hot != self.hot {
            // (what comes back under the pointer goes on from as lit as its fading left it)
            let from = hot.map(|h| self.leave.of(h)).unwrap_or(0.0);
            self.leave.track(hot, from);
            self.hot = hot;
            self.hot_a = from;
        }
        if self.hot.is_some() {
            approach(&mut self.hot_a, 1.0, dt, HOVER_IN);
        }
        self.leave.track(self.hot, self.hot_a);
        let want = if over { 1.0 } else { 0.0 };
        approach(&mut self.tools, want, dt, if over { HOVER_IN } else { HOVER_OUT });
        self.busy()
    }

    /// Something is still on its way.
    pub fn busy(&self) -> bool {
        let want = self.tools > 0.0 && self.tools < 1.0;
        want || (self.hot.is_some() && self.hot_a < 1.0) || self.leave.busy() || self.press.busy()
    }

    /// How lit `item` is: 0 to 1 with the pointer on it, up to 1.5 held down (`anim::lit`).
    pub fn of(&self, item: T) -> f32 {
        let h = if self.hot == Some(item) { self.hot_a } else { self.leave.of(item) };
        crate::ui::anim::lit(h, self.press.of(item))
    }
}

/// Between two colours (0xRRGGBB), `t` 0 to 1.
pub fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |k: u32| {
        let (x, y) = (((a >> k) & 0xff) as f32, ((b >> k) & 0xff) as f32);
        ((x + (y - x) * t).round() as u32) << k
    };
    ch(16) | ch(8) | ch(0)
}

/// Draws the pinned picture into a premultiplied BGRA buffer of lw x lh pixels: the picture is
/// pw x ph pixels, with `M` units of room around it.
pub fn draw(buf: &mut [u8], lw: i32, lh: i32, s: f32, pw: i32, ph: i32, v: &View) {
    draw_with(buf, lw, lh, s, pw, ph, v, false)
}

/// The same; `clear` for a freeform area (made by `prepare_clear`): only the shape shows,
/// with no frame, shadow or hairline around the rectangle it lies in (under the pointer, a
/// faint frame shows where it can be taken hold of).
#[allow(clippy::too_many_arguments)]
pub fn draw_with(buf: &mut [u8], lw: i32, lh: i32, s: f32, pw: i32, ph: i32, v: &View, clear: bool) {
    draw_lit(buf, lw, lh, s, pw, ph, v, clear, &Lit::still(v.over, v.hover))
}

/// The same with the buttons as `lit` has them at this moment (eased: `Lit`).
#[allow(clippy::too_many_arguments)]
pub fn draw_lit(buf: &mut [u8], lw: i32, lh: i32, s: f32, pw: i32, ph: i32, v: &View, clear: bool, lit: &Lit<Item>) {
    draw_bare(buf, lw, lh, s, pw, ph, v, clear);
    draw_tools(buf, lw, lh, s, pw, ph, v, lit);
}

/// The picture with its shadow and hairline, without its buttons and grip (`draw_tools`).
#[allow(clippy::too_many_arguments)]
pub fn draw_bare(buf: &mut [u8], lw: i32, lh: i32, s: f32, pw: i32, ph: i32, v: &View, clear: bool) {
    buf.fill(0);
    let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
    let o = (M * s).round();
    let (x, y, w, h) = (o, o, pw as f32, ph as f32);
    let r = (5.0 * s).min(w.min(h) / 4.0);
    // A soft shadow that fades out with no visible edge, and a thin contact line. (Only
    // around the picture: what would lie under it is covered by it anyway, and filling that
    // fourteen times over was most of the work of drawing a large picture, which made a
    // resize by a corner stutter.)
    let r = if clear { 0.01 } else { r };
    if !clear {
        let hole = tiny_skia::Rect::from_xywh(x + r + 2.0, y + r + 2.0, w - 2.0 * r - 4.0, h - 2.0 * r - 4.0);
        for i in (1..=14).rev() {
            let g = i as f32 * 2.0 * s;
            let f = 1.0 - i as f32 / 15.0;
            let a = (16.0 * f * f).round().max(1.0) as u8;
            shadow_ring(&mut pm, x - g, y - g + 8.0 * s, w + 2.0 * g, h + 2.0 * g, r + g, hole, a);
        }
        stroke_rrect(&mut pm, x - 1.0, y - 1.0, w + 2.0, h + 2.0, r + 1.0, 1.0, 0x000000, 90);
    }
    // (a freeform area: the rectangle it lies in is all but invisible, not see-through, so the
    // pointer that is over it stays over the picture there: on its buttons, its grip and its
    // corners, and the system does not send it to what lies under the picture)
    if clear {
        if let Some(rc) = tiny_skia::Rect::from_xywh(x, y, w, h) {
            pm.fill_rect(rc, &Paint { shader: tiny_skia::Shader::SolidColor(tiny_skia::Color::from_rgba8(0, 0, 0, HOLD_ALPHA)), ..Default::default() }, Transform::identity(), None);
        }
    }
    if let Some(path) = rrect(x, y, w, h, r) {
        let mut p = Paint::default();
        p.anti_alias = true;
        let (kx, ky) = (w / v.pm.width() as f32, h / v.pm.height() as f32);
        // (at its own size the picture is put down pixel for pixel)
        let q = if (v.zoom - 1.0).abs() < 0.001 { FilterQuality::Nearest } else { FilterQuality::Bilinear };
        p.shader = Pattern::new(v.pm.as_ref(), SpreadMode::Pad, q, 1.0, Transform::from_scale(kx, ky).post_translate(x, y));
        pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
    }
    // A light hairline, so that a dark picture has an edge on a dark desktop. (Around a
    // freeform area only under the pointer, faintly: the rectangle it can be held by.)
    if !clear {
        stroke_rrect(&mut pm, x, y, w, h, r, 1.0, 0xffffff, if v.over { 70 } else { 36 });
    } else if v.over {
        stroke_rrect(&mut pm, x, y, w, h, r, 1.0, 0xffffff, 60);
        stroke_rrect(&mut pm, x - 1.0, y - 1.0, w + 2.0, h + 2.0, r, 1.0, 0x000000, 50);
    }
}

/// Where the buttons' part of the drawing lies, in pixels of the layer ([x0, y0, x1, y1]): the
/// row of buttons with the plate of words under the pen, and the grip. All that `draw_tools`
/// draws lies in them, so that a frame of the buttons alone (`draw_tools` over these parts of
/// the bare drawing, kept) costs nothing like the whole picture.
pub fn tools_rects(lw: i32, lh: i32, s: f32, pw: i32, ph: i32, send: bool) -> Vec<[i32; 4]> {
    let o = (M * s).round();
    let mut out = Vec::new();
    let its = items_with(pw, ph, s, send);
    if !its.is_empty() {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let mut add = |r: [f32; 4]| {
            x0 = x0.min(r[0]);
            y0 = y0.min(r[1]);
            x1 = x1.max(r[0] + r[2]);
            y1 = y1.max(r[1] + r[3]);
        };
        for (it, b) in &its {
            add(*b);
            // (the words of the pen, under it, at their widest)
            if let Some(words) = says(*it) {
                let tw = crate::text::measure(words, crate::text::Font::Body, s).0 as f32;
                if let Some(r) = says_at(*b, tw, pw, ph, s) {
                    add(r);
                }
            }
        }
        // (a pixel more all round, for the glow's soft edge)
        let g = (12.0 * s).ceil();
        out.push([(o + x0 - g).floor() as i32, (o + y0 - g).floor() as i32, (o + x1 + g).ceil() as i32, (o + y1 + g).ceil() as i32]);
    }
    if pw as f32 >= 60.0 * s && ph as f32 >= 60.0 * s {
        let (x, y) = (o + pw as f32, o + ph as f32);
        out.push([(x - 16.0 * s).floor() as i32, (y - 16.0 * s).floor() as i32, x.ceil() as i32, y.ceil() as i32]);
    }
    out.into_iter().map(|[a, b, c, d]| [a.clamp(0, lw), b.clamp(0, lh), c.clamp(0, lw), d.clamp(0, lh)]).filter(|r| r[2] > r[0] && r[3] > r[1]).collect()
}

/// The pixels of a part of a buffer lw pixels wide (`r` as `tools_rects` gives it).
pub fn part_of(buf: &[u8], lw: i32, r: [i32; 4]) -> Vec<u8> {
    let (w, mut out) = (((r[2] - r[0]) * 4) as usize, Vec::new());
    for y in r[1]..r[3] {
        let i = ((y * lw + r[0]) * 4) as usize;
        out.extend_from_slice(&buf[i..i + w]);
    }
    out
}

/// Puts back a part taken by `part_of`.
pub fn put_part(buf: &mut [u8], lw: i32, r: [i32; 4], part: &[u8]) {
    let w = ((r[2] - r[0]) * 4) as usize;
    for (k, y) in (r[1]..r[3]).enumerate() {
        let i = ((y * lw + r[0]) * 4) as usize;
        buf[i..i + w].copy_from_slice(&part[k * w..k * w + w]);
    }
}

/// The buttons, the words under the pen and the grip, over the bare drawing (`draw_bare`), as
/// lit as `lit` says; as much of them shows as `lit.tools` (nothing at 0).
#[allow(clippy::too_many_arguments)]
pub fn draw_tools(buf: &mut [u8], lw: i32, lh: i32, s: f32, pw: i32, ph: i32, v: &View, lit: &Lit<Item>) {
    let show = lit.tools.clamp(0.0, 1.0);
    if show <= 0.003 {
        return;
    }
    // (part of the way in or out: drawn whole, then mixed with what lay under it)
    let under: Vec<([i32; 4], Vec<u8>)> = if show < 1.0 { tools_rects(lw, lh, s, pw, ph, v.send).into_iter().map(|r| (r, part_of(buf, lw, r))).collect() } else { Vec::new() };
    draw_tools_whole(buf, lw, lh, s, pw, ph, v, lit);
    for (r, old) in &under {
        let mut now = part_of(buf, lw, *r);
        crate::ui::anim::blend_from(&mut now, old, show);
        put_part(buf, lw, *r, &now);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_tools_whole(buf: &mut [u8], lw: i32, lh: i32, s: f32, pw: i32, ph: i32, v: &View, lit: &Lit<Item>) {
    let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
    let o = (M * s).round();
    let (x, y, w, h) = (o, o, pw as f32, ph as f32);
    // A small grip at the bottom right: the corners resize the picture.
    if w >= 60.0 * s && h >= 60.0 * s {
        for k in [1.0f32, 2.0] {
            let d = (4.0 + 4.0 * k) * s;
            let mut pb = tiny_skia::PathBuilder::new();
            pb.move_to(x + w - d, y + h - 3.0 * s);
            pb.line_to(x + w - 3.0 * s, y + h - d);
            if let Some(path) = pb.finish() {
                for (rgb, a, wd) in [(0x000000u32, 110u8, 2.6f32), (0xffffff, 220, 1.2)] {
                    let mut p = Paint::default();
                    p.anti_alias = true;
                    // (the buffer is BGRA: red and blue are told in the other order)
                    p.set_color_rgba8((rgb & 0xff) as u8, ((rgb >> 8) & 0xff) as u8, ((rgb >> 16) & 0xff) as u8, a);
                    let stroke = tiny_skia::Stroke { width: wd * s, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
                    pm.stroke_path(&path, &p, &stroke, Transform::identity(), None);
                }
            }
        }
    }
    for (it, [bx, by, bw, bh]) in items_with(pw, ph, s, v.send) {
        let (bx, by) = (x + bx, y + by);
        let on = lit.of(it);
        // (in the chosen theme, as the toolbar and the card in the corner: a dark plate with
        // light icons, a light one with dark icons, or black on OLED)
        let plate = [0x10131a, 0xf4f5f7, 0x000000][crate::draw::theme() as usize % 3];
        fill_rrect(&mut pm, bx, by, bw, bh, 7.0 * s, plate, 205);
        stroke_rrect(&mut pm, bx, by, bw, bh, 7.0 * s, 1.0, layer(), la(40));
        // (pointed at: the glowing tile of the rest of Skyshot, red on the close button;
        // firmer while held down)
        hover_tile(&mut pm, bx, by, bw, bh, 7.0 * s, on, it == Item::Close, true, s);
        let icon = match it {
            Item::Copy => Icon::Copy,
            Item::Save => Icon::Save,
            Item::Close => Icon::Close,
            Item::Send => Icon::Monitor,
            Item::Print => Icon::Print,
            // (the card's pen)
            Item::MarkUp => Icon::Pen,
        };
        draw_icon(&mut pm, icon, bx + bw / 2.0, by + bh / 2.0, 15.0 * s, mix_rgb(soft(), lit_ink(it == Item::Close), on));
    }
    // What the pen does, on a plate like the buttons' under it.
    let Some((words, b)) = v.hover.and_then(|it| Some((says(it)?, items_with(pw, ph, s, v.send).into_iter().find(|(i, _)| *i == it)?.1))) else { return };
    let (tw, th) = crate::text::measure(words, crate::text::Font::Body, s);
    let Some([lx, ly, lwd, lht]) = says_at(b, tw as f32, pw, ph, s) else { return };
    let plate = [0x10131a, 0xf4f5f7, 0x000000][crate::draw::theme() as usize % 3];
    fill_rrect(&mut pm, x + lx, y + ly, lwd, lht, 7.0 * s, plate, 225);
    stroke_rrect(&mut pm, x + lx, y + ly, lwd, lht, 7.0 * s, 1.0, layer(), la(40));
    crate::text::draw(buf, lw, lh, (x + lx + (lwd - tw as f32) / 2.0).round() as i32, (y + ly + (lht - th as f32) / 2.0).round() as i32, words, crate::text::Font::Body, soft(), 255, s);
}

/// The sign that something was done with the pinned picture (Copy; and a picture that was
/// just pinned from the card): the whole picture pulses and a chip with `word` stands in its
/// middle, `t` seconds after the click (ui/signal.rs). Drawn over what `draw_with` drew, into
/// the same buffer: the picture is pw x ph pixels, `M` units in. Both pins call it
/// (win/pin.rs and mac/pin.rs `sign_frame`).
#[allow(clippy::too_many_arguments)]
pub fn draw_signal(buf: &mut [u8], lw: i32, lh: i32, s: f32, pw: i32, ph: i32, word: &str, t: f32) {
    let o = (M * s).round();
    let (w, h) = (pw as f32, ph as f32);
    if let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) {
        crate::ui::signal::draw_pulse(&mut pm, o, o, w, h, (5.0 * s).min(w.min(h) / 4.0), s, t);
    }
    // (its word is said by the pointer, in a chip of its own: win/signal.rs `chip_at`)
    let _ = word;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_page_cannot_be_made_huge() {
        // (the page that held a Mac up: 3024 x 6906 pixels, at most 6144 on its longer side)
        let z = zoomed_by(1.0, 200.0, 3024, 6906);
        assert_eq!(z, most_zoom(3024, 6906));
        assert!(size(3024, 6906, z).1 <= MOST_PX as i32 + 1);
        assert!(zoom_for(1e6, 1e6, 3024, 6906) <= most_zoom(3024, 6906));
        // (a small picture still goes to four times)
        assert_eq!(most_zoom(300, 200), ZOOM_MAX);
        // (a 4K picture stops at about 12 million pixels, not at 6144 across)
        let z = most_zoom(3840, 2160);
        let (w, h) = size(3840, 2160, z);
        assert!((w as f32) * (h as f32) <= MOST_AREA * 1.01, "{w} x {h}");
        // (and never below the least zoom, however long the picture)
        assert!(most_zoom(200, 100_000) >= least_zoom(200, 100_000));
    }

    /// The shadow as it was drawn before: every layer filled whole, also under the picture.
    fn draw_whole_shadow(buf: &mut [u8], lw: i32, lh: i32, s: f32, pw: i32, ph: i32, v: &View) {
        let mut ours = vec![0u8; buf.len()];
        draw(&mut ours, lw, lh, s, pw, ph, v);
        buf.fill(0);
        {
            let mut pm = PixmapMut::from_bytes(buf, lw as u32, lh as u32).unwrap();
            let o = (M * s).round();
            let (x, y, w, h) = (o, o, pw as f32, ph as f32);
            let r = (5.0 * s).min(w.min(h) / 4.0);
            for i in (1..=14).rev() {
                let g = i as f32 * 2.0 * s;
                let f = 1.0 - i as f32 / 15.0;
                let a = (16.0 * f * f).round().max(1.0) as u8;
                fill_rrect(&mut pm, x - g, y - g + 8.0 * s, w + 2.0 * g, h + 2.0 * g, r + g, 0x000000, a);
            }
        }
        // (everything drawn after the shadow is taken from the real drawing: only the room
        // around the picture, where the shadow shows, is compared)
        let o = (M * s).round() as i32;
        for y in 0..lh {
            for x in 0..lw {
                if x >= o - 1 && x < o + pw + 1 && y >= o - 1 && y < o + ph + 1 {
                    let i = ((y * lw + x) * 4) as usize;
                    buf[i..i + 4].copy_from_slice(&ours[i..i + 4]);
                }
            }
        }
    }

    #[test]
    fn the_shadow_around_the_picture_is_the_same_as_when_it_was_filled_whole() {
        for (iw, ih, zoom, s) in [(300u32, 200u32, 1.0f32, 1.0f32), (300, 200, 1.7, 1.5), (40, 400, 1.0, 1.0), (640, 30, 0.5, 2.0), (12, 12, 4.0, 1.0)] {
            let img = Image { w: iw, h: ih, px: [40u8, 90, 200, 255].repeat((iw * ih) as usize) };
            let pm = prepare(&img).unwrap();
            let (pw, ph) = size(iw, ih, zoom);
            let m = (M * s).round() as i32;
            let (lw, lh) = (pw + 2 * m, ph + 2 * m);
            let v = View { pm: &pm, zoom, over: false, hover: None, send: false };
            let mut now = vec![0u8; (lw * lh * 4) as usize];
            draw(&mut now, lw, lh, s, pw, ph, &v);
            let mut before = vec![0u8; (lw * lh * 4) as usize];
            draw_whole_shadow(&mut before, lw, lh, s, pw, ph, &v);
            assert!(now == before, "the shadow changed for {iw} x {ih} at {zoom}, scale {s}");
            // (and the picture itself is there, whole)
            let i = (((m + ph / 2) * lw + m + pw / 2) * 4) as usize;
            assert_eq!(&now[i..i + 4], &[40, 90, 200, 255]);
        }
    }

    #[test]
    fn a_large_picture_is_drawn_quickly_enough_to_follow_a_drag() {
        let (iw, ih) = (1920u32, 1080u32);
        let img = Image { w: iw, h: ih, px: [40u8, 90, 200, 255].repeat((iw * ih) as usize) };
        let pm = prepare(&img).unwrap();
        let zoom = 1.25;
        let (pw, ph) = size(iw, ih, zoom);
        let m = M as i32;
        let (lw, lh) = (pw + 2 * m, ph + 2 * m);
        let v = View { pm: &pm, zoom, over: true, hover: None, send: false };
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        let t = std::time::Instant::now();
        for _ in 0..5 {
            draw(&mut buf, lw, lh, 1.0, pw, ph, &v);
        }
        let ms = t.elapsed().as_secs_f64() * 1000.0 / 5.0;
        println!("a pinned 1920 x 1080 picture at 125 %: {ms:.1} ms a frame");
        // (generous: a slow test machine is not a failure, a drawing three times over is)
        assert!(ms < 250.0, "{ms:.1} ms a frame");
    }

    #[test]
    fn a_pin_has_mark_up_where_the_card_has_it() {
        // (the history's gate, as the card's)
        assert_eq!(MARK_UP, crate::ui::history::MARK_UP);
        assert_eq!(MARK_UP, crate::ui::thumb::MARKS_UP);
        let names = |pw, ph, send| items_with(pw, ph, 1.0, send).into_iter().map(|(i, _)| i).collect::<Vec<_>>();
        let has = |v: &[Item]| v.contains(&Item::MarkUp);
        assert_eq!(has(&names(400, 300, false)), MARK_UP);
        assert_eq!(has(&names(400, 300, true)), MARK_UP);
        // the buttons that were there are where they were: the pen comes after them, and
        // the button for another computer after the pen
        let (with, sent) = (names(400, 300, false), names(400, 300, true));
        let print: Vec<Item> = if crate::ui::print::PRINTS { vec![Item::Print] } else { Vec::new() };
        let pen: Vec<Item> = if MARK_UP { vec![Item::MarkUp] } else { Vec::new() };
        assert_eq!(with, [vec![Item::Close, Item::Save, Item::Copy], print.clone(), pen.clone()].concat());
        assert_eq!(sent, [vec![Item::Close, Item::Save, Item::Copy], print, pen, vec![Item::Send]].concat());
        let its = items_with(400, 300, 1.0, true);
        for (a, (_, ra)) in its.iter().enumerate() {
            assert!(ra[0] >= 6.0 && ra[0] + ra[2] <= 394.0, "{ra:?}");
            for (_, rb) in its.iter().skip(a + 1) {
                assert!(rb[0] + rb[2] <= ra[0], "{ra:?} {rb:?}");
            }
        }
        // (a picture too narrow for them all keeps only the close button, as before)
        assert_eq!(names(60, 300, false), vec![Item::Close]);
        // only the pen says what it does, as the card says it
        assert_eq!(says(Item::MarkUp), Some("Mark up"));
        for it in [Item::Copy, Item::Save, Item::Close, Item::Send, Item::Print] {
            assert_eq!(says(it), None);
        }
        // its words stand under it, within the picture, or not at all
        for s in [1.0f32, 1.5, 2.0] {
            let (pw, ph) = ((400.0 * s) as i32, (300.0 * s) as i32);
            let Some((_, b)) = items_with(pw, ph, s, true).into_iter().find(|(i, _)| *i == Item::MarkUp) else { return };
            let tw = crate::text::measure("Mark up", crate::text::Font::Body, s).0 as f32;
            let r = says_at(b, tw, pw, ph, s).expect("room for the words");
            assert!(r[0] >= 0.0 && r[0] + r[2] <= pw as f32 && r[1] >= b[1] + b[3] && r[1] + r[3] <= ph as f32, "{r:?}");
            assert!(r[2] >= tw + 8.0 && (r[0] + r[2] / 2.0 - b[0] - b[2] / 2.0).abs() <= 1.0);
            assert_eq!(says_at(b, tw, pw, (40.0 * s) as i32, s), None);
            assert_eq!(says_at(b, tw, (tw + 10.0) as i32, ph, s), None);
        }
    }

    #[test]
    fn the_pen_is_drawn_and_nothing_else_of_the_pin_changed() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (iw, ih, s) = (400u32, 300u32, 1.0f32);
        let img = Image { w: iw, h: ih, px: [40u8, 90, 200, 255].repeat((iw * ih) as usize) };
        let pm = prepare(&img).unwrap();
        let m = (M * s).round() as i32;
        let (lw, lh) = (iw as i32 + 2 * m, ih as i32 + 2 * m);
        let render = |over: bool, hover: Option<Item>| {
            let mut buf = vec![0u8; (lw * lh * 4) as usize];
            draw(&mut buf, lw, lh, s, iw as i32, ih as i32, &View { pm: &pm, zoom: 1.0, over, hover, send: false });
            buf
        };
        let part = |buf: &[u8], r: [f32; 4]| {
            let mut out = Vec::new();
            for y in r[1] as i32..(r[1] + r[3]) as i32 {
                let i = (((m + y) * lw + m + r[0] as i32) * 4) as usize;
                out.extend_from_slice(&buf[i..i + r[2] as usize * 4]);
            }
            out
        };
        let (rest, over, copy) = (render(false, None), render(true, None), render(true, Some(Item::Copy)));
        let its = items_with(iw as i32, ih as i32, s, false);
        let Some((_, pen)) = its.iter().find(|(i, _)| *i == Item::MarkUp).copied() else {
            // (no Mark up here: no button, and no words)
            assert_eq!(render(true, Some(Item::MarkUp)), over);
            return;
        };
        // away from the pointer the pin shows no button at all; under it, the pen's tile
        let flat = [40u8, 90, 200, 255].repeat((pen[2] * pen[3]) as usize);
        assert_eq!(part(&rest, pen), flat);
        assert_ne!(part(&over, pen), flat);
        // pointed at, its tile lights and its words stand under it; another button pointed
        // at leaves the pen's tile alone and writes nothing
        let hot = render(true, Some(Item::MarkUp));
        assert_ne!(part(&hot, pen), part(&over, pen));
        assert_eq!(part(&copy, pen), part(&over, pen));
        let tw = crate::text::measure("Mark up", crate::text::Font::Body, s).0 as f32;
        let words = says_at(pen, tw, iw as i32, ih as i32, s).unwrap();
        assert_ne!(part(&hot, words), part(&over, words));
        assert_eq!(part(&copy, words), part(&over, words));
        // (words light on dark, or dark on light: readable on their plate whatever the picture)
        let mid = part(&hot, [words[0] + 3.0, words[1] + 3.0, 1.0, 1.0]);
        let plate = (mid[0] as u32) << 0 | (mid[1] as u32) << 8 | (mid[2] as u32) << 16;
        assert!(crate::draw::contrast(soft(), plate) >= 4.5, "{plate:06x}");
    }

    #[test]
    fn each_corner_is_found_and_the_middle_is_not_one() {
        let (w, h) = (400, 300);
        assert_eq!(corner_at(2.0, 2.0, w, h, 1.0), Some(Corner::TopLeft));
        assert_eq!(corner_at(397.0, 2.0, w, h, 1.0), Some(Corner::TopRight));
        assert_eq!(corner_at(2.0, 297.0, w, h, 1.0), Some(Corner::BottomLeft));
        assert_eq!(corner_at(397.0, 297.0, w, h, 1.0), Some(Corner::BottomRight));
        for (x, y) in [(200.0, 150.0), (200.0, 2.0), (2.0, 150.0), (397.0, 150.0), (200.0, 297.0)] {
            assert_eq!(corner_at(x, y, w, h, 1.0), None, "{x} {y}");
        }
        // (beside the picture there is nothing)
        assert_eq!(corner_at(-1.0, 2.0, w, h, 1.0), None);
        assert_eq!(corner_at(400.0, 299.0, w, h, 1.0), None);
        // (a larger scaling gives a larger grip)
        assert_eq!(corner_at(30.0, 30.0, w, h, 1.0), None);
        assert_eq!(corner_at(30.0, 30.0, w, h, 2.0), Some(Corner::TopLeft));
    }

    #[test]
    fn a_small_picture_keeps_a_middle_to_move_it_by() {
        for (w, h) in [(48, 48), (60, 200), (200, 50), (20, 20)] {
            assert_eq!(corner_at(w as f32 / 2.0, h as f32 / 2.0, w, h, 2.0), None, "{w}x{h}");
        }
    }

    #[test]
    fn a_corner_drag_keeps_the_pictures_shape_and_its_limits() {
        let (iw, ih) = (800u32, 600u32);
        assert!((zoom_for(400.0, 300.0, iw, ih) - 0.5).abs() < 0.001);
        // (the larger of the two wishes counts)
        assert!((zoom_for(400.0, 600.0, iw, ih) - 1.0).abs() < 0.001);
        assert!((zoom_for(1600.0, 10.0, iw, ih) - 2.0).abs() < 0.001);
        assert_eq!(zoom_for(1.0, 1.0, iw, ih), least_zoom(iw, ih));
        // (a full screen pinned goes down to 200 pixels across, not a quarter of the screen)
        let z = zoom_for(1.0, 1.0, 2560, 1440);
        assert_eq!(size(2560, 1440, z).0, 200);
        assert_eq!(zoom_for(1e6, 1e6, iw, ih), ZOOM_MAX);
        // (a small picture is not made smaller than can be held)
        let z = zoom_for(1.0, 1.0, 60, 60);
        assert!(size(60, 60, z).0 >= 48);
        // (and the same limits as the wheel: neither goes past the other)
        let mut wheel = 1.0;
        for _ in 0..100 {
            wheel = zoomed(wheel, false, iw, ih);
        }
        assert!((wheel - zoom_for(0.0, 0.0, iw, ih)).abs() < 0.001);
    }

    #[test]
    fn the_corner_across_stays_where_it_is() {
        let (x, y, pw, ph, nw, nh) = (100, 200, 400, 300, 200, 150);
        assert_eq!(anchored(Corner::BottomRight, x, y, pw, ph, nw, nh), (100, 200));
        // (the right edge stays at 500, the bottom edge at 500)
        let (nx, ny) = anchored(Corner::TopLeft, x, y, pw, ph, nw, nh);
        assert_eq!((nx + nw, ny + nh), (x + pw, y + ph));
        let (nx, ny) = anchored(Corner::BottomLeft, x, y, pw, ph, nw, nh);
        assert_eq!((nx + nw, ny), (x + pw, y));
        let (nx, ny) = anchored(Corner::TopRight, x, y, pw, ph, nw, nh);
        assert_eq!((nx, ny + nh), (x, y + ph));
    }

    #[test]
    fn the_sign_of_a_copy_lies_on_the_picture_and_its_room() {
        let (pw, ph, s) = (200, 120, 1.0);
        let m = (M * s).round() as i32;
        let (lw, lh) = (pw + 2 * m, ph + 2 * m);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        draw_signal(&mut buf, lw, lh, s, pw, ph, "Copied", 0.15);
        // (the band reaches out from the picture's edge, within the room around it)
        let a = |x: i32, y: i32| buf[((y * lw + x) * 4 + 3) as usize];
        // (with less motion asked of the system there is no pulse, only the chip)
        if !crate::ui::anim::reduced() {
            assert!(a(m + pw / 2, m - 3) > 0, "the band above the picture");
        }
        assert_eq!(a(2, 2), 0, "nothing in the far corner");
        // (no chip on the picture: its word is said by the pointer, win/signal.rs `chip_at`;
        // the middle has at most the pulse's faint tint)
        assert!(a(m + pw / 2, m + ph / 2) < 100, "{}", a(m + pw / 2, m + ph / 2));
        // (over: nothing)
        let mut none = vec![0u8; buf.len()];
        draw_signal(&mut none, lw, lh, s, pw, ph, "Copied", crate::ui::signal::CHIP_S);
        assert!(none.iter().all(|b| *b == 0));
    }

    /// The buttons fade in as the pointer comes and out as it goes; from button to button the
    /// one left fades out (120 ms) while the new one fades in (90 ms); one held down is firmer at
    /// once and eases back in 90 ms. With less motion all of it at once (audit P06).
    #[test]
    fn the_buttons_ease_in_and_out_and_one_held_down_is_firmer() {
        use crate::ui::anim::{test_clock, test_reduced};
        let ms = |t: u64| test_clock(Some(10_000_000 + t * 1000));
        ms(0);
        let mut l: Lit<Item> = Lit::still(false, None);
        assert!(!l.step(false, None));
        assert!(l.step(true, Some(Item::Copy)));
        assert_eq!((l.tools, l.of(Item::Copy)), (0.0, 0.0));
        ms(45);
        l.step(true, Some(Item::Copy));
        assert!((l.tools - 0.5).abs() < 0.02 && (l.of(Item::Copy) - 0.5).abs() < 0.02, "{} {}", l.tools, l.of(Item::Copy));
        ms(90);
        assert!(!l.step(true, Some(Item::Copy)));
        assert_eq!((l.tools, l.of(Item::Copy)), (1.0, 1.0));
        // to the next button
        assert!(l.step(true, Some(Item::Save)));
        assert_eq!((l.of(Item::Copy), l.of(Item::Save)), (1.0, 0.0));
        ms(140);
        l.step(true, Some(Item::Save));
        assert!((l.of(Item::Copy) - 0.583).abs() < 0.02, "{}", l.of(Item::Copy));
        assert!((l.of(Item::Save) - 0.556).abs() < 0.02, "{}", l.of(Item::Save));
        ms(215);
        assert!(!l.step(true, Some(Item::Save)));
        assert_eq!((l.of(Item::Copy), l.of(Item::Save)), (0.0, 1.0));
        // held down: firmer than any hover at once, back to the hover in 90 ms once let go
        l.press.down(Some(Item::Save));
        assert_eq!(l.of(Item::Save), 1.5);
        assert!(!l.busy());
        l.press.release();
        assert!(l.busy());
        ms(260);
        assert!((l.of(Item::Save) - 1.25).abs() < 0.02, "{}", l.of(Item::Save));
        ms(310);
        assert!(!l.step(true, Some(Item::Save)));
        assert_eq!(l.of(Item::Save), 1.0);
        // the pointer leaves: the buttons fade out in 120 ms
        l.step(false, None);
        ms(360);
        l.step(false, None);
        assert!(l.tools > 0.5 && l.tools < 0.65, "{}", l.tools);
        ms(410);
        l.step(false, None);
        ms(460);
        assert!(!l.step(false, None));
        assert_eq!(l.tools, 0.0);
        test_clock(None);
        // with less motion: at once
        test_reduced(Some(true));
        let mut l: Lit<Item> = Lit::still(false, None);
        l.step(false, None);
        assert!(!l.step(true, Some(Item::Copy)));
        assert_eq!((l.tools, l.of(Item::Copy)), (1.0, 1.0));
        assert!(!l.step(true, Some(Item::Save)));
        assert_eq!((l.of(Item::Copy), l.of(Item::Save)), (0.0, 1.0));
        l.press.down(Some(Item::Save));
        l.press.release();
        assert_eq!(l.of(Item::Save), 1.0);
        test_reduced(None);
    }

    /// Everything the buttons draw lies in `tools_rects`, and a frame of the buttons alone
    /// (what lay under them put back, then the buttons as they are now) is exactly the whole
    /// drawing: a pin's hover and press frames never draw the picture again.
    #[test]
    fn a_frame_of_the_buttons_alone_is_the_whole_drawing() {
        let img = Image { w: 300, h: 200, px: (0..300 * 200).flat_map(|i| [(i % 251) as u8, (i % 7 * 30) as u8, 120, 255]).collect() };
        let pm = prepare(&img).unwrap();
        for s in [1.0f32, 2.0] {
            let (pw, ph) = size(300, 200, s);
            let m = (M * s).round() as i32;
            let (lw, lh) = (pw + 2 * m, ph + 2 * m);
            let n = (lw * lh * 4) as usize;
            let v = |hover| View { pm: &pm, zoom: s, over: true, hover, send: true };
            let (va, vb) = (v(Some(Item::MarkUp)), v(Some(Item::Copy)));
            let a = Lit::still(true, Some(Item::MarkUp));
            let mut b = Lit::still(true, Some(Item::Copy));
            b.tools = 0.6;
            b.press.down(Some(Item::Save));
            // (the bare drawing, and where the buttons may draw)
            let mut bare = vec![0u8; n];
            draw_bare(&mut bare, lw, lh, s, pw, ph, &va, false);
            let rects = tools_rects(lw, lh, s, pw, ph, true);
            assert_eq!(rects.len(), 2);
            let mut whole = vec![0u8; n];
            draw_lit(&mut whole, lw, lh, s, pw, ph, &va, false, &a);
            assert!(whole != bare);
            for (i, (x, y)) in whole.chunks_exact(4).zip(bare.chunks_exact(4)).enumerate() {
                if x != y {
                    let (px, py) = (i as i32 % lw, i as i32 / lw);
                    assert!(rects.iter().any(|r| px >= r[0] && px < r[2] && py >= r[1] && py < r[3]), "drawn outside the buttons' parts at {px}, {py} ({s})");
                }
            }
            // a frame of the buttons alone, after another hover and a press
            let parts: Vec<Vec<u8>> = rects.iter().map(|r| part_of(&bare, lw, *r)).collect();
            let mut frame = whole.clone();
            for (r, p) in rects.iter().zip(&parts) {
                put_part(&mut frame, lw, *r, p);
            }
            assert!(frame == bare);
            draw_tools(&mut frame, lw, lh, s, pw, ph, &vb, &b);
            let mut want = vec![0u8; n];
            draw_lit(&mut want, lw, lh, s, pw, ph, &vb, false, &b);
            assert!(frame == want, "the buttons' frame differs from the whole drawing ({s})");
            // (part of the way in: between the bare drawing and the whole one)
            assert!(want != whole && want != bare);
            // (and at rest exactly as before: the eased drawing at its end is `draw_with`'s)
            let mut old = vec![0u8; n];
            draw_with(&mut old, lw, lh, s, pw, ph, &va, false);
            assert!(old == whole);
            let none = Lit::still(false, None);
            let mut gone = vec![0u8; n];
            draw_lit(&mut gone, lw, lh, s, pw, ph, &va, false, &none);
            assert!(gone == bare);
        }
    }
}
