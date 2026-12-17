//! Drawing with tiny-skia. Buffers are BGRA as Windows wants them, so colours swap R and B.

use tiny_skia::*;

/// The look of every surface: 0 dark, 1 light, 2 OLED (nearly black). Chosen in the tray panel.
static THEME: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn set_theme(t: u8) {
    THEME.store(t.min(2), std::sync::atomic::Ordering::Relaxed);
}

pub fn theme() -> u8 {
    THEME.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn pick(dark: u32, light: u32, oled: u32) -> u32 {
    [dark, light, oled][theme() as usize]
}

/// Text.
pub fn ink() -> u32 {
    pick(0xf3f5f8, 0x1a1c21, 0xf5f6f8)
}

/// Text one step quieter (labels of settings).
pub fn soft() -> u32 {
    pick(0xdfe3e9, 0x2a2e35, 0xe3e6ea)
}

/// Secondary text and quiet icons.
pub fn muted() -> u32 {
    pick(0xb3bbc6, 0x566070, 0xb0b7c1)
}

/// Secondary text under the mouse.
pub fn muted_hot() -> u32 {
    pick(0xc5cdd7, 0x394150, 0xc8ced6)
}

/// The quietest text (version, shortcuts).
pub fn faint() -> u32 {
    pick(0x959ca6, 0x6b7480, 0x8e959f)
}

/// Secondary words that must still read at 4.5 to 1 wherever the glass is (a status line, a
/// hint, a version, an expiry): `muted` on the dark themes; on the light one `soft`, as its
/// glass takes on what lies behind it and can be as dark as #b0b5c4, where `muted` and
/// `faint` read at 2.2 to 3.8 to 1 (the audit of 15 Dec 2026, ideas/audit-anim).
pub fn quiet() -> u32 {
    if theme() == 1 { soft() } else { muted() }
}

/// Text and icons that cannot be used right now.
pub fn dimmed() -> u32 {
    pick(0x7a8492, 0x9aa2ad, 0x6f7781)
}

/// The icon of the tool in use, on its accent tile.
pub fn tool_ink() -> u32 {
    pick(0xcfe2ff, 0x0b4fae, 0xcfe2ff)
}

/// The colour of the see-through layers laid over the glass (cards, hover, hairlines): light
/// on the dark themes, dark on the light one.
pub fn layer() -> u32 {
    pick(0xffffff, 0x000000, 0xffffff)
}

/// How strong such a layer is: a dark layer needs less than a light one to show the same,
/// and on the black theme, where the glass gives no light of its own, a light layer needs a
/// shade more (the owner's eye, 2 Dec 2026: the lines were too hard to see on OLED).
pub fn la(a: u8) -> u8 {
    match theme() {
        1 => ((a as u32 * 6 / 10).max(5)) as u8,
        2 => (a as u32 * 14 / 10).min(255) as u8,
        _ => a,
    }
}

/// The tint of the glass, and what a panel is filled with where glass is not possible.
pub fn glass_rgb() -> u32 {
    pick(0x1e2127, 0xf3f4f7, 0x000000)
}

pub fn solid_rgb() -> u32 {
    pick(0x2a2e35, 0xf8f9fb, 0x0b0b0c)
}
pub const ACCENT: u32 = 0x4a90ff;
/// The fill behind white words: a chosen chip or segment, the chosen tab, a main button, the
/// lit row of a menu. It is the accent's own hue, darker, so that white on it reads at 5.5 to 1
/// (on `ACCENT` itself it was 3.1 to 1, too little for small words). `ACCENT` stays for what
/// carries no words: glows, outlines, the hover tile, sliders and switches.
pub const ACCENT_FILL: u32 = 0x2466c9;
/// How much white a main button takes on while it is pointed at (of 255): as much as leaves
/// its white word above 4.5 to 1.
pub const FILL_LIT: u8 = 20;

/// How far apart two colours are in lightness, as WCAG counts it: 1 (the same) to 21 (black on
/// white). Small words want 4.5 or more.
#[cfg(test)]
pub fn contrast(a: u32, b: u32) -> f32 {
    let lum = |rgb: u32| {
        let ch = |v: u32| {
            let c = (v & 0xff) as f32 / 255.0;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(rgb >> 16) + 0.7152 * ch(rgb >> 8) + 0.0722 * ch(rgb)
    };
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}
pub const RED: u32 = 0xff453a;
/// The fill behind white words on a button that removes or ends something, as `ACCENT_FILL`
/// is for the accent: red's own hue, darker, so that white on it reads at 5.5 to 1 (on `RED`
/// itself it was 3.4 to 1). `RED` stays for what carries no words: glows, the hover tile.
pub const RED_FILL: u32 = 0xc4302b;

/// The words and the icon (`Icon::Warn`) of something that went wrong, the same in every
/// window: a red that reads at 4.5 to 1 or more on the theme's glass (the bright `RED` did
/// not on the light theme, nor the amber some windows used).
pub fn warn() -> u32 {
    WARN[theme() as usize]
}
/// `warn` in the dark, the light and the OLED theme.
pub const WARN: [u32; 3] = [0xff6b61, 0xa8221b, 0xff6b61];

/// A colour of the panel's action icons (`ui::panel::ACTS`) as this theme shows it: the pastels
/// are made for dark glass; on the light theme the same hues, darker, so that the icons stand
/// at 3 to 1 or more.
pub fn tinted(rgb: u32) -> u32 {
    if theme() == 1 { tinted_light(rgb) } else { rgb }
}

/// `tinted` on the light theme.
pub fn tinted_light(rgb: u32) -> u32 {
    let ch = |sh: u32| ((rgb >> sh) & 0xff) * 56 / 100;
    ch(16) << 16 | ch(8) << 8 | ch(0)
}

pub fn col(rgb: u32, a: u8) -> Color {
    Color::from_rgba8(
        (rgb & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        ((rgb >> 16) & 0xff) as u8,
        a,
    )
}

pub fn paint(rgb: u32, a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(col(rgb, a));
    p.anti_alias = true;
    p
}

pub fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.01);
    let k = r * 0.5523;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

/// A freeform outline as a closed path, moved by (dx, dy); None with fewer than three points.
pub fn outline_path(pts: &[(f32, f32)], dx: f32, dy: f32) -> Option<Path> {
    if pts.len() < 3 {
        return None;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0 + dx, pts[0].1 + dy);
    for &(x, y) in &pts[1..] {
        pb.line_to(x + dx, y + dy);
    }
    pb.close();
    pb.finish()
}

/// How much of each pixel of a w x h picture lies inside the outline (moved by (dx, dy)), 0
/// to 255, with a smooth edge; where the outline crosses itself, all it goes around is inside.
pub fn outline_cover(pts: &[(f32, f32)], dx: f32, dy: f32, w: u32, h: u32) -> Option<Vec<u8>> {
    let path = outline_path(pts, dx, dy)?;
    let mut mask = Mask::new(w, h)?;
    mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
    Some(mask.data().to_vec())
}

/// A freeform outline drawn as a line, with a dark edge under it so it shows on any picture.
pub fn stroke_outline(pm: &mut PixmapMut, pts: &[(f32, f32)], width: f32, rgb: u32) {
    if let Some(p) = outline_path(pts, 0.0, 0.0) {
        let under = Stroke { width: width + 2.0, line_join: LineJoin::Round, ..Default::default() };
        pm.stroke_path(&p, &paint(0x000000, 110), &under, Transform::identity(), None);
        let st = Stroke { width, line_join: LineJoin::Round, ..Default::default() };
        pm.stroke_path(&p, &paint(rgb, 255), &st, Transform::identity(), None);
    }
}

/// A line drawn by hand that is not closed yet, drawn as `stroke_outline` draws an outline.
pub fn stroke_open(pm: &mut PixmapMut, pts: &[(f32, f32)], width: f32, rgb: u32) {
    if pts.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for &(x, y) in &pts[1..] {
        pb.line_to(x, y);
    }
    if let Some(p) = pb.finish() {
        let under = Stroke { width: width + 2.0, line_join: LineJoin::Round, line_cap: LineCap::Round, ..Default::default() };
        pm.stroke_path(&p, &paint(0x000000, 110), &under, Transform::identity(), None);
        let st = Stroke { width, line_join: LineJoin::Round, line_cap: LineCap::Round, ..Default::default() };
        pm.stroke_path(&p, &paint(rgb, 255), &st, Transform::identity(), None);
    }
}

pub fn fill_rrect(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, rgb: u32, a: u8) {
    if let Some(p) = rrect(x, y, w, h, r) {
        pm.fill_path(&p, &paint(rgb, a), FillRule::Winding, Transform::identity(), None);
    }
}

/// A hairline (or thicker) stroke that sits just inside the given rectangle.
pub fn stroke_rrect(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, sw: f32, rgb: u32, a: u8) {
    let h2 = sw / 2.0;
    if let Some(p) = rrect(x + h2, y + h2, w - sw, h - sw, (r - h2).max(0.01)) {
        let stroke = Stroke { width: sw, ..Default::default() };
        pm.stroke_path(&p, &paint(rgb, a), &stroke, Transform::identity(), None);
    }
}

/// The glowing tile under what the pointer is on, the same everywhere in Skyshot (the capture's
/// toolbar and round menu, the panel, Settings, the history, Devices, the welcome): the accent
/// colour (red for what ends or records) with a soft glow round it. `on` is how much it shows
/// (0 to 1); `strong` for a single button, softer for a whole row; `sc` the scaling.
pub fn hover_tile(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, on: f32, danger: bool, strong: bool, sc: f32) {
    if on <= 0.01 || w <= 0.0 || h <= 0.0 {
        return;
    }
    let (hl, edge, k) = lit_colors(danger);
    let glow: &[(f32, f32)] = if strong { &[(10.0, 6.0), (6.0, 11.0), (3.0, 20.0)] } else { &[(7.0, 5.0), (3.5, 10.0)] };
    if let Some(path) = rrect(x, y, w, h, r) {
        for (wd, a) in glow {
            pm.stroke_path(&path, &paint(hl, (a * on) as u8), &Stroke { width: wd * sc, ..Default::default() }, Transform::identity(), None);
        }
    }
    let fill = if strong { 110.0 } else { 52.0 } * k;
    fill_rrect(pm, x, y, w, h, r, hl, (fill * on) as u8);
    stroke_rrect(pm, x, y, w, h, r, 1.0, edge, ((if strong { 150.0 } else { 110.0 }) * on) as u8);
}

/// The colours of a lit or in-use tile in the current theme: the colour, its edge, and how much
/// of the colour a fill takes (a light theme needs less of it for the same weight).
pub fn lit_colors(danger: bool) -> (u32, u32, f32) {
    let hl = if danger { RED } else { ACCENT };
    if theme() == 1 {
        (hl, hl, 0.7)
    } else {
        (hl, if danger { 0xff8a80 } else { 0x97c0ff }, 1.0)
    }
}

/// The colour of an icon on a lit tile: white on the dark themes; on the light one, where the
/// tile is pale, a deep blue (a deep red on a red tile).
pub fn lit_ink(danger: bool) -> u32 {
    match (theme() == 1, danger) {
        (true, true) => 0xb3261e,
        (true, false) => 0x0d5be0,
        _ => 0xffffff,
    }
}

/// How large the X that closes a window is in its header (design units), the same in every
/// window (history, Settings, welcome, Devices, Print, Trim; audit V13). The floating pin keeps
/// its own, on its darker tile.
pub const CLOSE_GLYPH: f32 = 14.0;

/// The colour of a window's closing X: quiet at rest (`quiet`, 4.5 to 1 on every theme's glass),
/// the red tile's ink under the pointer.
pub fn close_ink(hot: bool) -> u32 {
    if hot { lit_ink(true) } else { quiet() }
}

/// The tile under what is in use (the tool, its variant): the accent, quieter than the hover tile.
pub fn in_use_tile(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, on: f32) {
    let (hl, edge, k) = lit_colors(false);
    fill_rrect(pm, x, y, w, h, r, hl, (64.0 * k * on) as u8);
    stroke_rrect(pm, x, y, w, h, r, 1.0, edge, (90.0 * on) as u8);
}

pub fn fill_rect(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, rgb: u32, a: u8) {
    if let Some(r) = Rect::from_xywh(x, y, w, h) {
        let mut p = paint(rgb, a);
        p.anti_alias = false;
        pm.fill_rect(r, &p, Transform::identity(), None);
    }
}

pub fn fill_circle(pm: &mut PixmapMut, cx: f32, cy: f32, r: f32, rgb: u32, a: u8) {
    if let Some(p) = PathBuilder::from_circle(cx, cy, r) {
        pm.fill_path(&p, &paint(rgb, a), FillRule::Winding, Transform::identity(), None);
    }
}

pub fn stroke_circle(pm: &mut PixmapMut, cx: f32, cy: f32, r: f32, w: f32, rgb: u32, a: u8) {
    if let Some(p) = PathBuilder::from_circle(cx, cy, r) {
        let stroke = Stroke { width: w, ..Default::default() };
        pm.stroke_path(&p, &paint(rgb, a), &stroke, Transform::identity(), None);
    }
}

/// An arrow, a double arrow or a plain line from (x1, y1) to (x2, y2); bent when its middle
/// was pulled aside.
#[derive(Clone, Copy, PartialEq)]
pub struct Arrow {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub color: u32,
    pub width: f32,
    /// How many heads: 0 a plain line, 1 an arrow, 2 an arrow at both ends.
    pub heads: u8,
    /// How far its middle was pulled away from the straight line (0, 0: straight).
    pub bx: f32,
    pub by: f32,
}

impl Arrow {
    /// A straight arrow with one head.
    pub fn new(x1: f32, y1: f32, x2: f32, y2: f32, color: u32, width: f32) -> Arrow {
        Arrow { x1, y1, x2, y2, color, width, heads: 1, bx: 0.0, by: 0.0 }
    }

    pub fn bent(&self) -> bool {
        self.bx != 0.0 || self.by != 0.0
    }

    /// The point in its middle (the handle it is bent by).
    pub fn mid(&self) -> (f32, f32) {
        ((self.x1 + self.x2) / 2.0 + self.bx, (self.y1 + self.y2) / 2.0 + self.by)
    }

    /// The control point of its curve (a quadratic one through `mid`).
    pub fn ctrl(&self) -> (f32, f32) {
        ((self.x1 + self.x2) / 2.0 + 2.0 * self.bx, (self.y1 + self.y2) / 2.0 + 2.0 * self.by)
    }

    /// A point of its curve, t from 0 to 1.
    pub fn at(&self, t: f32) -> (f32, f32) {
        let (cx, cy) = self.ctrl();
        let v = 1.0 - t;
        (v * v * self.x1 + 2.0 * v * t * cx + t * t * self.x2, v * v * self.y1 + 2.0 * v * t * cy + t * t * self.y2)
    }
}

/// The shapes besides the rectangle.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ShapeKind {
    Ellipse,
    /// A rectangle filled with the colour: hides what is under it completely.
    Filled,
    Triangle,
    Star,
    /// A check mark.
    Check,
}

/// How much larger a lens shows its place.
pub const LENS_ZOOM: f32 = 2.0;

/// Something drawn over the screenshot, in the order it was made.
#[derive(Clone, PartialEq)]
pub enum Mark {
    Arrow(Arrow),
    /// A rectangle whose contents are blurred; `k` is how strongly (1: beyond reading at the
    /// usual size setting, less and more with the size slider).
    Blur { l: f32, t: f32, r: f32, b: f32, k: f32 },
    /// A shape drawn by hand whose contents are blurred: the box (l, t) to (r, b) around it,
    /// and its outline as parts (0 to 1) of the box's width and height, so that moving and
    /// resizing the box take the outline along.
    BlurShape { l: f32, t: f32, r: f32, b: f32, k: f32, pts: Vec<(f32, f32)> },
    /// A rectangle whose contents are turned into squares; `k` is how large they are (as for
    /// the blur).
    Pixel { l: f32, t: f32, r: f32, b: f32, k: f32 },
    /// The outline of a rectangle.
    Rect { l: f32, t: f32, r: f32, b: f32, color: u32, width: f32 },
    /// A numbered step: a filled circle of radius `r` around (x, y) with `n` in it.
    Step { x: f32, y: f32, n: u32, color: u32, r: f32 },
    /// A line of text with its top-left corner at (x, y), `px` pixels high.
    Text { x: f32, y: f32, text: String, color: u32, px: f32 },
    /// Text in a bubble whose tail points at (x, y); (dx, dy) is how far the bubble was moved
    /// from its own place beside that point (the tail's tip is moved by its handle).
    Callout { x: f32, y: f32, text: String, color: u32, px: f32, dx: f32, dy: f32 },
    /// Text on a plate of the colour, with its top-left corner at (x, y): it reads on any
    /// background.
    Label { x: f32, y: f32, text: String, color: u32, px: f32 },
    /// One of the other shapes (see `ShapeKind`), in the box (l, t) to (r, b).
    Shape { l: f32, t: f32, r: f32, b: f32, color: u32, width: f32, kind: ShapeKind },
    /// A line drawn by hand; `marker` makes it broad and see-through, like a highlighter pen.
    Pen { pts: Vec<(f32, f32)>, color: u32, width: f32, marker: bool },
    /// A spotlight: everything else on the picture is dimmed (see `draw_spots`).
    Spot { l: f32, t: f32, r: f32, b: f32 },
    /// A round lens in the box (l, t) to (r, b) that shows the place around (sx, sy) larger.
    Lens { l: f32, t: f32, r: f32, b: f32, sx: f32, sy: f32 },
}

/// How large the plate around a text is: (width, height, the space around the text).
pub fn label_size(text: &str, px: f32) -> (f32, f32, f32) {
    let (tw, th) = crate::text::measure_px(if text.is_empty() { "Ag" } else { text }, px);
    let pad = (px * 0.5).round();
    ((tw as f32 + 2.0 * pad).round(), (th as f32 + pad * 1.3).round(), pad)
}

/// Where a callout's bubble is of its own accord, for its tail's tip, text and text height:
/// (left, top, width, height, the space around the text).
pub fn callout_box(x: f32, y: f32, text: &str, px: f32) -> (f32, f32, f32, f32, f32) {
    let (w, h, pad) = label_size(text, px);
    ((x + px * 0.5).round(), (y - px * 0.9 - h).round(), w, h, pad)
}

/// The centre and the radius of a lens in its box.
pub fn lens_circle(l: f32, t: f32, r: f32, b: f32) -> (f32, f32, f32) {
    ((l + r) / 2.0, (t + b) / 2.0, ((r - l).abs().min((b - t).abs()) / 2.0).max(1.0))
}

/// The corners of a shape's outline in its box (an ellipse as many short stretches), and
/// whether the outline closes.
fn shape_points(kind: ShapeKind, l: f32, t: f32, r: f32, b: f32) -> (Vec<(f32, f32)>, bool) {
    let (cx, cy, rx, ry) = ((l + r) / 2.0, (t + b) / 2.0, (r - l) / 2.0, (b - t) / 2.0);
    match kind {
        ShapeKind::Ellipse => ((0..40).map(|i| (i as f32 / 40.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| (cx + rx * c, cy + ry * s)).collect(), true),
        ShapeKind::Triangle => (vec![(cx, t), (r, b), (l, b)], true),
        ShapeKind::Star => (
            (0..10)
                .map(|i| {
                    let k = if i % 2 == 1 { 0.45 } else { 1.0 };
                    let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                    (cx + rx * k * a.cos(), cy + ry * k * a.sin())
                })
                .collect(),
            true,
        ),
        ShapeKind::Check => (vec![(l + (r - l) * 0.06, t + (b - t) * 0.55), (l + (r - l) * 0.38, t + (b - t) * 0.92), (l + (r - l) * 0.94, t + (b - t) * 0.08)], false),
        ShapeKind::Filled => (vec![(l, t), (r, t), (r, b), (l, b)], true),
    }
}

/// How near (x, y) is to the stretch from a to b.
fn seg_dist(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let k = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy).max(0.001)).clamp(0.0, 1.0);
    ((a.0 + k * dx - x).powi(2) + (a.1 + k * dy - y).powi(2)).sqrt()
}

/// A line drawn by hand, made calm: every point moves towards its neighbours, a few times over.
pub fn smooth(pts: &mut [(f32, f32)]) {
    for _ in 0..3 {
        for i in 1..pts.len().saturating_sub(1) {
            pts[i] = ((pts[i - 1].0 + 2.0 * pts[i].0 + pts[i + 1].0) / 4.0, (pts[i - 1].1 + 2.0 * pts[i].1 + pts[i + 1].1) / 4.0);
        }
    }
}

/// How broad a hand-drawn line is for its size setting.
pub fn pen_width(width: f32, marker: bool) -> f32 {
    if marker {
        width * 2.2 + 8.0
    } else {
        (width * 0.6).max(1.5)
    }
}

/// The radius of a numbered step for a size setting (1 to 30) at a display scaling.
pub fn step_r(size: f32, scale: f32) -> f32 {
    ((9.0 + size * 0.9) * scale).round()
}

/// How high typed text is for a size setting (1 to 30) at a display scaling.
pub fn text_px(size: f32, scale: f32) -> f32 {
    ((10.0 + size * 2.4) * scale).round()
}

impl Mark {
    /// The smallest box around the mark: (left, top, right, bottom).
    pub fn bbox(&self) -> (f32, f32, f32, f32) {
        match self {
            Mark::Arrow(a) => {
                let (mx, my) = a.mid();
                (a.x1.min(a.x2).min(mx), a.y1.min(a.y2).min(my), a.x1.max(a.x2).max(mx), a.y1.max(a.y2).max(my))
            }
            Mark::Blur { l, t, r, b, .. } | Mark::BlurShape { l, t, r, b, .. } | Mark::Pixel { l, t, r, b, .. } | Mark::Spot { l, t, r, b } | Mark::Lens { l, t, r, b, .. } | Mark::Rect { l, t, r, b, .. } | Mark::Shape { l, t, r, b, .. } => {
                (l.min(*r), t.min(*b), l.max(*r), t.max(*b))
            }
            Mark::Text { x, y, text, px, .. } => {
                let (w, h) = crate::text::measure_px(text, *px);
                (*x, *y, x + w as f32, y + h as f32)
            }
            Mark::Callout { x, y, text, px, dx, dy, .. } => {
                let (l, t, w, h, _) = callout_box(*x, *y, text, *px);
                let (l, t) = (l + dx, t + dy);
                (l.min(*x), t.min(*y), (l + w).max(*x), (t + h).max(*y))
            }
            Mark::Label { x, y, text, px, .. } => {
                let (w, h, _) = label_size(text, *px);
                (*x, *y, x + w, y + h)
            }
            Mark::Step { x, y, r, .. } => (x - r, y - r, x + r, y + r),
            Mark::Pen { pts, width, marker, .. } => {
                let h = pen_width(*width, *marker) / 2.0;
                let mut bb = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for (x, y) in pts {
                    bb = (bb.0.min(x - h), bb.1.min(y - h), bb.2.max(x + h), bb.3.max(y + h));
                }
                if pts.is_empty() {
                    (0.0, 0.0, 0.0, 0.0)
                } else {
                    bb
                }
            }
        }
    }

    /// Whether a click at (x, y) lands on the mark.
    pub fn hit(&self, x: f32, y: f32, tol: f32) -> bool {
        match self {
            Mark::Arrow(a) => {
                let n = if a.bent() { 14 } else { 1 };
                let near = tol.max(a.width * 0.9);
                (0..n).any(|i| seg_dist(x, y, a.at(i as f32 / n as f32), a.at((i + 1) as f32 / n as f32)) <= near)
            }
            Mark::Pen { pts, width, marker, .. } => {
                let near = tol.max(pen_width(*width, *marker) / 2.0);
                pts.windows(2).any(|w| seg_dist(x, y, w[0], w[1]) <= near)
            }
            Mark::Lens { l, t, r, b, .. } => {
                let (cx, cy, rad) = lens_circle(*l, *t, *r, *b);
                ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() <= rad + tol * 0.5
            }
            Mark::Shape { kind: kind @ (ShapeKind::Ellipse | ShapeKind::Triangle | ShapeKind::Star | ShapeKind::Check), width, .. } => {
                // (its own lines, not the box around it: a star's box is mostly empty. A small
                // one is taken anywhere in its box.)
                let (l, t, r, b) = self.bbox();
                if (r - l).min(b - t) < 4.0 * tol {
                    return x >= l - tol && x <= r + tol && y >= t - tol && y <= b + tol;
                }
                let (pts, closed) = shape_points(*kind, l, t, r, b);
                let near = tol.max(width * 0.6);
                let n = pts.len();
                (0..if closed { n } else { n - 1 }).any(|i| seg_dist(x, y, pts[i], pts[(i + 1) % n]) <= near)
            }
            Mark::Rect { .. } | Mark::Spot { .. } => {
                // (the outline only: the inside stays free for other things)
                let (l, t, r, b) = self.bbox();
                let width = match self {
                    Mark::Rect { width, .. } | Mark::Shape { width, .. } => *width,
                    _ => 0.0,
                };
                let m = tol.max(width * 0.5);
                let outer = x >= l - m && x <= r + m && y >= t - m && y <= b + m;
                let inner = x > l + m && x < r - m && y > t + m && y < b - m;
                outer && !inner
            }
            _ => {
                let (l, t, r, b) = self.bbox();
                x >= l && x <= r && y >= t && y <= b
            }
        }
    }

    /// The points a selected mark can be reshaped by. An arrow has its two ends and its
    /// middle (which bends it); a lens has its four corners and the place it shows.
    pub fn handles(&self) -> Vec<(f32, f32)> {
        match self {
            Mark::Arrow(a) => vec![(a.x1, a.y1), (a.x2, a.y2), a.mid()],
            Mark::Lens { l, t, r, b, sx, sy } => vec![(*l, *t), (*r, *t), (*l, *b), (*r, *b), (*sx, *sy)],
            Mark::Blur { l, t, r, b, .. } | Mark::BlurShape { l, t, r, b, .. } | Mark::Pixel { l, t, r, b, .. } | Mark::Spot { l, t, r, b } | Mark::Rect { l, t, r, b, .. } | Mark::Shape { l, t, r, b, .. } => {
                vec![(*l, *t), (*r, *t), (*l, *b), (*r, *b)]
            }
            Mark::Callout { x, y, .. } => vec![(*x, *y)],
            Mark::Text { .. } | Mark::Label { .. } | Mark::Step { .. } | Mark::Pen { .. } => Vec::new(),
        }
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        match self {
            Mark::Arrow(a) => {
                a.x1 += dx;
                a.x2 += dx;
                a.y1 += dy;
                a.y2 += dy;
            }
            Mark::Blur { l, t, r, b, .. } | Mark::BlurShape { l, t, r, b, .. } | Mark::Pixel { l, t, r, b, .. } | Mark::Spot { l, t, r, b } | Mark::Rect { l, t, r, b, .. } | Mark::Shape { l, t, r, b, .. } => {
                *l += dx;
                *r += dx;
                *t += dy;
                *b += dy;
            }
            Mark::Lens { l, t, r, b, sx, sy } => {
                *l += dx;
                *r += dx;
                *t += dy;
                *b += dy;
                *sx += dx;
                *sy += dy;
            }
            Mark::Text { x, y, .. } | Mark::Callout { x, y, .. } | Mark::Label { x, y, .. } | Mark::Step { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Mark::Pen { pts, .. } => {
                for p in pts.iter_mut() {
                    *p = (p.0 + dx, p.1 + dy);
                }
            }
        }
    }

    /// The mark as it lies on a picture (kx, ky) times as large whose corner was at (ox, oy):
    /// its place, and its thickness, text height and strength by the mean of the two. For a
    /// picture that was shown smaller than it is (`ui::overlay::Laid`).
    pub fn scaled(&self, ox: f32, oy: f32, kx: f32, ky: f32) -> Mark {
        let k = (kx + ky) / 2.0;
        let (fx, fy) = (|x: f32| (x - ox) * kx, |y: f32| (y - oy) * ky);
        let mut m = self.clone();
        match &mut m {
            Mark::Arrow(a) => {
                (a.x1, a.y1, a.x2, a.y2) = (fx(a.x1), fy(a.y1), fx(a.x2), fy(a.y2));
                (a.bx, a.by, a.width) = (a.bx * kx, a.by * ky, a.width * k);
            }
            Mark::Blur { l, t, r, b, k: s } | Mark::BlurShape { l, t, r, b, k: s, .. } | Mark::Pixel { l, t, r, b, k: s } => {
                (*l, *t, *r, *b, *s) = (fx(*l), fy(*t), fx(*r), fy(*b), *s * k);
            }
            Mark::Rect { l, t, r, b, width, .. } | Mark::Shape { l, t, r, b, width, .. } => {
                (*l, *t, *r, *b, *width) = (fx(*l), fy(*t), fx(*r), fy(*b), *width * k);
            }
            Mark::Spot { l, t, r, b } => (*l, *t, *r, *b) = (fx(*l), fy(*t), fx(*r), fy(*b)),
            Mark::Lens { l, t, r, b, sx, sy } => (*l, *t, *r, *b, *sx, *sy) = (fx(*l), fy(*t), fx(*r), fy(*b), fx(*sx), fy(*sy)),
            Mark::Step { x, y, r, .. } => (*x, *y, *r) = (fx(*x), fy(*y), *r * k),
            Mark::Text { x, y, px, .. } | Mark::Label { x, y, px, .. } => (*x, *y, *px) = (fx(*x), fy(*y), *px * k),
            Mark::Callout { x, y, px, dx, dy, .. } => (*x, *y, *px, *dx, *dy) = (fx(*x), fy(*y), *px * k, *dx * kx, *dy * ky),
            Mark::Pen { pts, width, marker, .. } => {
                for p in pts.iter_mut() {
                    *p = (fx(p.0), fy(p.1));
                }
                // (its line is not as thick as its size says: see `pen_width`)
                let (marker, thick) = (*marker, pen_width(*width, *marker) * k);
                *width = if marker { (thick - 8.0) / 2.2 } else { thick / 0.6 };
            }
        }
        m
    }

    /// Moves handle `i` (as numbered by `handles`) to (x, y): turns, stretches and bends an
    /// arrow, resizes a box from that corner, moves the place a lens shows.
    pub fn set_handle(&mut self, i: usize, x: f32, y: f32) {
        match self {
            Mark::Arrow(a) => match i {
                0 => {
                    a.x1 = x;
                    a.y1 = y;
                }
                1 => {
                    a.x2 = x;
                    a.y2 = y;
                }
                _ => {
                    // (near the straight line it snaps back to straight)
                    let (bx, by) = (x - (a.x1 + a.x2) / 2.0, y - (a.y1 + a.y2) / 2.0);
                    let snap = (a.width * 0.8).max(6.0);
                    (a.bx, a.by) = if bx.hypot(by) < snap { (0.0, 0.0) } else { (bx, by) };
                }
            },
            Mark::Lens { sx, sy, .. } if i == 4 => {
                *sx = x;
                *sy = y;
            }
            Mark::Blur { l, t, r, b, .. } | Mark::BlurShape { l, t, r, b, .. } | Mark::Pixel { l, t, r, b, .. } | Mark::Spot { l, t, r, b } | Mark::Lens { l, t, r, b, .. } | Mark::Rect { l, t, r, b, .. } | Mark::Shape { l, t, r, b, .. } => {
                if i.is_multiple_of(2) {
                    *l = x;
                } else {
                    *r = x;
                }
                if i < 2 {
                    *t = y;
                } else {
                    *b = y;
                }
            }
            Mark::Callout { x: tx, y: ty, dx, dy, .. } => {
                // (the tail's tip goes there; the bubble stays where it is)
                *dx += *tx - x;
                *dy += *ty - y;
                (*tx, *ty) = (x, y);
            }
            Mark::Text { .. } | Mark::Label { .. } | Mark::Step { .. } | Mark::Pen { .. } => {}
        }
    }

    /// Its colour, when it has one.
    pub fn color(&self) -> Option<u32> {
        match self {
            Mark::Arrow(a) => Some(a.color),
            Mark::Rect { color, .. } | Mark::Text { color, .. } | Mark::Callout { color, .. } | Mark::Label { color, .. } | Mark::Step { color, .. } | Mark::Shape { color, .. } | Mark::Pen { color, .. } => Some(*color),
            Mark::Blur { .. } | Mark::BlurShape { .. } | Mark::Pixel { .. } | Mark::Spot { .. } | Mark::Lens { .. } => None,
        }
    }

    /// The size setting (1 to 30) that gives it the thickness, height or strength it has,
    /// when it has one (what `set_size` would be given to make it as it is).
    pub fn size(&self, scale: f32) -> Option<f32> {
        if !self.sized() {
            return None;
        }
        Some(match self {
            Mark::Arrow(a) => a.width / scale,
            Mark::Rect { width, .. } | Mark::Shape { width, .. } | Mark::Pen { width, .. } => width / scale,
            Mark::Text { px, .. } | Mark::Callout { px, .. } | Mark::Label { px, .. } => (px / scale - 10.0) / 2.4,
            Mark::Step { r, .. } => (r / scale - 9.0) / 0.9,
            Mark::Blur { k, .. } | Mark::BlurShape { k, .. } | Mark::Pixel { k, .. } => k * 5.0 / scale,
            Mark::Spot { .. } | Mark::Lens { .. } => return None,
        })
    }

    /// Whether the colour means anything for this mark.
    pub fn styled(&self) -> bool {
        !matches!(self, Mark::Blur { .. } | Mark::BlurShape { .. } | Mark::Pixel { .. } | Mark::Spot { .. } | Mark::Lens { .. })
    }

    /// Whether the size means anything for it (for a blur and for pixels: how strong).
    pub fn sized(&self) -> bool {
        // (a filled box has no line to make thicker)
        !matches!(self, Mark::Spot { .. } | Mark::Lens { .. } | Mark::Shape { kind: ShapeKind::Filled, .. })
    }

    pub fn set_color(&mut self, c: u32) {
        match self {
            Mark::Arrow(a) => a.color = c,
            Mark::Rect { color, .. } | Mark::Text { color, .. } | Mark::Callout { color, .. } | Mark::Label { color, .. } | Mark::Step { color, .. } | Mark::Shape { color, .. } | Mark::Pen { color, .. } => *color = c,
            Mark::Blur { .. } | Mark::BlurShape { .. } | Mark::Pixel { .. } | Mark::Spot { .. } | Mark::Lens { .. } => {}
        }
    }

    /// Applies a size setting (1 to 30): line thickness, or the height of text.
    pub fn set_size(&mut self, size: f32, scale: f32) {
        match self {
            Mark::Arrow(a) => a.width = size * scale,
            Mark::Rect { width, .. } | Mark::Shape { width, .. } | Mark::Pen { width, .. } => *width = size * scale,
            Mark::Text { px, .. } | Mark::Callout { px, .. } | Mark::Label { px, .. } => *px = text_px(size, scale),
            Mark::Step { r, .. } => *r = step_r(size, scale),
            Mark::Blur { k, .. } | Mark::BlurShape { k, .. } | Mark::Pixel { k, .. } => *k = strength(size, scale),
            Mark::Spot { .. } | Mark::Lens { .. } => {}
        }
    }
}

/// How strong a blur (or how large the squares) for a size setting (1 to 30): 1 at the usual
/// setting of 5.
pub fn strength(size: f32, scale: f32) -> f32 {
    size * scale / 5.0
}

/// The whole pixel a coordinate falls on. Halves always go up, so that a mark lands on the
/// same pixels wherever the picture is cut (`round` sends 100.5 to 101 but -199.5 to -200:
/// a mark half a pixel off left a strip of the screen unblurred in the copied picture).
fn whole(v: f32) -> i32 {
    (v + 0.5).floor() as i32
}

/// One pass of a plain average, `rad` to each side, along lines of `len` values that lie
/// `step` apart in the buffers; there are `lines` of them, `line` apart.
fn average(src: &[u8], dst: &mut [u8], len: i32, lines: i32, step: i32, line: i32, rad: i32) {
    let n = (2 * rad + 1) as u32;
    for j in 0..lines {
        for ch in 0..3 {
            let at = |i: i32| src[(j * line + i.clamp(0, len - 1) * step + ch) as usize] as u32;
            let mut sum: u32 = (-rad..=rad).map(at).sum();
            for i in 0..len {
                dst[(j * line + i * step + ch) as usize] = (sum / n) as u8;
                sum = sum + at(i + rad + 1) - at(i - rad);
            }
        }
    }
}

/// Blurs what is in the box, `radius` pixels wide, reading and changing only what lies inside
/// `clip` (left, top, right, bottom). The box is made smaller first (a strong blur has no
/// detail to lose), blurred by three passes of a plain average, which together come close
/// to a soft blur, and laid back smoothly: many times less work than at full size.
fn blur_box(pm: &mut PixmapMut, l: f32, t: f32, r: f32, b: f32, radius: f32, clip: (i32, i32, i32, i32)) {
    let pw = pm.width() as i32;
    let (l, t, r, b) = (whole(l).clamp(clip.0, clip.2), whole(t).clamp(clip.1, clip.3), whole(r).clamp(clip.0, clip.2), whole(b).clamp(clip.1, clip.3));
    let (w, h) = (r - l, b - t);
    if w < 1 || h < 1 {
        return;
    }
    let d = ((radius / 2.5) as i32).clamp(1, 8);
    let (sw, sh) = ((w + d - 1) / d, (h + d - 1) / d);
    let rad = ((radius / d as f32).round() as i32).clamp(1, 80);
    let data = pm.data_mut();
    // The small picture: each of its pixels the average of a square of the box.
    let mut a = vec![0u8; (sw * sh * 3) as usize];
    for sy in 0..sh {
        for sx in 0..sw {
            let (x1, y1) = (((sx + 1) * d).min(w), ((sy + 1) * d).min(h));
            let mut sum = [0u32; 3];
            for y in sy * d..y1 {
                for x in sx * d..x1 {
                    let i = (((t + y) * pw + l + x) * 4) as usize;
                    sum[0] += data[i] as u32;
                    sum[1] += data[i + 1] as u32;
                    sum[2] += data[i + 2] as u32;
                }
            }
            let n = ((y1 - sy * d) * (x1 - sx * d)) as u32;
            let o = ((sy * sw + sx) * 3) as usize;
            a[o] = (sum[0] / n) as u8;
            a[o + 1] = (sum[1] / n) as u8;
            a[o + 2] = (sum[2] / n) as u8;
        }
    }
    let mut c = vec![0u8; a.len()];
    for _ in 0..3 {
        // (along the rows from a to c, then along the columns from c back to a)
        average(&a, &mut c, sw, sh, 3, sw * 3, rad);
        average(&c, &mut a, sh, sw, sw * 3, 3, rad);
    }
    // Back at full size, each pixel between the four small ones around it. (In whole numbers:
    // where each column falls between two small ones is worked out once, and each row first
    // mixes its two rows of small ones; with no fractions per pixel this is several times
    // faster on a large screen, and the result is the same to within one step.)
    let cols: Vec<(usize, usize, u32)> = (0..w)
        .map(|x| {
            let fx = ((x as f32 + 0.5) / d as f32 - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = fx.floor() as i32;
            ((x0 * 3) as usize, ((x0 + 1).min(sw - 1) * 3) as usize, (fx.fract() * 256.0) as u32)
        })
        .collect();
    let mut row = vec![0u32; (sw * 3) as usize];
    for y in 0..h {
        let fy = ((y as f32 + 0.5) / d as f32 - 0.5).clamp(0.0, (sh - 1) as f32);
        let (y0, ty) = (fy.floor() as i32, (fy.fract() * 256.0) as u32);
        let y1 = (y0 + 1).min(sh - 1);
        let (r0, r1) = (&a[(y0 * sw * 3) as usize..((y0 + 1) * sw * 3) as usize], &a[(y1 * sw * 3) as usize..((y1 + 1) * sw * 3) as usize]);
        for ((o, p), q) in row.iter_mut().zip(r0).zip(r1) {
            *o = *p as u32 * (256 - ty) + *q as u32 * ty;
        }
        let base = (((t + y) * pw + l) * 4) as usize;
        let out = &mut data[base..base + (w * 4) as usize];
        for (px, (c0, c1, tx)) in out.chunks_exact_mut(4).zip(&cols) {
            for ch in 0..3 {
                let v = row[c0 + ch] * (256 - tx) + row[c1 + ch] * tx;
                px[ch] = ((v + (1 << 15)) >> 16) as u8;
            }
        }
    }
}

/// White, or dark on a light colour: what reads on a fill of that colour.
pub fn on_color(color: u32) -> u32 {
    let luma = ((color >> 16) & 0xff) * 3 + ((color >> 8) & 0xff) * 6 + (color & 0xff);
    if luma > 1700 {
        0x15181d
    } else {
        0xffffff
    }
}

/// Dims the area (l, t, r, b) of the picture except inside the spotlights among the marks;
/// `k` (0 to 1) is how far the dimming has come. Before the other marks are drawn. Where two
/// spotlights overlap, the place is lit as in each of them.
pub fn draw_spots(pm: &mut PixmapMut, marks: &[Mark], area: (f32, f32, f32, f32), ox: f32, oy: f32, k: f32) {
    let holes: Vec<(i32, i32, i32, i32)> = marks
        .iter()
        .filter(|m| matches!(m, Mark::Spot { .. }))
        .map(|m| {
            let (l, t, r, b) = m.bbox();
            (whole(l - ox), whole(t - oy), whole(r - ox), whole(b - oy))
        })
        .collect();
    let a = (150.0 * k.clamp(0.0, 1.0)) as u32;
    if holes.is_empty() || a == 0 {
        return;
    }
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let (al, at, ar, ab) = (whole(area.0).clamp(0, pw), whole(area.1).clamp(0, ph), whole(area.2).clamp(0, pw), whole(area.3).clamp(0, ph));
    // (towards a dark blue-black, as much as `a` of 255)
    let dark = [0x0bu32, 0x07, 0x05];
    let data = pm.data_mut();
    let mut dim = |y: i32, x0: i32, x1: i32| {
        for x in x0..x1 {
            let i = ((y * pw + x) * 4) as usize;
            for ch in 0..3 {
                data[i + ch] = ((data[i + ch] as u32 * (255 - a) + dark[ch] * a) / 255) as u8;
            }
        }
    };
    for y in at..ab {
        // The lit stretches of this row, from the left; what lies between them is dimmed.
        let mut lit: Vec<(i32, i32)> = holes.iter().filter(|h| y >= h.1 && y < h.3).map(|h| (h.0.clamp(al, ar), h.2.clamp(al, ar))).collect();
        lit.sort();
        let mut x = al;
        for (l, r) in lit {
            dim(y, x, l);
            x = x.max(r);
        }
        dim(y, x, ar);
    }
}

/// Turns the box into squares of `cell` pixels, each the average of what was in it, reading
/// and changing only what lies inside `clip`.
fn pixelate(pm: &mut PixmapMut, l: f32, t: f32, r: f32, b: f32, cell: f32, clip: (i32, i32, i32, i32)) {
    let w = pm.width() as i32;
    let (l, t, r, b) = (whole(l).clamp(clip.0, clip.2), whole(t).clamp(clip.1, clip.3), whole(r).clamp(clip.0, clip.2), whole(b).clamp(clip.1, clip.3));
    if r - l < 1 || b - t < 1 {
        return;
    }
    let cell = (cell.round() as i32).clamp(3, 80);
    let data = pm.data_mut();
    let mut y = t;
    while y < b {
        let y1 = (y + cell).min(b);
        let mut x = l;
        while x < r {
            let x1 = (x + cell).min(r);
            let mut sum = [0u32; 3];
            for yy in y..y1 {
                for xx in x..x1 {
                    let i = ((yy * w + xx) * 4) as usize;
                    sum[0] += data[i] as u32;
                    sum[1] += data[i + 1] as u32;
                    sum[2] += data[i + 2] as u32;
                }
            }
            let n = ((y1 - y) * (x1 - x)) as u32;
            let c = [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8];
            for yy in y..y1 {
                for xx in x..x1 {
                    let i = ((yy * w + xx) * 4) as usize;
                    data[i..i + 3].copy_from_slice(&c);
                }
            }
            x = x1;
        }
        y = y1;
    }
}

/// A round lens around (cx, cy) that shows the place around (sx, sy), `LENS_ZOOM` times
/// larger; when that place lies outside the lens, a ring marks it and a line ties the two.
fn draw_lens(pm: &mut PixmapMut, cx: f32, cy: f32, rad: f32, sx: f32, sy: f32, pop: f32, clip: (i32, i32, i32, i32)) {
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let sr = rad / LENS_ZOOM;
    let ring = (rad * 0.05).clamp(2.0, 4.0);
    let rad = rad * (0.9 + 0.1 * pop);
    // The place it shows, as it is now (before the lens itself is drawn over anything).
    let (x0, y0) = ((sx - sr).floor() as i32 - 1, (sy - sr).floor() as i32 - 1);
    let n = (2.0 * sr).ceil() as i32 + 3;
    let mut src = vec![0u8; (n * n * 4) as usize];
    {
        let data = pm.data_mut();
        for j in 0..n {
            for i in 0..n {
                // (beyond `clip` there is nothing to show: its edge repeats)
                let (x, y) = ((x0 + i).clamp(clip.0, (clip.2 - 1).max(clip.0)), (y0 + j).clamp(clip.1, (clip.3 - 1).max(clip.1)));
                let (a, b) = (((y * w + x) * 4) as usize, ((j * n + i) * 4) as usize);
                src[b..b + 4].copy_from_slice(&data[a..a + 4]);
            }
        }
    }
    let d = (sx - cx).hypot(sy - cy);
    if d > rad + sr + 2.0 {
        let (ux, uy) = ((sx - cx) / d, (sy - cy) / d);
        let mut pb = PathBuilder::new();
        pb.move_to(cx + ux * rad, cy + uy * rad);
        pb.line_to(sx - ux * sr, sy - uy * sr);
        pb.push_circle(sx, sy, sr);
        if let Some(p) = pb.finish() {
            let mut st = Stroke { width: ring * 0.6 + 2.0, line_cap: LineCap::Round, ..Default::default() };
            pm.stroke_path(&p, &paint(0x0a0e16, 90), &st, Transform::identity(), None);
            st.width = ring * 0.6;
            pm.stroke_path(&p, &paint(0xffffff, 255), &st, Transform::identity(), None);
        }
    }
    {
        let data = pm.data_mut();
        let (l, t, r, b) = (((cx - rad).floor() as i32).max(0), ((cy - rad).floor() as i32).max(0), ((cx + rad).ceil() as i32).min(w), ((cy + rad).ceil() as i32).min(h));
        for y in t..b {
            for x in l..r {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                if dx * dx + dy * dy > rad * rad {
                    continue;
                }
                // (between four pixels of the place: smooth, not blocky)
                let (fx, fy) = (sx + dx / LENS_ZOOM - 0.5 - x0 as f32, sy + dy / LENS_ZOOM - 0.5 - y0 as f32);
                let (ix, iy) = ((fx.floor() as i32).clamp(0, n - 2), (fy.floor() as i32).clamp(0, n - 2));
                let (tx, ty) = ((fx - ix as f32).clamp(0.0, 1.0), (fy - iy as f32).clamp(0.0, 1.0));
                let at = |i: i32, j: i32, c: usize| src[((j * n + i) * 4) as usize + c] as f32;
                let o = ((y * w + x) * 4) as usize;
                for c in 0..3 {
                    let top = at(ix, iy, c) * (1.0 - tx) + at(ix + 1, iy, c) * tx;
                    let bot = at(ix, iy + 1, c) * (1.0 - tx) + at(ix + 1, iy + 1, c) * tx;
                    data[o + c] = (top * (1.0 - ty) + bot * ty).round() as u8;
                }
            }
        }
    }
    stroke_circle(pm, cx, cy, rad + ring * 0.5, 2.0, 0x0a0e16, 80);
    stroke_circle(pm, cx, cy, rad - ring * 0.5 + 0.5, ring, 0xffffff, 255);
}

pub fn draw_mark(pm: &mut PixmapMut, m: &Mark, ox: f32, oy: f32) {
    draw_mark_pop(pm, m, ox, oy, 1.0)
}

/// Draws a mark as it is `pop` of the way to its full form: 0 while it is still being
/// dragged out (thinner, its head small), 1 once it has settled, a little over in between.
pub fn draw_mark_pop(pm: &mut PixmapMut, m: &Mark, ox: f32, oy: f32, pop: f32) {
    draw_mark_in(pm, m, ox, oy, pop, None)
}

/// As `draw_mark_pop`, with the part of the picture that a blur, pixels and a lens may read
/// and change (left, top, right, bottom): the selection, when the picture is the whole
/// screen. Then they give the same pixels as in the picture cut out of it, also at its edge.
pub fn draw_mark_in(pm: &mut PixmapMut, m: &Mark, ox: f32, oy: f32, pop: f32, clip: Option<(i32, i32, i32, i32)>) {
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let clip = clip.map(|c| (c.0.clamp(0, pw), c.1.clamp(0, ph), c.2.clamp(0, pw), c.3.clamp(0, ph))).unwrap_or((0, 0, pw, ph));
    if clip.2 <= clip.0 || clip.3 <= clip.1 {
        return;
    }
    let thin = 0.7 + 0.3 * pop;
    match m {
        Mark::Arrow(a) => draw_arrow_pop(pm, a, ox, oy, pop),
        Mark::Pixel { k, .. } => {
            let (l, t, r, b) = m.bbox();
            pixelate(pm, l - ox, t - oy, r - ox, b - oy, k * 10.0, clip)
        }
        Mark::Spot { .. } => {}
        Mark::Lens { l, t, r, b, sx, sy } => {
            let (cx, cy, rad) = lens_circle(*l, *t, *r, *b);
            draw_lens(pm, cx - ox, cy - oy, rad, sx - ox, sy - oy, pop, clip)
        }
        Mark::Pen { pts, color, width, marker } => {
            if pts.len() < 2 {
                return;
            }
            let mut pb = PathBuilder::new();
            pb.move_to(pts[0].0 - ox, pts[0].1 - oy);
            for i in 1..pts.len() - 1 {
                let (a, b) = (pts[i], pts[i + 1]);
                pb.quad_to(a.0 - ox, a.1 - oy, (a.0 + b.0) / 2.0 - ox, (a.1 + b.1) / 2.0 - oy);
            }
            let last = pts[pts.len() - 1];
            pb.line_to(last.0 - ox, last.1 - oy);
            if let Some(p) = pb.finish() {
                let stroke = Stroke { width: pen_width(*width, *marker) * thin, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
                pm.stroke_path(&p, &paint(*color, if *marker { 105 } else { 255 }), &stroke, Transform::identity(), None);
            }
        }
        Mark::Callout { x, y, text, color, px, dx, dy } => {
            let (l, t, w, h, pad) = callout_box(*x, *y, text, *px);
            let (l, t, tipx, tipy) = (l + dx - ox, t + dy - oy, x - ox, y - oy);
            if let Some(p) = rrect(l, t, w, h, (px * 0.45).min(h / 2.0)) {
                pm.fill_path(&p, &paint(*color, 255), FillRule::Winding, Transform::identity(), None);
            }
            // The tail: from its tip to the part of the bubble nearest to it.
            let hb = (px * 0.4).min(w * 0.3).min(h * 0.45);
            let within = |v: f32, a: f32, b: f32| v.max(a).min(b.max(a));
            let (bx, by) = (within(tipx, l + hb + 2.0, l + w - hb - 2.0), within(tipy, t + hb, t + h - hb));
            let (vx, vy) = (tipx - bx, tipy - by);
            let len = vx.hypot(vy);
            if len > 1.0 {
                let (nx, ny) = (-vy / len * hb, vx / len * hb);
                let mut pb = PathBuilder::new();
                pb.move_to(tipx, tipy);
                pb.line_to(bx + nx, by + ny);
                pb.line_to(bx - nx, by - ny);
                pb.close();
                if let Some(p) = pb.finish() {
                    pm.fill_path(&p, &paint(*color, 255), FillRule::Winding, Transform::identity(), None);
                }
            }
            let (pw, ph) = (pm.width() as i32, pm.height() as i32);
            let th = crate::text::measure_px(if text.is_empty() { "Ag" } else { text }, *px).1 as f32;
            crate::text::draw_px(pm.data_mut(), pw, ph, (l + pad).round() as i32, (t + (h - th) / 2.0).round() as i32, text, *px, on_color(*color));
        }
        Mark::Label { x, y, text, color, px } => {
            let (w, h, pad) = label_size(text, *px);
            let (l, t) = (x - ox, y - oy);
            fill_rrect(pm, l, t, w, h, (px * 0.3).min(h / 2.0), *color, 255);
            let (pw, ph) = (pm.width() as i32, pm.height() as i32);
            let th = crate::text::measure_px(if text.is_empty() { "Ag" } else { text }, *px).1 as f32;
            crate::text::draw_px(pm.data_mut(), pw, ph, (l + pad).round() as i32, (t + (h - th) / 2.0).round() as i32, text, *px, on_color(*color));
        }
        Mark::Blur { k, .. } => {
            let (l, t, r, b) = m.bbox();
            blur_box(pm, l - ox, t - oy, r - ox, b - oy, k * 6.0, clip)
        }
        Mark::BlurShape { k, pts, .. } => {
            // Blurred as a box, then the picture as it was is put back outside the shape
            // (smoothly along its edge).
            let (l, t, r, b) = m.bbox();
            let (pw, ph) = (pm.width() as i32, pm.height() as i32);
            let (x0, y0) = (((l - ox).floor() as i32).clamp(0, pw), ((t - oy).floor() as i32).clamp(0, ph));
            let (x1, y1) = (((r - ox).ceil() as i32).clamp(0, pw), ((b - oy).ceil() as i32).clamp(0, ph));
            if x1 <= x0 || y1 <= y0 {
                return;
            }
            let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
            let stride = pw as usize * 4;
            let before: Vec<u8> = (0..h).flat_map(|y| pm.as_ref().data()[(y0 as usize + y) * stride + x0 as usize * 4..(y0 as usize + y) * stride + x1 as usize * 4].to_vec()).collect();
            blur_box(pm, l - ox, t - oy, r - ox, b - oy, k * 6.0, clip);
            let outline: Vec<(f32, f32)> = pts.iter().map(|&(u, v)| (l + u * (r - l) - ox - x0 as f32, t + v * (b - t) - oy - y0 as f32)).collect();
            let Some(cover) = outline_cover(&outline, 0.0, 0.0, w as u32, h as u32) else { return };
            let data = pm.data_mut();
            for y in 0..h {
                for x in 0..w {
                    let c = cover[y * w + x] as u32;
                    if c == 255 {
                        continue;
                    }
                    let (i, j) = ((y0 as usize + y) * stride + (x0 as usize + x) * 4, (y * w + x) * 4);
                    for q in 0..4 {
                        data[i + q] = ((data[i + q] as u32 * c + before[j + q] as u32 * (255 - c) + 127) / 255) as u8;
                    }
                }
            }
        }
        Mark::Rect { color, width, .. } => {
            // A plain outline with square corners, centred on the dragged edge.
            let (l, t, r, b) = m.bbox();
            let sw = (width * 0.6).max(1.0) * thin;
            let mut pb = PathBuilder::new();
            pb.move_to(l - ox, t - oy);
            pb.line_to(r - ox, t - oy);
            pb.line_to(r - ox, b - oy);
            pb.line_to(l - ox, b - oy);
            pb.close();
            if let Some(p) = pb.finish() {
                let stroke = Stroke { width: sw, line_join: LineJoin::Miter, ..Default::default() };
                pm.stroke_path(&p, &paint(*color, 255), &stroke, Transform::identity(), None);
            }
        }
        Mark::Step { x, y, n, color, r } => {
            // The number is white, or dark on a light colour, and sits in the middle.
            let (cx, cy) = (x - ox, y - oy);
            let r = &(*r * (0.45 + 0.55 * pop)).max(1.0);
            fill_circle(pm, cx, cy, *r, *color, 255);
            stroke_circle(pm, cx, cy, *r - 0.5, 1.0, 0x000000, 40);
            let ink = on_color(*color);
            let label = n.to_string();
            let px = (r * if *n > 9 { 1.0 } else { 1.2 }).round();
            let (tw, th) = crate::text::measure_px(&label, px);
            let (w, h) = (pm.width() as i32, pm.height() as i32);
            crate::text::draw_px(pm.data_mut(), w, h, (cx - tw as f32 / 2.0).round() as i32, (cy - th as f32 / 2.0).round() as i32, &label, px, ink);
        }
        Mark::Text { x, y, text, color, px } => {
            let (w, h) = (pm.width() as i32, pm.height() as i32);
            crate::text::draw_px(pm.data_mut(), w, h, (x - ox).round() as i32, (y - oy).round() as i32, text, *px, *color);
        }
        Mark::Shape { color, width, kind, .. } => {
            let sw = (width * 0.6).max(1.0) * thin;
            let (l, t, r, b) = m.bbox();
            let (l, t, r, b) = (l - ox, t - oy, r - ox, b - oy);
            let mut pb = PathBuilder::new();
            let mut stroke = Stroke { width: sw, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
            match kind {
                ShapeKind::Filled => {
                    fill_rect(pm, l, t, r - l, b - t, *color, 255);
                    return;
                }
                ShapeKind::Ellipse => {
                    if let Some(p) = Rect::from_ltrb(l, t, r, b).and_then(PathBuilder::from_oval) {
                        pb.push_path(&p);
                    }
                }
                ShapeKind::Triangle => {
                    pb.move_to((l + r) / 2.0, t);
                    pb.line_to(r, b);
                    pb.line_to(l, b);
                    pb.close();
                }
                ShapeKind::Star => {
                    let (cx, cy, rx, ry) = ((l + r) / 2.0, (t + b) / 2.0, (r - l) / 2.0, (b - t) / 2.0);
                    for i in 0..10 {
                        let k = if i % 2 == 1 { 0.45 } else { 1.0 };
                        let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                        let (x, y) = (cx + rx * k * a.cos(), cy + ry * k * a.sin());
                        if i == 0 {
                            pb.move_to(x, y);
                        } else {
                            pb.line_to(x, y);
                        }
                    }
                    pb.close();
                }
                ShapeKind::Check => {
                    stroke.width = sw * 1.5;
                    pb.move_to(l + (r - l) * 0.06, t + (b - t) * 0.55);
                    pb.line_to(l + (r - l) * 0.38, t + (b - t) * 0.92);
                    pb.line_to(l + (r - l) * 0.94, t + (b - t) * 0.08);
                }
            }
            if let Some(p) = pb.finish() {
                pm.stroke_path(&p, &paint(*color, 255), &stroke, Transform::identity(), None);
            }
        }
    }
}

/// An arrow whose shaft widens towards a swept-back head (or a double one, or a plain line),
/// straight or bent, as it is `pop` of the way to its full form (see `draw_mark_pop`).
pub fn draw_arrow_pop(pm: &mut PixmapMut, a: &Arrow, ox: f32, oy: f32, pop: f32) {
    let (p0, p1) = ((a.x1 - ox, a.y1 - oy), (a.x2 - ox, a.y2 - oy));
    let c = {
        let (cx, cy) = a.ctrl();
        (cx - ox, cy - oy)
    };
    let len = (p1.0 - p0.0).hypot(p1.1 - p0.1);
    if len < 1.0 {
        return;
    }
    let unit = |x: f32, y: f32| {
        let l = x.hypot(y).max(0.001);
        (x / l, y / l)
    };
    let thin = 0.7 + 0.3 * pop;
    if a.heads == 0 {
        let mut pb = PathBuilder::new();
        pb.move_to(p0.0, p0.1);
        pb.quad_to(c.0, c.1, p1.0, p1.1);
        if let Some(p) = pb.finish() {
            let stroke = Stroke { width: (a.width * 0.6).max(1.0) * thin, line_cap: LineCap::Round, ..Default::default() };
            pm.stroke_path(&p, &paint(a.color, 255), &stroke, Transform::identity(), None);
        }
        return;
    }
    // The way it points at each end: outwards along its curve.
    let d1 = unit(p1.0 - c.0, p1.1 - c.1);
    let d0 = unit(p0.0 - c.0, p0.1 - c.1);
    let both = a.heads > 1;
    let hl = (a.width * 4.0).max(12.0).min(len * if both { 0.45 } else { 1.0 }) * (0.45 + 0.55 * pop);
    let hw = hl * 0.45;
    let s1 = (a.width * 0.5).min(hw * 0.6) * thin;
    let s0 = if both { s1 } else { a.width * 0.28 * thin };
    // The shaft runs between the backs of the heads (from the very start with one head).
    let q1 = (p1.0 - d1.0 * hl * 0.82, p1.1 - d1.1 * hl * 0.82);
    let q0 = if both { (p0.0 - d0.0 * hl * 0.82, p0.1 - d0.1 * hl * 0.82) } else { p0 };
    let n = if a.bent() { 22 } else { 1 };
    let mut left = Vec::with_capacity(n + 1);
    let mut right = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let v = 1.0 - t;
        let pt = (v * v * q0.0 + 2.0 * v * t * c.0 + t * t * q1.0, v * v * q0.1 + 2.0 * v * t * c.1 + t * t * q1.1);
        let tan = unit(v * (c.0 - q0.0) + t * (q1.0 - c.0), v * (c.1 - q0.1) + t * (q1.1 - c.1));
        let s = s0 + (s1 - s0) * t;
        left.push((pt.0 - tan.1 * s, pt.1 + tan.0 * s));
        right.push((pt.0 + tan.1 * s, pt.1 - tan.0 * s));
    }
    let mut pb = PathBuilder::new();
    pb.move_to(left[0].0, left[0].1);
    for p in &left[1..] {
        pb.line_to(p.0, p.1);
    }
    let (w1, n1) = ((p1.0 - d1.0 * hl, p1.1 - d1.1 * hl), (-d1.1, d1.0));
    pb.line_to(w1.0 + n1.0 * hw, w1.1 + n1.1 * hw);
    pb.line_to(p1.0, p1.1);
    pb.line_to(w1.0 - n1.0 * hw, w1.1 - n1.1 * hw);
    for p in right.iter().rev() {
        pb.line_to(p.0, p.1);
    }
    if both {
        let (w0, n0) = ((p0.0 - d0.0 * hl, p0.1 - d0.1 * hl), (d0.1, -d0.0));
        pb.line_to(w0.0 - n0.0 * hw, w0.1 - n0.1 * hw);
        pb.line_to(p0.0, p0.1);
        pb.line_to(w0.0 + n0.0 * hw, w0.1 + n0.1 * hw);
    }
    pb.close();
    if let Some(p) = pb.finish() {
        pm.fill_path(&p, &paint(a.color, 255), FillRule::Winding, Transform::identity(), None);
    }
}

/// Skyfold's line icons: a 20 x 20 grid, 1.6 px round strokes.
#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Arrow,
    Undo,
    Copy,
    Save,
    Close,
    Area,
    Monitor,
    Video,
    Folder,
    Power,
    Stop,
    Blur,
    Install,
    Rect,
    Text,
    Pause,
    Play,
    Trash,
    Check,
    Info,
    Step,
    Scroll,
    Move,
    /// A page with a folded corner and the letters PDF on it.
    Pdf,
    /// A cog wheel: settings.
    Gear,
    /// A keyboard: shortcuts.
    Keys,
    /// A push pin: keeps a window open, or an entry in the list.
    Pin,
    /// Scissors: trims a recording.
    Trim,
    /// A printer: prints the picture.
    Print,
    /// An eye struck through: hides private details.
    Private,
    /// An open eye: the private details hidden can be shown again.
    Eye,
    /// The other tools and their variants, as the toolbar shows them.
    Ellipse,
    Line,
    Filled,
    Double,
    Triangle,
    Star,
    Pen,
    Marker,
    Callout,
    Pixel,
    Spot,
    Lens,
    /// Text on a plate.
    Label,
    /// Lines of text inside the corners of a frame: reads the text in the selection.
    Ocr,
    /// A loop drawn by hand, with its rope's end: a freeform area.
    Lasso,
    /// An eyedropper: takes a colour from the picture.
    Dropper,
    /// A triangle with an exclamation mark: something went wrong (drawn in `warn()`).
    Warn,
    /// A disc half light, half shaded: how Skyshot looks (the Appearance tab).
    Look,
    /// Four tiles: the Start menu.
    Tiles,
    /// The word GIF in a frame, drawn in lines as the other icons (it was text, which sat low in
    /// its frame and drew heavier than its neighbours). Wider than the grid, as a word must be.
    Gif,
    /// A stopwatch: a dial with one hand, a stem and its crown. Delay capture, and the seconds.
    Stopwatch,
    /// A camera: takes the picture now (the first of Delay capture's choices).
    Camera,
    /// A hand with a finger out and a small arrow down: a whole page scrolled by hand. (It
    /// keeps the name of what it first showed, a mouse with its wheel.)
    Wheel,
    /// A picture lying on a larger ground: Backdrop.
    Backdrop,
    /// A picture between four corners that stand off from it: the backdrop's margin.
    Margin,
    /// A loudspeaker with two waves: the computer's sound in a recording.
    Speaker,
    /// The same, struck through: that sound is left out.
    SpeakerOff,
    /// A microphone on its stand: the microphone in a recording.
    Mic,
    /// The same, struck through.
    MicOff,
}

fn arc(pb: &mut PathBuilder, cx: f32, cy: f32, r: f32, a0: f32, a1: f32) {
    let n = 28;
    for i in 0..=n {
        let a = a0 + (a1 - a0) * i as f32 / n as f32;
        let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
}

/// A three-quarter arc that turns with `a0` (a "working" mark).
pub fn draw_spinner(pm: &mut PixmapMut, cx: f32, cy: f32, r: f32, a0: f32, w: f32, rgb: u32) {
    let mut pb = PathBuilder::new();
    arc(&mut pb, cx, cy, r, a0, a0 + std::f32::consts::PI * 1.5);
    if let Some(p) = pb.finish() {
        let stroke = Stroke { width: w, line_cap: LineCap::Round, ..Default::default() };
        pm.stroke_path(&p, &paint(rgb, 255), &stroke, Transform::identity(), None);
    }
}

/// The icon in a square of `size` centred on (cx, cy).
pub fn draw_icon(pm: &mut PixmapMut, icon: Icon, cx: f32, cy: f32, size: f32, rgb: u32) {
    draw_icon_turned(pm, icon, cx, cy, size, rgb, 0.0);
}

/// An icon turned by `deg` degrees (clockwise) about its middle: those with a direction (an
/// arrow, a line) follow the round menu's curve, so they lie the same way to it all round.
pub fn draw_icon_turned(pm: &mut PixmapMut, icon: Icon, cx: f32, cy: f32, size: f32, rgb: u32, deg: f32) {
    let k = size / 20.0;
    let t = if deg == 0.0 {
        Transform::from_scale(k, k).post_translate(cx - size / 2.0, cy - size / 2.0)
    } else {
        Transform::from_scale(k, k).post_translate(-size / 2.0, -size / 2.0).post_rotate(deg).post_translate(cx, cy)
    };
    let mut pb = PathBuilder::new();
    match icon {
        Icon::Arrow => {
            pb.move_to(4.5, 15.5);
            pb.line_to(15.0, 5.0);
            pb.move_to(8.0, 5.0);
            pb.line_to(15.0, 5.0);
            pb.line_to(15.0, 12.0);
        }
        Icon::Undo => {
            pb.move_to(7.5, 4.5);
            pb.line_to(3.5, 8.5);
            pb.line_to(7.5, 12.5);
            pb.move_to(3.5, 8.5);
            pb.line_to(12.0, 8.5);
            pb.cubic_to(17.3, 8.5, 17.3, 16.0, 12.0, 16.0);
            pb.line_to(8.5, 16.0);
        }
        Icon::Copy => {
            if let Some(p) = rrect(3.5, 6.5, 10.0, 10.0, 2.0) {
                pb.push_path(&p);
            }
            pb.move_to(7.0, 3.5);
            pb.line_to(14.5, 3.5);
            pb.cubic_to(15.6, 3.5, 16.5, 4.4, 16.5, 5.5);
            pb.line_to(16.5, 13.0);
        }
        Icon::Save => {
            pb.move_to(5.0, 3.5);
            pb.line_to(13.5, 3.5);
            pb.line_to(16.5, 6.5);
            pb.line_to(16.5, 15.0);
            pb.cubic_to(16.5, 15.8, 15.8, 16.5, 15.0, 16.5);
            pb.line_to(5.0, 16.5);
            pb.cubic_to(4.2, 16.5, 3.5, 15.8, 3.5, 15.0);
            pb.line_to(3.5, 5.0);
            pb.cubic_to(3.5, 4.2, 4.2, 3.5, 5.0, 3.5);
            pb.close();
            pb.move_to(6.5, 16.5);
            pb.line_to(6.5, 11.5);
            pb.line_to(13.5, 11.5);
            pb.line_to(13.5, 16.5);
            pb.move_to(7.0, 3.5);
            pb.line_to(7.0, 7.0);
            pb.line_to(11.5, 7.0);
        }
        Icon::Close => {
            pb.move_to(5.5, 5.5);
            pb.line_to(14.5, 14.5);
            pb.move_to(14.5, 5.5);
            pb.line_to(5.5, 14.5);
        }
        Icon::Area => {
            for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
                let p = |x: f32, y: f32| (10.0 + sx * x, 10.0 + sy * y);
                let (a, b, c, d, e) = (p(-6.5, -2.5), p(-6.5, -5.0), p(-6.5, -6.5), p(-5.0, -6.5), p(-2.5, -6.5));
                pb.move_to(a.0, a.1);
                pb.line_to(b.0, b.1);
                pb.quad_to(c.0, c.1, d.0, d.1);
                pb.line_to(e.0, e.1);
            }
        }
        Icon::Lasso => {
            // An uneven loop, open where its end hangs down from it.
            pb.move_to(7.0, 13.6);
            pb.cubic_to(3.6, 12.8, 2.2, 10.6, 3.0, 8.0);
            pb.cubic_to(3.9, 4.9, 7.6, 3.0, 11.6, 3.3);
            pb.cubic_to(15.6, 3.6, 17.8, 5.8, 17.4, 8.6);
            pb.cubic_to(17.0, 11.6, 13.6, 13.6, 9.6, 13.8);
            pb.move_to(8.2, 12.2);
            pb.cubic_to(6.2, 13.8, 6.4, 15.6, 8.0, 17.0);
        }
        Icon::Dropper => {
            // Slanted, its point at the lower left: the tube, the collar across it, the bulb.
            pb.move_to(4.0, 16.0);
            pb.line_to(4.6, 13.2);
            pb.line_to(10.6, 7.2);
            pb.line_to(12.8, 9.4);
            pb.line_to(6.8, 15.4);
            pb.close();
            pb.move_to(9.4, 5.8);
            pb.line_to(14.2, 10.6);
            pb.move_to(11.8, 6.0);
            pb.line_to(13.2, 4.6);
            pb.cubic_to(14.0, 3.8, 15.4, 3.8, 16.2, 4.6);
            pb.cubic_to(17.0, 5.4, 17.0, 6.8, 16.2, 7.6);
            pb.line_to(14.8, 9.0);
        }
        Icon::Monitor => {
            if let Some(p) = rrect(2.5, 3.5, 15.0, 10.5, 2.0) {
                pb.push_path(&p);
            }
            pb.move_to(10.0, 14.0);
            pb.line_to(10.0, 17.0);
            pb.move_to(6.5, 17.0);
            pb.line_to(13.5, 17.0);
        }
        Icon::Video => {
            if let Some(p) = rrect(2.5, 5.5, 10.5, 9.0, 2.0) {
                pb.push_path(&p);
            }
            pb.move_to(13.0, 9.0);
            pb.line_to(17.5, 6.5);
            pb.line_to(17.5, 13.5);
            pb.line_to(13.0, 11.0);
        }
        Icon::Folder => {
            pb.move_to(2.5, 6.2);
            pb.quad_to(2.5, 4.2, 4.5, 4.2);
            pb.line_to(7.8, 4.2);
            pb.line_to(9.6, 6.0);
            pb.line_to(15.5, 6.0);
            pb.quad_to(17.5, 6.0, 17.5, 8.0);
            pb.line_to(17.5, 14.8);
            pb.quad_to(17.5, 16.8, 15.5, 16.8);
            pb.line_to(4.5, 16.8);
            pb.quad_to(2.5, 16.8, 2.5, 14.8);
            pb.close();
        }
        Icon::Power => {
            pb.move_to(10.0, 3.0);
            pb.line_to(10.0, 9.0);
            let a0 = (-4.5f32).atan2(4.0);
            let a1 = (-4.5f32).atan2(-4.0) + std::f32::consts::TAU;
            arc(&mut pb, 10.0, 10.0, 6.0, a0, a1);
        }
        Icon::Blur => {
            // a drop
            pb.move_to(10.0, 3.0);
            pb.cubic_to(7.5, 6.0, 4.5, 9.5, 4.5, 12.5);
            pb.cubic_to(4.5, 15.5, 7.0, 17.5, 10.0, 17.5);
            pb.cubic_to(13.0, 17.5, 15.5, 15.5, 15.5, 12.5);
            pb.cubic_to(15.5, 9.5, 12.5, 6.0, 10.0, 3.0);
            pb.close();
        }
        Icon::Ellipse => {
            if let Some(p) = tiny_skia::Rect::from_ltrb(3.5, 5.0, 16.5, 15.0).and_then(PathBuilder::from_oval) {
                pb.push_path(&p);
            }
        }
        Icon::Line => {
            pb.move_to(4.5, 15.5);
            pb.line_to(15.5, 4.5);
        }
        Icon::Double => {
            pb.move_to(5.0, 15.0);
            pb.line_to(15.0, 5.0);
            pb.move_to(10.5, 4.5);
            pb.line_to(15.5, 4.5);
            pb.line_to(15.5, 9.5);
            pb.move_to(4.5, 10.5);
            pb.line_to(4.5, 15.5);
            pb.line_to(9.5, 15.5);
        }
        Icon::Triangle => {
            pb.move_to(10.0, 4.0);
            pb.line_to(16.5, 15.5);
            pb.line_to(3.5, 15.5);
            pb.close();
        }
        Icon::Star => {
            for i in 0..10 {
                let k = if i % 2 == 1 { 3.1 } else { 7.0 };
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                let (x, y) = (10.0 + k * a.cos(), 10.5 + k * a.sin());
                if i == 0 {
                    pb.move_to(x, y);
                } else {
                    pb.line_to(x, y);
                }
            }
            pb.close();
        }
        Icon::Pen => {
            // A pencil, slanted, with its point at the lower left.
            pb.move_to(4.0, 16.0);
            pb.line_to(5.0, 12.0);
            pb.line_to(13.5, 3.5);
            pb.line_to(16.5, 6.5);
            pb.line_to(8.0, 15.0);
            pb.close();
            pb.move_to(11.5, 5.5);
            pb.line_to(14.5, 8.5);
        }
        Icon::Marker => {
            // A marker pen with a broad tip, and the stroke it leaves.
            pb.move_to(9.5, 3.5);
            pb.line_to(16.5, 10.5);
            pb.line_to(12.5, 14.5);
            pb.line_to(5.5, 7.5);
            pb.close();
            pb.move_to(5.5, 7.5);
            pb.line_to(4.0, 12.0);
            pb.line_to(8.0, 16.0);
            pb.line_to(12.5, 14.5);
            pb.move_to(3.5, 16.5);
            pb.line_to(6.0, 16.5);
        }
        Icon::Callout => {
            pb.move_to(4.5, 4.0);
            pb.line_to(15.5, 4.0);
            pb.cubic_to(16.3, 4.0, 17.0, 4.7, 17.0, 5.5);
            pb.line_to(17.0, 11.5);
            pb.cubic_to(17.0, 12.3, 16.3, 13.0, 15.5, 13.0);
            pb.line_to(9.5, 13.0);
            pb.line_to(6.0, 16.5);
            pb.line_to(6.0, 13.0);
            pb.line_to(4.5, 13.0);
            pb.cubic_to(3.7, 13.0, 3.0, 12.3, 3.0, 11.5);
            pb.line_to(3.0, 5.5);
            pb.cubic_to(3.0, 4.7, 3.7, 4.0, 4.5, 4.0);
            pb.close();
        }
        Icon::Label => {
            if let Some(p) = rrect(2.5, 5.0, 15.0, 10.0, 2.5) {
                pb.push_path(&p);
            }
            pb.move_to(7.5, 8.0);
            pb.line_to(12.5, 8.0);
            pb.move_to(10.0, 8.0);
            pb.line_to(10.0, 12.5);
        }
        Icon::Pixel => {
            for (x, y) in [(4.0, 4.0), (11.0, 4.0), (4.0, 11.0), (11.0, 11.0)] {
                if let Some(p) = rrect(x, y, 5.0, 5.0, 1.0) {
                    pb.push_path(&p);
                }
            }
        }
        Icon::Spot => {
            // The corners of a frame around a lit middle.
            for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
                let p = |x: f32, y: f32| (10.0 + sx * x, 10.0 + sy * y);
                let (a, b, c, d, e) = (p(-6.5, -3.0), p(-6.5, -5.0), p(-6.5, -6.5), p(-5.0, -6.5), p(-3.0, -6.5));
                pb.move_to(a.0, a.1);
                pb.line_to(b.0, b.1);
                pb.quad_to(c.0, c.1, d.0, d.1);
                pb.line_to(e.0, e.1);
            }
            pb.push_circle(10.0, 10.0, 2.5);
        }
        Icon::Lens => {
            pb.push_circle(9.0, 9.0, 5.0);
            pb.move_to(12.7, 12.7);
            pb.line_to(16.5, 16.5);
            pb.move_to(9.0, 7.0);
            pb.line_to(9.0, 11.0);
            pb.move_to(7.0, 9.0);
            pb.line_to(11.0, 9.0);
        }
        Icon::Filled => {
            if let Some(p) = rrect(3.5, 5.0, 13.0, 10.0, 2.0) {
                pb.push_path(&p);
            }
            pb.move_to(6.0, 8.0);
            pb.line_to(14.0, 8.0);
            pb.move_to(6.0, 10.0);
            pb.line_to(14.0, 10.0);
            pb.move_to(6.0, 12.0);
            pb.line_to(14.0, 12.0);
        }
        Icon::Rect => {
            if let Some(p) = rrect(3.5, 5.0, 13.0, 10.0, 2.0) {
                pb.push_path(&p);
            }
        }
        Icon::Text => {
            pb.move_to(5.0, 6.5);
            pb.line_to(5.0, 5.0);
            pb.line_to(15.0, 5.0);
            pb.line_to(15.0, 6.5);
            pb.move_to(10.0, 5.0);
            pb.line_to(10.0, 15.5);
            pb.move_to(8.0, 15.5);
            pb.line_to(12.0, 15.5);
        }
        Icon::Pause => {
            pb.move_to(7.5, 5.5);
            pb.line_to(7.5, 14.5);
            pb.move_to(12.5, 5.5);
            pb.line_to(12.5, 14.5);
        }
        Icon::Play => {
            pb.move_to(7.5, 5.0);
            pb.line_to(15.0, 10.0);
            pb.line_to(7.5, 15.0);
            pb.close();
            if let Some(p) = pb.finish() {
                pm.fill_path(&p, &paint(rgb, 255), FillRule::Winding, t, None);
            }
            return;
        }
        Icon::Private => {
            // the eye's outline, its pupil, and the stroke through it
            pb.move_to(2.5, 10.0);
            pb.cubic_to(4.5, 6.2, 7.0, 4.8, 10.0, 4.8);
            pb.cubic_to(13.0, 4.8, 15.5, 6.2, 17.5, 10.0);
            pb.cubic_to(15.5, 13.8, 13.0, 15.2, 10.0, 15.2);
            pb.cubic_to(7.0, 15.2, 4.5, 13.8, 2.5, 10.0);
            pb.close();
            arc(&mut pb, 10.0, 10.0, 2.4, 0.0, std::f32::consts::TAU);
            pb.move_to(4.0, 16.0);
            pb.line_to(16.0, 4.0);
        }
        Icon::Eye => {
            // the same eye, open: no stroke through it
            pb.move_to(2.5, 10.0);
            pb.cubic_to(4.5, 6.2, 7.0, 4.8, 10.0, 4.8);
            pb.cubic_to(13.0, 4.8, 15.5, 6.2, 17.5, 10.0);
            pb.cubic_to(15.5, 13.8, 13.0, 15.2, 10.0, 15.2);
            pb.cubic_to(7.0, 15.2, 4.5, 13.8, 2.5, 10.0);
            pb.close();
            arc(&mut pb, 10.0, 10.0, 2.4, 0.0, std::f32::consts::TAU);
        }
        Icon::Print => {
            // the body, the sheet going in at the top and the one coming out at the bottom
            pb.move_to(6.0, 7.5);
            pb.line_to(6.0, 3.5);
            pb.line_to(14.0, 3.5);
            pb.line_to(14.0, 7.5);
            pb.move_to(6.0, 14.0);
            pb.line_to(4.5, 14.0);
            pb.cubic_to(3.7, 14.0, 3.0, 13.3, 3.0, 12.5);
            pb.line_to(3.0, 9.0);
            pb.cubic_to(3.0, 8.2, 3.7, 7.5, 4.5, 7.5);
            pb.line_to(15.5, 7.5);
            pb.cubic_to(16.3, 7.5, 17.0, 8.2, 17.0, 9.0);
            pb.line_to(17.0, 12.5);
            pb.cubic_to(17.0, 13.3, 16.3, 14.0, 15.5, 14.0);
            pb.line_to(14.0, 14.0);
            pb.move_to(6.0, 11.5);
            pb.line_to(14.0, 11.5);
            pb.line_to(14.0, 16.5);
            pb.line_to(6.0, 16.5);
            pb.close();
        }
        Icon::Trim => {
            // two blades crossing, a ring at the end of each
            arc(&mut pb, 6.0, 14.8, 2.3, 0.0, std::f32::consts::TAU);
            arc(&mut pb, 14.0, 14.8, 2.3, 0.0, std::f32::consts::TAU);
            pb.move_to(7.4, 12.9);
            pb.line_to(14.6, 3.6);
            pb.move_to(12.6, 12.9);
            pb.line_to(5.4, 3.6);
        }
        Icon::Trash => {
            pb.move_to(4.0, 6.0);
            pb.line_to(16.0, 6.0);
            pb.move_to(8.0, 6.0);
            pb.line_to(8.0, 4.0);
            pb.line_to(12.0, 4.0);
            pb.line_to(12.0, 6.0);
            pb.move_to(5.5, 6.0);
            pb.line_to(6.3, 16.0);
            pb.line_to(13.7, 16.0);
            pb.line_to(14.5, 6.0);
        }
        Icon::Move => {
            // arrows to all four sides
            pb.move_to(10.0, 3.0);
            pb.line_to(10.0, 17.0);
            pb.move_to(3.0, 10.0);
            pb.line_to(17.0, 10.0);
            for (x, y, dx, dy) in [(10.0, 3.0, 0.0, 1.0), (10.0, 17.0, 0.0, -1.0), (3.0, 10.0, 1.0, 0.0), (17.0, 10.0, -1.0, 0.0)] {
                // (a small head: two strokes back from the tip, one to each side)
                let (px, py): (f32, f32) = (dy, dx);
                pb.move_to(x + dx * 2.6 + px * 2.6, y + dy * 2.6 + py * 2.6);
                pb.line_to(x, y);
                pb.line_to(x + dx * 2.6 - px * 2.6, y + dy * 2.6 - py * 2.6);
            }
        }
        Icon::Step => {
            // a circle with a 1 in it
            pb.push_circle(10.0, 10.0, 7.0);
            pb.move_to(8.6, 8.0);
            pb.line_to(10.4, 6.8);
            pb.line_to(10.4, 13.4);
        }
        Icon::Scroll => {
            // A small page, and under it two chevrons: it goes on downwards. (It was a box
            // with an arrow down through its open foot, which read as Save beside Save: now
            // nothing of it is a square, a tray or an arrow.)
            if let Some(p) = rrect(5.0, 2.6, 10.0, 6.6, 1.7) {
                pb.push_path(&p);
            }
            pb.move_to(6.2, 11.0);
            pb.line_to(10.0, 13.7);
            pb.line_to(13.8, 11.0);
            pb.move_to(6.2, 14.7);
            pb.line_to(10.0, 17.4);
            pb.line_to(13.8, 14.7);
            // (a line of text on the page, finer)
            let mut w = PathBuilder::new();
            w.move_to(7.7, 5.9);
            w.line_to(12.3, 5.9);
            if let Some(p) = w.finish() {
                let stroke = Stroke { width: 1.3, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
                pm.stroke_path(&p, &paint(rgb, 255), &stroke, t, None);
            }
        }
        Icon::Pdf => {
            // The page, in the same line as the other icons...
            pb.move_to(5.5, 2.5);
            pb.line_to(12.0, 2.5);
            pb.line_to(16.0, 6.5);
            pb.line_to(16.0, 16.0);
            pb.cubic_to(16.0, 16.8, 15.3, 17.5, 14.5, 17.5);
            pb.line_to(5.5, 17.5);
            pb.cubic_to(4.7, 17.5, 4.0, 16.8, 4.0, 16.0);
            pb.line_to(4.0, 4.0);
            pb.cubic_to(4.0, 3.2, 4.7, 2.5, 5.5, 2.5);
            pb.close();
            pb.move_to(12.0, 2.5);
            pb.line_to(12.0, 6.5);
            pb.line_to(16.0, 6.5);
            // ...and the three letters across its lower half, in a thinner one.
            let mut lb = PathBuilder::new();
            lb.move_to(5.3, 15.0);
            lb.line_to(5.3, 10.0);
            lb.line_to(6.5, 10.0);
            lb.cubic_to(8.0, 10.0, 8.0, 12.6, 6.5, 12.6);
            lb.line_to(5.3, 12.6);
            lb.move_to(8.8, 10.0);
            lb.line_to(8.8, 15.0);
            lb.line_to(9.8, 15.0);
            lb.cubic_to(11.9, 15.0, 11.9, 10.0, 9.8, 10.0);
            lb.close();
            lb.move_to(12.6, 15.0);
            lb.line_to(12.6, 10.0);
            lb.line_to(14.8, 10.0);
            lb.move_to(12.6, 12.4);
            lb.line_to(14.3, 12.4);
            if let Some(p) = lb.finish() {
                let thin = Stroke { width: 1.2, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
                pm.stroke_path(&p, &paint(rgb, 255), &thin, t, None);
            }
        }
        Icon::Gear => {
            pb.push_circle(10.0, 10.0, 2.5);
            pb.push_circle(10.0, 10.0, 5.6);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                pb.move_to(10.0 + 5.6 * a.cos(), 10.0 + 5.6 * a.sin());
                pb.line_to(10.0 + 7.9 * a.cos(), 10.0 + 7.9 * a.sin());
            }
        }
        Icon::Keys => {
            if let Some(p) = rrect(2.5, 5.0, 15.0, 10.0, 2.2) {
                pb.push_path(&p);
            }
            for x in [5.6, 8.5, 11.5, 14.4] {
                pb.move_to(x, 8.2);
                pb.line_to(x + 0.1, 8.2);
            }
            pb.move_to(7.0, 11.8);
            pb.line_to(13.0, 11.8);
        }
        Icon::Ocr => {
            // The four corners of a frame, as far out as Copy and Save reach...
            for (x, y, dx, dy) in [(3.5, 3.5, 1.0, 1.0), (16.5, 3.5, -1.0, 1.0), (16.5, 16.5, -1.0, -1.0), (3.5, 16.5, 1.0, -1.0)] {
                pb.move_to(x, y + 3.2 * dy);
                pb.line_to(x, y + 1.5 * dy);
                pb.cubic_to(x, y + 0.7 * dy, x + 0.7 * dx, y, x + 1.5 * dx, y);
                pb.line_to(x + 3.2 * dx, y);
            }
            // ...and a letter in it: the text that is read.
            pb.move_to(7.0, 7.3);
            pb.line_to(13.0, 7.3);
            pb.move_to(10.0, 7.3);
            pb.line_to(10.0, 13.2);
        }
        Icon::Pin => {
            pb.move_to(6.8, 3.4);
            pb.line_to(13.2, 3.4);
            pb.move_to(8.0, 3.4);
            pb.line_to(8.0, 8.4);
            pb.line_to(5.4, 11.6);
            pb.line_to(14.6, 11.6);
            pb.line_to(12.0, 8.4);
            pb.line_to(12.0, 3.4);
            pb.move_to(10.0, 11.6);
            pb.line_to(10.0, 17.0);
        }
        Icon::Check => {
            pb.move_to(4.5, 10.5);
            pb.line_to(8.0, 14.0);
            pb.line_to(15.5, 6.0);
        }
        Icon::Stopwatch => {
            pb.push_circle(10.0, 11.0, 5.5);
            pb.move_to(8.25, 3.0);
            pb.line_to(11.75, 3.0);
            pb.move_to(10.0, 3.0);
            pb.line_to(10.0, 5.5);
            pb.move_to(10.0, 11.0);
            pb.line_to(12.2, 8.6);
        }
        Icon::Backdrop => {
            // The ground, a frame with soft corners as large as Copy and Save, and the picture
            // that lies on it: solid, with its shadow, so that the two are never two frames
            // one in the other.
            if let Some(p) = rrect(3.5, 3.5, 13.0, 13.0, 3.4) {
                pb.push_path(&p);
            }
            if let Some(p) = rrect(7.5, 7.8, 6.4, 5.8, 1.5) {
                pm.fill_path(&p, &paint(rgb, 105), FillRule::Winding, t, None);
            }
            if let Some(p) = rrect(6.3, 6.4, 6.4, 5.8, 1.4) {
                pm.fill_path(&p, &paint(rgb, 255), FillRule::Winding, t, None);
            }
        }
        Icon::Margin => {
            // The picture, and round it the corners of the room it is given.
            if let Some(p) = rrect(7.2, 7.2, 5.6, 5.6, 1.3) {
                pb.push_path(&p);
            }
            for (x, y, dx, dy) in [(3.5, 3.5, 1.0, 1.0), (16.5, 3.5, -1.0, 1.0), (16.5, 16.5, -1.0, -1.0), (3.5, 16.5, 1.0, -1.0)] {
                pb.move_to(x, y + 2.6 * dy);
                pb.line_to(x, y + 1.5 * dy);
                pb.cubic_to(x, y + 0.7 * dy, x + 0.7 * dx, y, x + 1.5 * dx, y);
                pb.line_to(x + 2.6 * dx, y);
            }
        }
        Icon::Speaker | Icon::SpeakerOff => {
            // The box and its cone, closed; the waves, or the stroke through it all.
            pb.move_to(3.5, 8.0);
            pb.line_to(6.5, 8.0);
            pb.line_to(10.5, 4.5);
            pb.line_to(10.5, 15.5);
            pb.line_to(6.5, 12.0);
            pb.line_to(3.5, 12.0);
            pb.close();
            if icon == Icon::Speaker {
                let q = std::f32::consts::FRAC_PI_4;
                arc(&mut pb, 10.5, 10.0, 3.4, -q, q);
                arc(&mut pb, 10.5, 10.0, 6.0, -q, q);
            } else {
                pb.move_to(13.0, 7.5);
                pb.line_to(17.5, 12.5);
                pb.move_to(17.5, 7.5);
                pb.line_to(13.0, 12.5);
            }
        }
        Icon::Mic | Icon::MicOff => {
            // The head, the cradle round its foot, the stem and the base.
            if let Some(p) = rrect(7.5, 2.8, 5.0, 9.2, 2.5) {
                pb.push_path(&p);
            }
            arc(&mut pb, 10.0, 9.6, 5.0, 0.0, std::f32::consts::PI);
            pb.move_to(10.0, 14.6);
            pb.line_to(10.0, 17.0);
            pb.move_to(7.2, 17.0);
            pb.line_to(12.8, 17.0);
            if icon == Icon::MicOff {
                pb.move_to(3.5, 3.5);
                pb.line_to(16.5, 16.5);
            }
        }
        Icon::Wheel => {
            // A hand with its first finger out, and beside it the way it moves the page:
            // down. (It was a mouse with its wheel, which at this size was a pill with a dot.)
            pb.move_to(5.9, 12.7);
            pb.line_to(5.9, 5.0);
            pb.cubic_to(5.9, 3.0, 8.5, 3.0, 8.5, 5.0);
            pb.line_to(8.5, 9.0);
            pb.cubic_to(10.3, 8.7, 11.4, 9.6, 11.4, 11.2);
            pb.line_to(11.4, 13.1);
            pb.cubic_to(11.4, 15.1, 10.1, 16.5, 8.4, 16.5);
            pb.line_to(7.9, 16.5);
            pb.cubic_to(6.4, 16.5, 5.4, 15.9, 4.7, 14.7);
            pb.line_to(3.4, 12.5);
            pb.cubic_to(2.9, 11.5, 4.2, 10.7, 4.9, 11.6);
            pb.line_to(5.9, 12.9);
            pb.move_to(15.7, 6.6);
            pb.line_to(15.7, 13.6);
            pb.move_to(14.1, 12.0);
            pb.line_to(15.7, 13.6);
            pb.line_to(17.3, 12.0);
        }
        Icon::Camera => {
            pb.move_to(3.5, 7.2);
            pb.quad_to(3.5, 5.5, 5.2, 5.5);
            pb.line_to(6.6, 5.5);
            pb.line_to(7.7, 3.8);
            pb.line_to(12.3, 3.8);
            pb.line_to(13.4, 5.5);
            pb.line_to(14.8, 5.5);
            pb.quad_to(16.5, 5.5, 16.5, 7.2);
            pb.line_to(16.5, 13.8);
            pb.quad_to(16.5, 15.5, 14.8, 15.5);
            pb.line_to(5.2, 15.5);
            pb.quad_to(3.5, 15.5, 3.5, 13.8);
            pb.close();
            pb.push_circle(10.0, 10.5, 2.75);
        }
        Icon::Info => {
            pb.push_circle(10.0, 10.0, 7.5);
            pb.move_to(10.0, 9.0);
            pb.line_to(10.0, 14.0);
            pb.move_to(10.0, 6.3);
            pb.line_to(10.0, 6.5);
        }
        Icon::Warn => {
            pb.move_to(10.0, 3.2);
            pb.line_to(17.6, 16.2);
            pb.line_to(2.4, 16.2);
            pb.close();
            pb.move_to(10.0, 8.2);
            pb.line_to(10.0, 11.6);
            pb.move_to(10.0, 13.8);
            pb.line_to(10.0, 14.0);
        }
        Icon::Look => {
            // (the shaded half: three lines across it, each as long as the disc is wide there)
            pb.push_circle(10.0, 10.0, 7.5);
            pb.move_to(10.0, 2.5);
            pb.line_to(10.0, 17.5);
            for dy in [-3.6f32, 0.0, 3.6] {
                pb.move_to(10.0, 10.0 + dy);
                pb.line_to(10.0 + (7.5f32 * 7.5 - dy * dy).sqrt(), 10.0 + dy);
            }
        }
        Icon::Tiles => {
            for (x, y) in [(3.5, 3.5), (11.0, 3.5), (3.5, 11.0), (11.0, 11.0)] {
                if let Some(p) = rrect(x, y, 5.5, 5.5, 1.2) {
                    pb.push_path(&p);
                }
            }
        }
        Icon::Install => {
            pb.move_to(10.0, 4.0);
            pb.line_to(10.0, 13.0);
            pb.move_to(6.0, 9.5);
            pb.line_to(10.0, 13.5);
            pb.line_to(14.0, 9.5);
            pb.move_to(4.5, 16.0);
            pb.line_to(15.5, 16.0);
        }
        Icon::Gif => {
            // (a frame 23 units wide, its middle on the grid's, in the icons' own line; the
            // letters 6 high, centred in it both ways, in a finer line, so that they stay open
            // at the smallest size)
            if let Some(p) = rrect(-1.5, 4.5, 23.0, 11.0, 2.6) {
                pb.push_path(&p);
            }
            let mut w = PathBuilder::new();
            // G: most of a circle, open at the upper right, and its bar in towards the middle
            arc(&mut w, 5.0, 10.0, 3.0, (-40.0f32).to_radians(), (-340.0f32).to_radians());
            w.line_to(7.82, 10.0);
            w.line_to(6.0, 10.0);
            // I
            w.move_to(11.1, 7.0);
            w.line_to(11.1, 13.0);
            // F
            w.move_to(14.2, 13.0);
            w.line_to(14.2, 7.0);
            w.line_to(18.0, 7.0);
            w.move_to(14.2, 10.0);
            w.line_to(17.3, 10.0);
            if let Some(p) = w.finish() {
                let stroke = Stroke { width: 1.3, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
                pm.stroke_path(&p, &paint(rgb, 255), &stroke, t, None);
            }
        }
        Icon::Stop => {
            if let Some(p) = rrect(5.5, 5.5, 9.0, 9.0, 1.75) {
                pm.fill_path(&p, &paint(rgb, 255), FillRule::Winding, t, None);
            }
            return;
        }
    }
    if let Some(p) = pb.finish() {
        let stroke = Stroke {
            width: 1.6,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pm.stroke_path(&p, &paint(rgb, 255), &stroke, t, None);
    }
}

/// A colour from its hue (degrees), saturation and lightness (0 to 1 each).
pub fn hsl(h: f32, s: f32, l: f32) -> u32 {
    let h = h.rem_euclid(360.0);
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let q = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u32;
    (q(r) << 16) | (q(g) << 8) | q(b)
}

/// The hue (degrees), saturation and lightness of a colour.
pub fn to_hsl(rgb: u32) -> (f32, f32, f32) {
    let (r, g, b) = (((rgb >> 16) & 0xff) as f32 / 255.0, ((rgb >> 8) & 0xff) as f32 / 255.0, (rgb & 0xff) as f32 / 255.0);
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let l = (hi + lo) / 2.0;
    let d = hi - lo;
    if d < 1e-4 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-4);
    let h = if hi == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if hi == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s.min(1.0), l)
}

/// The hue a point lies at on a ring of hues round (cx, cy): red at the top, then clockwise
/// through yellow, green, blue and back. The drawing (`hue_ring`) and the picking share it.
pub fn hue_at(dx: f32, dy: f32) -> f32 {
    (dy.atan2(dx).to_degrees() + 90.0).rem_euclid(360.0)
}

/// A ring of every hue between the radii `r0` and `r1` (a full disc with `r0` 0), smooth at
/// its edges; `white` of the middle of a disc is mixed towards white (a colour wheel in
/// small). tiny-skia has no gradient that goes round, so each pixel is worked out here.
pub fn hue_ring(pm: &mut PixmapMut, cx: f32, cy: f32, r0: f32, r1: f32, white: f32) {
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let (x0, x1) = (((cx - r1).floor() as i32 - 1).max(0), ((cx + r1).ceil() as i32 + 1).min(w));
    let (y0, y1) = (((cy - r1).floor() as i32 - 1).max(0), ((cy + r1).ceil() as i32 + 1).min(h));
    let data = pm.data_mut();
    for y in y0..y1 {
        for x in x0..x1 {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let d = (dx * dx + dy * dy).sqrt();
            let mut cover = (r1 - d + 0.5).clamp(0.0, 1.0);
            if r0 > 0.0 {
                cover *= (d - r0 + 0.5).clamp(0.0, 1.0);
            }
            if cover <= 0.0 {
                continue;
            }
            let k = white * (1.0 - d / r1.max(0.01)).clamp(0.0, 1.0);
            let c = hsl(hue_at(dx, dy), 0.92, 0.54 + 0.46 * k);
            let i = ((y * w + x) * 4) as usize;
            // (the buffer is BGRA)
            for (j, v) in [c & 0xff, (c >> 8) & 0xff, (c >> 16) & 0xff, 255].into_iter().enumerate() {
                let old = data[i + j] as f32;
                data[i + j] = (old + (v as f32 - old) * cover).round() as u8;
            }
        }
    }
}

/// The dot of "More colours": every hue round a small disc, paler towards its middle, with
/// the same thin rim as the colour dots beside it.
pub fn draw_spectrum_dot(pm: &mut PixmapMut, cx: f32, cy: f32, r: f32) {
    hue_ring(pm, cx, cy, 0.0, r, 0.75);
    stroke_circle(pm, cx, cy, r, 1.0, layer(), la(70));
}

/// The dot of "More colours" while a colour of the palette's own is in use (none of the row's
/// five): that colour in its middle, inside a rim of every hue `rim` thick. The button then
/// says what is being drawn with; a plain rainbow said only that it was none of the five.
pub fn draw_spectrum_dot_of(pm: &mut PixmapMut, cx: f32, cy: f32, r: f32, rgb: u32, rim: f32) {
    hue_ring(pm, cx, cy, 0.0, r, 0.0);
    fill_circle(pm, cx, cy, (r - rim).max(0.5), rgb, 255);
    stroke_circle(pm, cx, cy, r, 1.0, layer(), la(70));
}

/// The mark of the colour in use, the same wherever a colour is chosen (the toolbar's row, the
/// ring's swatches, the palette's dots and tones): a blue outline 2 units thick, 1 unit clear
/// of the dot, so that the dot's own colour and the outline never run together. `r` is the
/// dot's radius as it is drawn; the glowing tile of what is pointed at lies outside all of it.
/// On that tile (`lit`), itself blue, the outline takes the tile's lighter edge colour.
pub fn chosen_ring(pm: &mut PixmapMut, cx: f32, cy: f32, r: f32, sc: f32, lit: bool) {
    let (gap, wd) = ((1.0 * sc).max(1.0), (2.0 * sc).max(1.0));
    // (the dot's hairline rim reaches half a pixel beyond `r`)
    stroke_circle(pm, cx, cy, r + 0.5 + gap + wd / 2.0, wd, if lit { lit_colors(false).1 } else { ACCENT }, 255);
}

/// The Skyshot mark (see icon.rs) in a square of `s` at (x, y).
pub fn draw_logo(pm: &mut PixmapMut, x: f32, y: f32, s: f32) {
    crate::icon::draw_shapes(pm, &crate::icon::logo(), x, y, s);
}

#[cfg(test)]
#[path = "draw_tests.rs"]
mod tests;
