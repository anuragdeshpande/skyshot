//! The thumbnail of a capture, shown in a corner of the screen for a few seconds in place of
//! a text note: the picture small, what was done with it ("Copied", "Saved"), and buttons to
//! copy it, save it and close. A click on the picture pins it on the screen. The same card
//! shows after a PDF was saved and after a recording (`Kind`): then its buttons show the file
//! in its folder, and a recording can be trimmed. Here is how it is measured and drawn; its
//! window is each system's own.

use crate::draw::*;
use crate::glass;
use crate::output::Image;
use crate::text::{self, Font};
use tiny_skia::{Pixmap, PixmapMut, PixmapPaint, Transform};

/// Whether the card of a screenshot has the Mark up button: where the history has it
/// (ui/history.rs), for the same reason.
pub const MARKS_UP: bool = crate::ui::history::MARK_UP;

/// The card, in design units (a little wider where it has the Mark up button, so that what
/// it says still stands whole beside five buttons).
pub const W: f32 = if MARKS_UP { 266.0 } else { 236.0 };
/// The part of it that holds the picture.
pub const PIC_H: f32 = 148.0;
/// The strip under the picture: what was done, and the buttons.
pub const BAR_H: f32 = 40.0;
pub const H: f32 = PIC_H + BAR_H;
/// Room around the card for its shadow.
pub const M: f32 = 30.0;
/// How far the card stands from the corner of the screen.
pub const EDGE: f32 = 18.0;
/// The picture's inset in its part of the card.
const INSET: f32 = 8.0;
/// How long the card stays, in milliseconds, once it is fully shown (it stays for as long as
/// the pointer is over it).
pub const HOLD_MS: u128 = 3000;

/// Whether this system lets the picture be dragged from the card into other programs (as
/// a file: a mail, a chat, a folder).
pub const DRAGS: bool = true;

/// How far the pointer moves with the button down before it is a drag and not a click, in
/// design units.
pub const DRAG_AFTER: f32 = 6.0;

/// How long the card of a recording stays: long enough to reach Trim.
pub const FILM_HOLD_MS: u128 = 5000;

/// What a move with the button down on the card is, once it has gone `DRAG_AFTER`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Gesture {
    /// Mostly to the right, from anywhere on the card: the card follows the pointer and, let go
    /// far or fast enough, slides off the screen and is gone.
    Swipe,
    /// Any other way, from the picture: the picture is dragged out as a file.
    Drag,
    /// Any other way, from the strip: nothing (a click still counts where it is let go).
    Nothing,
}

/// What a move of (dx, dy) design units from where the button went down is; None while it is
/// still a click.
pub fn gesture(dx: f32, dy: f32, on_picture: bool) -> Option<Gesture> {
    if dx.abs() < DRAG_AFTER && dy.abs() < DRAG_AFTER {
        return None;
    }
    Some(if dx > 0.0 && dx >= dy.abs() {
        Gesture::Swipe
    } else if on_picture && DRAGS {
        Gesture::Drag
    } else {
        Gesture::Nothing
    })
}

/// How far to the right a card is let go to be gone, in design units.
pub const SWIPE_GONE: f32 = 70.0;
/// How fast a short swipe to the right must be at the end to be gone, in design units a
/// millisecond (a flick).
pub const FLICK: f32 = 0.45;
/// How long the card takes to slide off the screen, or back, once it is let go.
pub const SETTLE_MS: u128 = 180;

/// Whether a card swiped `dx` design units to the right, moving at `speed` when let go, goes.
pub fn swipe_away(dx: f32, speed: f32) -> bool {
    dx >= SWIPE_GONE || (dx >= 2.0 * DRAG_AFTER && speed >= FLICK)
}

/// How much of the card shows while it is `dx` design units to the right (1 in place, 0 gone).
pub fn swipe_alpha(dx: f32) -> f32 {
    (1.0 - dx.max(0.0) / (W + EDGE + M)).clamp(0.0, 1.0)
}

/// Where a card let go `from` design units to the right is `e` milliseconds later: off the
/// screen when it goes, back in place when not, eased; None once it is there.
pub fn settle_at(from: f32, gone: bool, e: u128) -> Option<f32> {
    if e >= SETTLE_MS {
        return None;
    }
    let to = if gone { W + EDGE + M } else { 0.0 };
    let t = e as f32 / SETTLE_MS as f32;
    let k = 1.0 - (1.0 - t).powi(3);
    Some(from + (to - from) * k)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    /// The picture itself: a click pins it on the screen (a recording: opens it to be trimmed).
    Picture,
    Copy,
    Save,
    Close,
    /// Opens the recording to be trimmed.
    Trim,
    /// Shows the saved file in its folder.
    Folder,
    /// Prints the picture (where the system prints: ui/print.rs).
    Print,
    /// Opens the picture in the overlay, to be marked up (a screenshot's card, where `MARKS_UP`).
    MarkUp,
}

/// What the card is of.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Kind {
    /// A screenshot that was copied or saved as a picture: Copy, Save, Close.
    #[default]
    Shot,
    /// A screenshot saved as a PDF: its file in its folder, Close; the picture still pins.
    Pdf,
    /// A recording (the picture is its first frame): Trim, its file in its folder, Close.
    Film,
}

/// How long the card stays once it is fully shown, in milliseconds.
pub fn hold_ms(kind: Kind) -> u128 {
    if kind == Kind::Film {
        FILM_HOLD_MS
    } else {
        HOLD_MS
    }
}

/// What the card shows at this moment.
#[derive(Clone)]
pub struct View {
    /// What was done with the picture: "Copied", "Saved".
    pub label: String,
    pub hover: Option<Item>,
}

/// Every clickable part as (item, [x, y, w, h]) in design units.
#[allow(dead_code)]
pub fn items() -> Vec<(Item, [f32; 4])> {
    items_of(Kind::Shot)
}

/// The same for a card of any kind: its buttons from the right, then the picture.
pub fn items_of(kind: Kind) -> Vec<(Item, [f32; 4])> {
    let (b, y) = (28.0, PIC_H + (BAR_H - 28.0) / 2.0);
    let buttons: &[Item] = match kind {
        Kind::Shot => &[Item::Close, Item::Save, Item::Copy, Item::Print, Item::MarkUp],
        Kind::Pdf => &[Item::Close, Item::Folder, Item::Print],
        Kind::Film => &[Item::Close, Item::Folder, Item::Trim],
    };
    let buttons: Vec<Item> = buttons.iter().copied().filter(|b| (*b != Item::Print || crate::ui::print::PRINTS) && (*b != Item::MarkUp || MARKS_UP)).collect();
    let mut v: Vec<(Item, [f32; 4])> = buttons.iter().enumerate().map(|(i, item)| (*item, [W - 8.0 - (i as f32 + 1.0) * b - i as f32 * 2.0, y, b, b])).collect();
    v.push((Item::Picture, [0.0, 0.0, W, PIC_H]));
    v
}

/// What lies at (x, y), in design units from the card's top left corner.
#[allow(dead_code)]
pub fn item_at(x: f32, y: f32) -> Option<Item> {
    item_at_of(Kind::Shot, x, y)
}

pub fn item_at_of(kind: Kind, x: f32, y: f32) -> Option<Item> {
    items_of(kind).into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
}

/// How large a picture of w x h pixels is drawn on the card, in pixels at scale `s`: as large
/// as fits its part of the card, never larger than it is.
pub fn fit(w: u32, h: u32, s: f32) -> (u32, u32) {
    let (room_w, room_h) = ((W - 2.0 * INSET) * s, (PIC_H - 2.0 * INSET) * s);
    let k = (room_w / w.max(1) as f32).min(room_h / h.max(1) as f32).min(1.0);
    (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1))
}

/// For a picture far taller than the card (a page from a scrolling capture): the size of its
/// top part shown across the card's width, in pixels at scale `s`, and the scale it is drawn
/// at. None for any other picture (see `fit`).
fn page_size(w: u32, h: u32, s: f32) -> Option<(u32, u32, f32)> {
    let (room_w, room_h) = ((W - 2.0 * INSET) * s, (PIC_H - 2.0 * INSET) * s);
    if (h as f32 / w.max(1) as f32) <= 1.6 * room_h / room_w {
        return None;
    }
    let k = (room_w / w.max(1) as f32).min(1.0);
    Some((((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round()).min(room_h).max(1.0) as u32, k))
}

/// The size the picture has on the card, in pixels at scale `s`.
#[cfg(test)]
fn shown_size(w: u32, h: u32, s: f32) -> (u32, u32) {
    page_size(w, h, s).map(|(w, h, _)| (w, h)).unwrap_or_else(|| fit(w, h, s))
}

/// The picture made small for the card (see `fit`), once, when the card is shown.
pub fn small(img: &Image, s: f32) -> Option<Pixmap> {
    small_of(img, s, false)
}

/// The same for a freeform area (`clear`): what lies outside its shape stays see-through.
pub fn small_of(img: &Image, s: f32, clear: bool) -> Option<Pixmap> {
    let full = if clear { crate::ui::pin::prepare_clear(img)? } else { crate::ui::pin::prepare(img)? };
    small_from(&full, s)
}

/// The same from the picture as it is drawn (`ui::pin::prepare`), which the way in keeps.
pub fn small_from(full: &Pixmap, s: f32) -> Option<Pixmap> {
    let (iw, ih) = (full.width(), full.height());
    let paint = PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..PixmapPaint::default() };
    // A page far taller than the card (a scrolling capture) shows its top across the card's
    // width, not the whole of it as a thin strip.
    if let Some((w, h, k)) = page_size(iw, ih, s) {
        let mut out = Pixmap::new(w, h)?;
        out.draw_pixmap(0, 0, full.as_ref(), &paint, Transform::from_scale(k, k), None);
        return Some(out);
    }
    let (w, h) = fit(iw, ih, s);
    let mut out = Pixmap::new(w, h)?;
    out.draw_pixmap(0, 0, full.as_ref(), &paint, Transform::from_scale(w as f32 / iw.max(1) as f32, h as f32 / ih.max(1) as f32), None);
    Some(out)
}

/// Whether a label says that something could not be done ("Could not copy").
pub fn failed(label: &str) -> bool {
    label.starts_with("Could not")
}

/// What the strip says: what was done, or what a click would do.
#[allow(dead_code)]
pub fn says(v: &View) -> &str {
    says_of(v, Kind::Shot)
}

pub fn says_of(v: &View, kind: Kind) -> &str {
    match v.hover {
        // (short enough to stand whole beside four buttons; the drag needs no word: the card
        // comes with the pointer)
        Some(Item::Picture) if kind == Kind::Film => "Click to trim",
        Some(Item::Picture) => "Click to pin",
        Some(Item::Copy) => "Copy",
        Some(Item::Save) => "Save",
        Some(Item::Close) => "Close",
        Some(Item::Trim) => "Trim",
        Some(Item::Folder) => "Show in folder",
        Some(Item::Print) => "Print",
        Some(Item::MarkUp) => "Mark up",
        None => &v.label,
    }
}

/// Draws the card into a premultiplied BGRA buffer of lw x lh pixels (the card and the room
/// for its shadow). `bd` is the blurred screen behind it, `pic` the picture from `small`.
#[allow(dead_code)]
pub fn draw(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, bd: Option<&Pixmap>, pic: &Pixmap) {
    draw_of(buf, lw, lh, s, v, Kind::Shot, bd, pic)
}

/// The same for a card of any kind.
#[allow(clippy::too_many_arguments)]
pub fn draw_of(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, kind: Kind, bd: Option<&Pixmap>, pic: &Pixmap) {
    buf.fill(0);
    let o = (M * s).round();
    let u = |x: f32| o + x * s;
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        glass::panel(&mut pm, bd, o, o, W * s, H * s, 14.0 * s, s * 0.8, 150);
        // The picture, in the middle of its part, on a darker ground with a thin line around.
        let (pw, ph) = (pic.width() as f32, pic.height() as f32);
        let (px, py) = slot(pic.width(), pic.height(), s);
        let (px, py) = (px as f32, py as f32);
        fill_rrect(&mut pm, u(INSET) - 2.0, u(INSET) - 2.0, (W - 2.0 * INSET) * s + 4.0, (PIC_H - 2.0 * INSET) * s + 4.0, 8.0 * s, 0x000000, 46);
        pm.draw_pixmap(px as i32, py as i32, pic.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        stroke_rrect(&mut pm, px - 0.5, py - 0.5, pw + 1.0, ph + 1.0, 1.0, 1.0, layer(), la(40));
        if v.hover == Some(Item::Picture) {
            // (under the pointer: a light veil and a pin in the middle say that a click pins it)
            fill_rrect(&mut pm, px, py, pw, ph, 1.0, 0x000000, 70);
            fill_circle(&mut pm, u(W / 2.0), u(PIC_H / 2.0), 17.0 * s, ACCENT, 255);
            draw_icon(&mut pm, if kind == Kind::Film { Icon::Trim } else { Icon::Pin }, u(W / 2.0), u(PIC_H / 2.0), 16.0 * s, 0xffffff);
        }
        // The strip: a tick with what was done, and the buttons.
        fill_rrect(&mut pm, u(0.0) + 1.0, u(PIC_H).round(), W * s - 2.0, 1.0, 0.0, layer(), la(20));
        if v.hover.is_none() {
            // (a tick for what was done; what could not be done has no tick)
            let (icon, rgb) = if failed(&v.label) { (Icon::Warn, warn()) } else { (Icon::Check, pick(0x7fd9a4, 0x1f7a4d, 0x7fd9a4)) };
            draw_icon(&mut pm, icon, u(18.0), u(PIC_H + BAR_H / 2.0), 14.0 * s, rgb);
        }
        for (item, [x, y, w, h]) in items_of(kind) {
            let icon = match item {
                Item::Copy => Icon::Copy,
                Item::Save => Icon::Save,
                Item::Close => Icon::Close,
                Item::Trim => Icon::Trim,
                Item::Folder => Icon::Folder,
                Item::Print => Icon::Print,
                Item::MarkUp => Icon::Pen,
                Item::Picture => continue,
            };
            let hot = v.hover == Some(item);
            // (pointed at: the glowing tile of the rest of Skyshot, red on the close button)
            if hot {
                hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, item == Item::Close, true, s);
            }
            draw_icon(&mut pm, icon, u(x + w / 2.0), u(y + h / 2.0), 15.0 * s, if hot { lit_ink(item == Item::Close) } else { soft() });
        }
    }
    let words = says_of(v, kind);
    // (cut to the room left of the buttons)
    let room = items_of(kind).iter().filter(|(i, _)| *i != Item::Picture).map(|(_, r)| r[0]).fold(W, f32::min) - if v.hover.is_none() { 30.0 } else { 14.0 } - 6.0;
    let th = text::measure("Ag", Font::Body, s).1 as f32 / s;
    let x = if v.hover.is_none() { 30.0 } else { 14.0 };
    // What went wrong is said in full: if it has no room beside the buttons it stands on a
    // line of its own above them, over the foot of the picture (it ended in "…").
    if v.hover.is_none() && failed(words) && text::measure(words, Font::Body, s).0 as f32 / s > room {
        let band = 26.0;
        if let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) {
            fill_rect(&mut pm, u(INSET), u(PIC_H - INSET - band).round(), (W - 2.0 * INSET) * s, band * s, solid_rgb(), 235);
        }
        let words = &crate::ui::panel::fit_end(words, W - 2.0 * INSET - 16.0, Font::Body, s);
        text::draw(buf, lw, lh, (o + (INSET + 8.0) * s).round() as i32, (o + (PIC_H - INSET - band + (band - th) / 2.0) * s).round() as i32, words, Font::Body, warn(), 255, s);
        return;
    }
    let words = &crate::ui::panel::fit_end(words, room, Font::Body, s);
    text::draw(buf, lw, lh, (o + x * s).round() as i32, (o + (PIC_H + (BAR_H - th) / 2.0) * s).round() as i32, words, Font::Body, if failed(words) { warn() } else { soft() }, 255, s);
}

// The way in. A capture's card does not just appear: the picture starts where the captured
// area was on the screen, at its own size, glides into its place on the card while it
// shrinks, and the card's glass and strip then grow in around it. Here is the path, the
// timing and the drawing of it; each system has its own window for the flying picture.

/// How long the picture flies, in milliseconds.
pub const FLY_MS: u128 = 340;
/// When the card starts to grow in around the picture (it is all but there), and for how long.
pub const GROW_AT: u128 = 290;
pub const GROW_MS: u128 = 150;
/// The whole way in.
pub const ENTER_MS: u128 = GROW_AT + GROW_MS;
/// The most pixels the flying picture has: a larger area's picture starts smaller, about the
/// area's middle (a whole 4K screen redrawn each frame would not keep up with the screen).
pub const FLY_MAX_PX: f32 = 4_000_000.0;
/// The room around the flying picture for its shadow, in design units.
pub const FLY_M: f32 = 30.0;

/// Where the picture (pw x ph pixels, from `small`) lies in the card's window, in pixels at
/// scale `s`: in the middle of its part.
pub fn slot(pw: u32, ph: u32, s: f32) -> (i32, i32) {
    let o = (M * s).round();
    ((o + W / 2.0 * s - pw as f32 / 2.0).round() as i32, (o + PIC_H / 2.0 * s - ph as f32 / 2.0).round() as i32)
}

/// The flight of a picture: from where it was taken to its place on the card, both as
/// [x, y, w, h] in screen pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Flight {
    pub from: [f32; 4],
    pub to: [f32; 4],
}

/// The flight of a picture of `img` pixels taken from `area` on the screen to `to`, its place
/// on the card. None when there is none: the area is not known, less motion is asked for
/// (`reduced`: the card only fades in), or the card does not show the whole picture (a tall
/// page shows its top).
pub fn flight(area: Option<[f32; 4]>, img: (u32, u32), to: [f32; 4], reduced: bool) -> Option<Flight> {
    let [ax, ay, aw, ah] = area?;
    if reduced || aw < 1.0 || ah < 1.0 || img.0 == 0 || img.1 == 0 || to[2] < 4.0 || to[3] < 4.0 {
        return None;
    }
    let (shape, lands) = (img.0 as f32 / img.1 as f32, to[2] / to[3]);
    if (shape / lands - 1.0).abs() > 0.25 {
        return None;
    }
    // The picture in its own shape, as large as the area holds (the area itself, for a
    // capture just made), about the area's middle; never more pixels than can be drawn in
    // time, and never smaller than it lands.
    let (iw, ih) = (img.0 as f32, img.1 as f32);
    let k = (aw / iw).min(ah / ih).min((FLY_MAX_PX / (iw * ih)).sqrt()).max(to[2] / iw);
    let (w, h) = (iw * k, ih * k);
    Some(Flight { from: [ax + (aw - w) / 2.0, ay + (ah - h) / 2.0, w, h], to })
}

/// How far the flight has come at `t` (0 to 1): it starts from rest, is fastest early and
/// comes in slowly.
pub fn glide(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t.powf(1.6)).powi(3)
}

/// The same for the picture's size, with a tiny settle: it shrinks a breath past its size on
/// the card and comes back to it.
pub fn settle(t: f32) -> f32 {
    let (u, c) = (glide(t) - 1.0, 0.6);
    1.0 + (c + 1.0) * u * u * u + c * u * u
}

impl Flight {
    /// Where the picture is `e` milliseconds after it set off: at first where it was taken,
    /// from `FLY_MS` on exactly in its place on the card. Its shape is kept all the way (its
    /// width and height shrink by the same measure).
    pub fn at(&self, e: f32) -> [f32; 4] {
        if e >= FLY_MS as f32 {
            return self.to;
        }
        let t = (e / FLY_MS as f32).max(0.0);
        let (p, z) = (glide(t), settle(t));
        let (f, to) = (self.from, self.to);
        let (w, h) = (f[2] * (to[2] / f[2]).powf(z), f[3] * (to[3] / f[3]).powf(z));
        let mid = |i: usize| crate::ui::anim::mix(f[i] + f[i + 2] / 2.0, to[i] + to[i + 2] / 2.0, p);
        [mid(0) - w / 2.0, mid(1) - h / 2.0, w, h]
    }
}

/// How strong the flying picture's shadow is at `e` milliseconds (0 to 1): none where it
/// lifts off the screen, grown full well before it lands, and gone again as the card, which
/// has its own, grows in.
pub fn fly_shadow(e: f32) -> f32 {
    crate::ui::anim::ease_out(e.max(0.0) / (FLY_MS as f32 * 0.45)) * (1.0 - grown(e))
}

/// How much of the flying picture shows at `e` milliseconds (0 to 1): all of it until the
/// card under it is whole and it has landed, then it fades away over the same picture on the
/// card.
pub fn fly_alpha(e: f32) -> f32 {
    1.0 - ((e - FLY_MS as f32) / (ENTER_MS - FLY_MS) as f32).clamp(0.0, 1.0)
}

/// How much of the card has grown in around the picture at `e` milliseconds (0 to 1).
pub fn grown(e: f32) -> f32 {
    crate::ui::anim::ease_out((e - GROW_AT as f32) / GROW_MS as f32)
}

/// The part of the card's window (lw x lh pixels) that shows when it has grown `k` (0 to 1):
/// from the picture `pic` ([x, y, w, h] in the window) out to the whole window with its
/// shadow, as (left, top, right, bottom); its edge is soft over `feather` pixels, which at
/// k = 1 lie outside the window.
pub fn reveal(k: f32, lw: i32, lh: i32, pic: [f32; 4], feather: f32) -> [f32; 4] {
    let k = k.clamp(0.0, 1.0);
    let mix = crate::ui::anim::mix;
    [mix(pic[0], -feather, k), mix(pic[1], -feather, k), mix(pic[0] + pic[2], lw as f32 + feather, k), mix(pic[1] + pic[3], lh as f32 + feather, k)]
}

/// Keeps of a drawn window (premultiplied, lw x lh pixels) only what lies in `r` (from
/// `reveal`), with a soft edge of `feather` pixels inside it.
pub fn mask(buf: &mut [u8], lw: i32, lh: i32, r: [f32; 4], feather: f32) {
    let f = feather.max(0.01);
    let cover = |v: f32, a: f32, b: f32| ((v + 0.5 - a).min(b - v - 0.5) / f).clamp(0.0, 1.0);
    for (y, row) in buf.chunks_exact_mut((lw.max(1) * 4) as usize).take(lh.max(0) as usize).enumerate() {
        let cy = cover(y as f32, r[1], r[3]);
        if cy <= 0.0 {
            row.fill(0);
            continue;
        }
        for (x, p) in row.chunks_exact_mut(4).enumerate() {
            let c = cy.min(cover(x as f32, r[0], r[2]));
            if c < 1.0 {
                let c = (c * 256.0) as u32;
                for v in p {
                    *v = ((*v as u32 * c) >> 8) as u8;
                }
            }
        }
    }
}

/// The flying picture, kept at every half of its size down to the card's: a frame is drawn
/// from the nearest one above its size, so that each costs what it shows and no more.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Sprite {
    levels: Vec<Pixmap>,
    /// A freeform area: see-through outside its shape, and without a shadow (which would be
    /// that of a rectangle).
    pub shaped: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Sprite {
    /// `full` is the picture as it is drawn (`ui::pin::prepare`); it lands `least` pixels wide.
    pub fn new(full: Pixmap, least: u32, shaped: bool) -> Sprite {
        let mut levels = vec![full];
        while let Some(half) = levels.last().filter(|l| l.width() / 2 >= least.max(1) && l.height() / 2 >= 1).and_then(halved) {
            levels.push(half);
        }
        Sprite { levels, shaped }
    }

    /// Draws a frame (see `paint`) with the picture `pic[2]` x `pic[3]` pixels.
    pub fn draw(&self, buf: &mut [u8], bw: i32, win: (i32, i32), pic: [i32; 4], shadow: f32, s: f32) {
        let (w, h) = (pic[2].max(1) as u32, pic[3].max(1) as u32);
        let level = self.levels.iter().rev().find(|l| l.width() >= w && l.height() >= h).unwrap_or(&self.levels[0]);
        paint(buf, bw, win, pic, level, if self.shaped { 0.0 } else { shadow }, s);
    }
}

/// A picture at half its size (each pixel the mean of four).
fn halved(src: &Pixmap) -> Option<Pixmap> {
    let (w, h) = (src.width() / 2, src.height() / 2);
    let mut out = Pixmap::new(w, h)?;
    let (data, stride) = (src.data(), src.width() as usize * 4);
    glass::rows_par(out.data_mut(), w as i32, [0, 0, w as i32, h as i32], |j, row| {
        let (a, b) = (&data[2 * j * stride..], &data[(2 * j + 1) * stride..]);
        for (x, p) in row.chunks_exact_mut(4).enumerate() {
            for (c, v) in p.iter_mut().enumerate() {
                let i = x * 8 + c;
                *v = ((a[i] as u32 + a[i + 4] as u32 + b[i] as u32 + b[i + 4] as u32 + 2) / 4) as u8;
            }
        }
    });
    Some(out)
}

/// Two pixels mixed, `w` of 256 parts of the second.
#[inline(always)]
fn mix_px(a: u32, b: u32, w: u32) -> u32 {
    let v = 256 - w;
    let rb = (((a & 0x00ff_00ff) * v + (b & 0x00ff_00ff) * w) >> 8) & 0x00ff_00ff;
    let ag = (((a >> 8) & 0x00ff_00ff) * v + ((b >> 8) & 0x00ff_00ff) * w) & 0xff00_ff00;
    rb | ag
}

/// Draws a frame of the flight into the top left `win` (w, h) pixels of a premultiplied
/// buffer `bw` pixels wide: the picture `src` made `pic` ([x, y, w, h], within `win`) large,
/// and around it a soft shadow of strength `shadow` (0 to 1). Everything else is cleared.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn paint(buf: &mut [u8], bw: i32, win: (i32, i32), pic: [i32; 4], src: &Pixmap, shadow: f32, s: f32) {
    let [px, py, pw, ph] = pic;
    if pw < 1 || ph < 1 || px < 0 || py < 0 || px + pw > win.0 || py + ph > win.1 || win.0 > bw {
        return;
    }
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let (data, stride) = (src.data(), sw as usize * 4);
    let same = sw == pw && sh == ph;
    // Where each column of the picture reads from: the pixel to its left and how much of the
    // next one (of 256).
    let reads = |n: i32, of: i32| -> Vec<(u32, u32)> {
        (0..n)
            .map(|i| {
                let v = ((i as f32 + 0.5) * of as f32 / n as f32 - 0.5).clamp(0.0, (of - 1) as f32);
                (v as u32, ((v - v.floor()) * 256.0) as u32)
            })
            .collect()
    };
    let cols = if same { Vec::new() } else { reads(pw, sw) };
    let rows = if same { Vec::new() } else { reads(ph, sh) };
    // The shadow: of the picture's rectangle a little lower down, fading out over `reach`.
    let (reach, low, dark) = (FLY_M * s * 0.85, 7.0 * s * shadow, 0.34 * shadow.clamp(0.0, 1.0));
    let shade = |d2: f32| -> u8 {
        let k = 1.0 - d2.sqrt() / reach;
        if k <= 0.0 {
            0
        } else {
            (dark * k * k * 255.0) as u8
        }
    };
    glass::rows_par(buf, bw, [0, 0, win.0, win.1], |y, row| {
        let y = y as i32;
        let inside = y >= py && y < py + ph;
        // the shadow's part of this row: left and right of the picture, or all of it
        let dy = (py as f32 + low - y as f32 - 0.5).max(y as f32 + 0.5 - (py + ph) as f32 - low).max(0.0);
        if dark <= 0.0 || dy >= reach {
            if inside {
                row[..px as usize * 4].fill(0);
                row[(px + pw) as usize * 4..].fill(0);
            } else {
                row.fill(0);
            }
        } else {
            for (x, p) in row.chunks_exact_mut(4).enumerate() {
                let x = x as i32;
                if inside && x >= px && x < px + pw {
                    continue;
                }
                let dx = (px as f32 - x as f32 - 0.5).max(x as f32 + 0.5 - (px + pw) as f32).max(0.0);
                p.copy_from_slice(&[0, 0, 0, shade(dx * dx + dy * dy)]);
            }
        }
        if !inside {
            return;
        }
        let out = &mut row[px as usize * 4..(px + pw) as usize * 4];
        let j = (y - py) as usize;
        if same {
            out.copy_from_slice(&data[j * stride..j * stride + pw as usize * 4]);
            return;
        }
        let (y0, wy) = rows[j];
        let y1 = (y0 + 1).min(sh as u32 - 1);
        let (a, b) = (&data[y0 as usize * stride..][..stride], &data[y1 as usize * stride..][..stride]);
        let at = |line: &[u8], x: usize| u32::from_le_bytes([line[x * 4], line[x * 4 + 1], line[x * 4 + 2], line[x * 4 + 3]]);
        for (p, (x0, wx)) in out.chunks_exact_mut(4).zip(&cols) {
            let (x0, x1) = (*x0 as usize, (*x0 as usize + 1).min(sw as usize - 1));
            let top = mix_px(at(a, x0), at(a, x1), *wx);
            let bottom = mix_px(at(b, x0), at(b, x1), *wx);
            p.copy_from_slice(&mix_px(top, bottom, wy).to_le_bytes());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_lie_in_the_strip_and_do_not_overlap() {
        let its = items();
        let buttons: Vec<[f32; 4]> = its.iter().filter(|(i, _)| *i != Item::Picture).map(|(_, r)| *r).collect();
        assert_eq!(buttons.len(), 3 + crate::ui::print::PRINTS as usize + MARKS_UP as usize);
        for r in &buttons {
            assert!(r[0] >= 0.0 && r[0] + r[2] <= W && r[1] >= PIC_H && r[1] + r[3] <= H, "{r:?}");
            assert!(r[2] >= 24.0 && r[3] >= 24.0);
        }
        for (a, ra) in buttons.iter().enumerate() {
            for rb in buttons.iter().skip(a + 1) {
                assert!(ra[0] + ra[2] <= rb[0] || rb[0] + rb[2] <= ra[0], "{ra:?} {rb:?}");
            }
        }
    }

    #[test]
    fn every_part_is_hit_where_it_is_drawn() {
        for (item, r) in items() {
            assert_eq!(item_at(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), Some(item));
        }
        assert_eq!(item_at(W / 2.0, PIC_H / 2.0), Some(Item::Picture));
        assert_eq!(item_at(10.0, PIC_H + BAR_H / 2.0), None);
        assert_eq!(item_at(-1.0, 10.0), None);
        assert_eq!(item_at(W + 1.0, 10.0), None);
        assert_eq!(item_at(10.0, H + 1.0), None);
    }

    #[test]
    fn a_picture_fits_its_part_and_keeps_its_shape() {
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            for (w, h) in [(1920u32, 1080u32), (1080, 1920), (3000, 200), (200, 3000), (640, 480), (7680, 4320)] {
                let (fw, fh) = fit(w, h, s);
                assert!(fw as f32 <= (W - 2.0 * INSET) * s + 1.0 && fh as f32 <= (PIC_H - 2.0 * INSET) * s + 1.0, "{w}x{h} at {s}: {fw}x{fh}");
                assert!(fw >= 1 && fh >= 1);
                // (the same shape, to within a pixel of rounding)
                let (a, b) = (w as f32 / h as f32, fw as f32 / fh as f32);
                assert!(fw <= 3 || fh <= 3 || (a / b - 1.0).abs() < 0.12, "{w}x{h}: {fw}x{fh}");
            }
        }
    }

    #[test]
    fn a_small_picture_is_not_made_larger() {
        assert_eq!(fit(40, 30, 1.0), (40, 30));
        assert_eq!(fit(1, 1, 2.0), (1, 1));
        assert_eq!(fit(0, 0, 1.0), (1, 1));
    }

    #[test]
    fn the_strip_says_what_was_done_or_what_a_click_does() {
        let mut v = View { label: "Copied".into(), hover: None };
        assert_eq!(says(&v), "Copied");
        v.hover = Some(Item::Picture);
        assert_eq!(says(&v), "Click to pin");
        v.hover = Some(Item::Save);
        assert_eq!(says(&v), "Save");
        v.hover = Some(Item::Copy);
        assert_eq!(says(&v), "Copy");
        v.hover = Some(Item::Close);
        assert_eq!(says(&v), "Close");
    }

    #[test]
    fn a_card_of_every_kind_has_its_own_buttons_in_the_strip() {
        let names = |k: Kind| items_of(k).into_iter().map(|(i, _)| i).collect::<Vec<_>>();
        let print: Vec<Item> = if crate::ui::print::PRINTS { vec![Item::Print] } else { Vec::new() };
        let pen: Vec<Item> = if MARKS_UP { vec![Item::MarkUp] } else { Vec::new() };
        assert_eq!(names(Kind::Shot), [vec![Item::Close, Item::Save, Item::Copy], print.clone(), pen, vec![Item::Picture]].concat());
        assert_eq!(names(Kind::Pdf), [vec![Item::Close, Item::Folder], print, vec![Item::Picture]].concat());
        assert_eq!(names(Kind::Film), vec![Item::Close, Item::Folder, Item::Trim, Item::Picture]);
        // (the card of a screenshot is as it was)
        assert_eq!(items(), items_of(Kind::Shot));
        for kind in [Kind::Shot, Kind::Pdf, Kind::Film] {
            let its = items_of(kind);
            let buttons: Vec<[f32; 4]> = its.iter().filter(|(i, _)| *i != Item::Picture).map(|(_, r)| *r).collect();
            for (a, ra) in buttons.iter().enumerate() {
                assert!(ra[0] >= 0.0 && ra[0] + ra[2] <= W && ra[1] >= PIC_H && ra[1] + ra[3] <= H, "{ra:?}");
                for rb in buttons.iter().skip(a + 1) {
                    assert!(ra[0] + ra[2] <= rb[0] || rb[0] + rb[2] <= ra[0], "{ra:?} {rb:?}");
                }
            }
            for (item, r) in its {
                assert_eq!(item_at_of(kind, r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), Some(item));
            }
        }
        assert_eq!(hold_ms(Kind::Shot), HOLD_MS);
        assert!(hold_ms(Kind::Film) > HOLD_MS);
    }

    #[test]
    fn a_card_swiped_to_the_right_goes_and_the_picture_still_drags_any_other_way() {
        // (a small move is still a click)
        assert_eq!(gesture(3.0, 2.0, true), None);
        // to the right, from the picture or the strip: a swipe
        assert_eq!(gesture(20.0, 5.0, true), Some(Gesture::Swipe));
        assert_eq!(gesture(20.0, -12.0, false), Some(Gesture::Swipe));
        // any other way from the picture: the file is dragged out, as before
        let other = if DRAGS { Gesture::Drag } else { Gesture::Nothing };
        assert_eq!(gesture(-20.0, 0.0, true), Some(other));
        assert_eq!(gesture(5.0, -20.0, true), Some(other));
        assert_eq!(gesture(-20.0, 3.0, false), Some(Gesture::Nothing));
        // let go far enough, or short but fast: gone; short and slow: back
        assert!(swipe_away(SWIPE_GONE, 0.0));
        assert!(swipe_away(20.0, 1.0));
        assert!(!swipe_away(20.0, 0.1));
        assert!(!swipe_away(8.0, 2.0));
        // it fades as it goes, and is see-through once off the screen
        assert_eq!(swipe_alpha(0.0), 1.0);
        assert_eq!(swipe_alpha(-10.0), 1.0);
        assert!(swipe_alpha(60.0) < 1.0 && swipe_alpha(60.0) > 0.5);
        assert_eq!(swipe_alpha(W + EDGE + M), 0.0);
        // let go, it slides off the screen or back into place, and is then done
        assert_eq!(settle_at(40.0, true, 0), Some(40.0));
        let mid = settle_at(40.0, true, SETTLE_MS / 2).unwrap();
        assert!(mid > 40.0 && mid < W + EDGE + M);
        let back = settle_at(40.0, false, SETTLE_MS / 2).unwrap();
        assert!(back < 40.0 && back > 0.0);
        assert_eq!(settle_at(40.0, false, SETTLE_MS), None);
        // (and it stays a short while: a few seconds, a recording's a little longer)
        assert!(HOLD_MS <= 3000 && FILM_HOLD_MS <= 5000);
    }

    #[test]
    fn a_recordings_card_says_trim_and_a_long_label_is_cut_before_the_buttons() {
        let mut v = View { label: "Recording saved".into(), hover: Some(Item::Picture) };
        assert_eq!(says_of(&v, Kind::Film), "Click to trim");
        assert!(says_of(&v, Kind::Pdf).starts_with("Click to pin"));
        v.hover = Some(Item::Trim);
        assert_eq!(says_of(&v, Kind::Film), "Trim");
        v.hover = Some(Item::Folder);
        assert_eq!(says_of(&v, Kind::Film), "Show in folder");
        // (drawn for every kind and every part under the pointer)
        let img = Image { w: 300, h: 200, px: [40u8, 90, 200, 255].repeat(300 * 200) };
        let s = 1.0;
        let pic = small(&img, s).unwrap();
        let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        for kind in [Kind::Shot, Kind::Pdf, Kind::Film] {
            for hover in [None, Some(Item::Picture), Some(Item::Trim), Some(Item::Folder), Some(Item::Close)] {
                let v = View { label: "The trimmed recording could not be saved at all".into(), hover };
                draw_of(&mut buf, lw, lh, s, &v, kind, None, &pic);
                let at = |x: f32, y: f32| ((((M + y) * s) as i32 * lw + ((M + x) * s) as i32) * 4 + 3) as usize;
                assert!(buf[at(W / 2.0, PIC_H / 2.0)] > 200);
                assert_eq!(buf[3], 0);
            }
        }
    }

    /// Every hint of the card stands whole beside its buttons, and what went wrong is written
    /// in full on a line of its own over the foot of the picture (both ended in "…").
    #[test]
    fn nothing_on_the_card_is_cut_off() {
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let wide = |t: &str| text::measure(t, Font::Body, s).0 as f32 / s;
            for kind in [Kind::Shot, Kind::Pdf, Kind::Film] {
                let room = items_of(kind).iter().filter(|(i, _)| *i != Item::Picture).map(|(_, r)| r[0]).fold(W, f32::min) - 14.0 - 6.0;
                for (item, _) in items_of(kind) {
                    let v = View { label: String::new(), hover: Some(item) };
                    assert!(wide(says_of(&v, kind)) <= room, "{:?} {:?} at {s}: {}", kind, item, says_of(&v, kind));
                }
            }
            // the failures: whole in the band above the buttons
            for label in ["Could not copy", "Could not save"] {
                assert!(wide(label) <= W - 2.0 * INSET - 16.0, "{label} at {s}");
            }
        }
        // the band is drawn: the foot of the picture is covered there for a failure only
        let img = Image { w: 300, h: 200, px: [40u8, 90, 200, 255].repeat(300 * 200) };
        let pic = small(&img, 1.0).unwrap();
        let (lw, lh) = ((W + 2.0 * M).round() as i32, (H + 2.0 * M).round() as i32);
        let at = |x: f32, y: f32| (((M + y) as i32 * lw + (M + x) as i32) * 4) as usize;
        let mut done = vec![0u8; (lw * lh * 4) as usize];
        draw_of(&mut done, lw, lh, 1.0, &View { label: "Saved".into(), hover: None }, Kind::Shot, None, &pic);
        let mut failed_ = vec![0u8; (lw * lh * 4) as usize];
        draw_of(&mut failed_, lw, lh, 1.0, &View { label: "Could not save".into(), hover: None }, Kind::Shot, None, &pic);
        let spot = at(W - INSET - 6.0, PIC_H - INSET - 6.0);
        assert_ne!(done[spot..spot + 3], failed_[spot..spot + 3], "the band lies over the picture's foot");
        let above = at(W / 2.0, PIC_H / 2.0);
        assert_eq!(done[above..above + 3], failed_[above..above + 3], "and nowhere else");
    }

    #[test]
    fn a_failure_is_told_from_what_was_done() {
        assert!(failed("Could not copy"));
        assert!(failed("Could not save"));
        assert!(!failed("Copied"));
        assert!(!failed("Saved"));
    }

    #[test]
    fn the_picture_itself_is_on_the_card() {
        // (a picture of one loud colour: that colour is in the middle of the card)
        let img = Image { w: 300, h: 200, px: [10u8, 220, 30, 255].repeat(300 * 200) };
        let s = 1.0;
        let pic = small(&img, s).unwrap();
        let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        draw(&mut buf, lw, lh, s, &View { label: "Copied".into(), hover: None }, None, &pic);
        let i = ((((M + PIC_H / 2.0) * s) as i32 * lw + ((M + W / 2.0) * s) as i32) * 4) as usize;
        assert!(buf[i] < 40 && buf[i + 1] > 180 && buf[i + 2] < 60, "{:?}", &buf[i..i + 4]);
    }

    #[test]
    fn a_tall_page_shows_its_top_across_the_card() {
        // (a scrolling capture of 1200 x 6000: as wide as the card's picture allows, and as
        // tall as its part of the card, not a thin strip of the whole page)
        let s = 1.0;
        let (w, h) = shown_size(1200, 6000, s);
        assert_eq!(w as f32, ((W - 2.0 * INSET) * s).round());
        assert_eq!(h as f32, ((PIC_H - 2.0 * INSET) * s).floor());
        // (an ordinary picture is drawn whole, as before)
        assert_eq!(shown_size(300, 200, s), fit(300, 200, s));
    }

    #[test]
    fn the_card_is_drawn_whole_for_any_picture() {
        for (w, h) in [(300u32, 200u32), (20, 600), (900, 10), (1, 1)] {
            let img = Image { w, h, px: [40u8, 90, 200, 0].repeat((w * h) as usize) };
            for s in [1.0f32, 1.5] {
                let pic = small(&img, s).expect("a small picture");
                assert_eq!((pic.width(), pic.height()), shown_size(w, h, s));
                let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
                let mut buf = vec![0u8; (lw * lh * 4) as usize];
                for hover in [None, Some(Item::Picture), Some(Item::Copy), Some(Item::Save), Some(Item::Close)] {
                    draw(&mut buf, lw, lh, s, &View { label: "Copied".into(), hover }, None, &pic);
                    // (something is there, in the middle of the picture's part and in the strip)
                    let at = |x: f32, y: f32| ((((M + y) * s) as i32 * lw + ((M + x) * s) as i32) * 4 + 3) as usize;
                    assert!(buf[at(W / 2.0, PIC_H / 2.0)] > 200);
                    assert!(buf[at(W / 2.0, PIC_H + BAR_H / 2.0)] > 100);
                    // (and the far corner of the room for the shadow is clear)
                    assert_eq!(buf[3], 0);
                }
            }
        }
    }

    #[test]
    fn the_card_of_a_screenshot_has_mark_up_and_no_other_card_has() {
        let has = |k: Kind| items_of(k).iter().any(|(i, _)| *i == Item::MarkUp);
        assert_eq!(has(Kind::Shot), MARKS_UP);
        assert!(!has(Kind::Pdf) && !has(Kind::Film));
        // (it is the history's gate: on where a picture can be marked up again)
        assert_eq!(MARKS_UP, crate::ui::history::MARK_UP);
        let v = View { label: "Copied".into(), hover: Some(Item::MarkUp) };
        assert_eq!(says(&v), "Mark up");
        let Some((_, r)) = items().into_iter().find(|(i, _)| *i == Item::MarkUp) else { return };
        // hit all over its tile and nowhere else; left of the other buttons, in the strip
        for (x, y) in [(r[0] + 0.5, r[1] + 0.5), (r[0] + r[2] - 0.5, r[1] + r[3] - 0.5), (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)] {
            assert_eq!(item_at(x, y), Some(Item::MarkUp));
            assert_eq!(item_at_of(Kind::Pdf, x, y).filter(|i| *i == Item::MarkUp), None);
            assert_eq!(item_at_of(Kind::Film, x, y).filter(|i| *i == Item::MarkUp), None);
        }
        assert_eq!(item_at(r[0] - 1.0, r[1] + 1.0), None);
        for (item, o) in items() {
            assert!(item == Item::MarkUp || item == Item::Picture || o[0] >= r[0] + r[2], "{item:?}");
        }
        // the card stays balanced: the label's room is what it was beside four buttons
        assert!(r[0] >= 108.0, "{r:?}");
        // and it is drawn: its pen, and its tile under the pointer
        let img = Image { w: 300, h: 200, px: [40u8, 90, 200, 255].repeat(300 * 200) };
        let pic = small(&img, 1.0).unwrap();
        let (lw, lh) = ((W + 2.0 * M).round() as i32, (H + 2.0 * M).round() as i32);
        let render = |hover| {
            let mut buf = vec![0u8; (lw * lh * 4) as usize];
            draw_of(&mut buf, lw, lh, 1.0, &View { label: "Copied".into(), hover }, Kind::Shot, None, &pic);
            let mut tile = Vec::new();
            for y in r[1] as i32..(r[1] + r[3]) as i32 {
                let i = (((M as i32 + y) * lw + M as i32 + r[0] as i32) * 4) as usize;
                tile.extend_from_slice(&buf[i..i + r[2] as usize * 4]);
            }
            tile
        };
        let (plain, hot, other) = (render(None), render(Some(Item::MarkUp)), render(Some(Item::Copy)));
        assert_ne!(plain, hot);
        // (another button under the pointer changes the words left of it, not this tile)
        assert_eq!(plain, other);
        let mut pdf = vec![0u8; (lw * lh * 4) as usize];
        draw_of(&mut pdf, lw, lh, 1.0, &View { label: String::new(), hover: None }, Kind::Pdf, None, &pic);
        let mut shot = vec![0u8; (lw * lh * 4) as usize];
        draw_of(&mut shot, lw, lh, 1.0, &View { label: String::new(), hover: None }, Kind::Shot, None, &pic);
        let i = (((M + r[1] + r[3] / 2.0) as i32 * lw) * 4) as usize + ((M + r[0]) as usize) * 4;
        assert_ne!(pdf[i..i + r[2] as usize * 4], shot[i..i + r[2] as usize * 4], "a pen on the screenshot's card only");
    }

    /// The place of a picture on a card whose window stands at (x, y).
    fn lands(img: (u32, u32), s: f32, x: f32, y: f32) -> [f32; 4] {
        let (w, h) = fit(img.0, img.1, s);
        let (sx, sy) = slot(w, h, s);
        [x + sx as f32, y + sy as f32, w as f32, h as f32]
    }

    #[test]
    fn the_picture_flies_from_where_it_was_taken_into_its_place_on_the_card() {
        // (also from a screen to the left of and above the main one, at another scale)
        for (area, s, card) in [([300.0f32, 200.0, 1200.0, 800.0], 1.0f32, (1500.0f32, 700.0f32)), ([-2400.0, -900.0, 640.0, 480.0], 2.0, (3000.0, 1600.0)), ([10.0, 10.0, 90.0, 300.0], 1.5, (2000.0, 900.0))] {
            let img = (area[2] as u32, area[3] as u32);
            let to = lands(img, s, card.0, card.1);
            let f = flight(Some(area), img, to, false).expect("a flight");
            // it starts exactly on the area, at the picture's real size
            assert_eq!(f.from, area);
            assert_eq!(f.at(0.0), area);
            assert_eq!(f.at(-5.0), area);
            // and ends exactly on its place on the card, and stays there
            assert_eq!(f.at(FLY_MS as f32), to);
            assert_eq!(f.at(FLY_MS as f32 + 80.0), to);
            let near = f.at(FLY_MS as f32 - 0.01);
            for i in 0..4 {
                assert!((near[i] - to[i]).abs() < 0.5, "{near:?} {to:?}");
            }
            // on the way: its shape is kept, it only ever gets nearer, and it is never larger
            // than it was nor much smaller than it lands (the settle is tiny)
            let (shape_a, shape_b) = (area[2] / area[3], to[2] / to[3]);
            let far = |r: [f32; 4]| ((r[0] + r[2] / 2.0 - to[0] - to[2] / 2.0).powi(2) + (r[1] + r[3] / 2.0 - to[1] - to[3] / 2.0).powi(2)).sqrt();
            let mut last = far(area) + 0.01;
            for e in 1..FLY_MS as i32 {
                let r = f.at(e as f32);
                let shape = r[2] / r[3];
                assert!(shape >= shape_a.min(shape_b) * 0.999 && shape <= shape_a.max(shape_b) * 1.001, "{shape} at {e}");
                assert!(far(r) <= last, "at {e}");
                last = far(r);
                assert!(r[2] <= area[2] * 1.0001 && r[2] >= to[2] * 0.95, "{r:?} at {e}");
            }
            assert!(last < 1.0);
        }
        // the timing: a short flight, the card grown in around the picture right after
        assert!((300..=380).contains(&FLY_MS) && (350..=450).contains(&ENTER_MS) && GROW_AT < FLY_MS);
        assert_eq!((glide(0.0), glide(1.0), settle(0.0), settle(1.0)), (0.0, 1.0, 0.0, 1.0));
        // (it starts from rest and comes in slowly; the size goes a breath past and back)
        assert!(glide(0.05) < 0.05 && glide(0.5) > 0.6 && glide(0.9) > 0.99);
        let most = (0..=100).map(|i| settle(i as f32 / 100.0)).fold(0.0, f32::max);
        assert!(most > 1.0 && most < 1.03, "{most}");
        // the shadow grows as the picture lifts off, and goes as the card grows in
        assert_eq!(fly_shadow(0.0), 0.0);
        assert!(fly_shadow(60.0) > 0.5 && fly_shadow(200.0) == 1.0);
        assert!(fly_shadow(GROW_AT as f32 + GROW_MS as f32 / 2.0) < 0.5);
        assert_eq!(fly_shadow(ENTER_MS as f32), 0.0);
        assert_eq!((grown(0.0), grown(GROW_AT as f32), grown(ENTER_MS as f32)), (0.0, 0.0, 1.0));
        // the flying picture stays whole until it has landed and the card under it is whole
        assert_eq!((fly_alpha(0.0), fly_alpha(FLY_MS as f32), fly_alpha(ENTER_MS as f32)), (1.0, 1.0, 0.0));
        assert!(grown(FLY_MS as f32) > 0.5);
    }

    #[test]
    fn there_is_no_flight_with_less_motion_or_without_an_area() {
        let (area, img) = ([300.0f32, 200.0, 1200.0, 800.0], (1200u32, 800u32));
        let to = lands(img, 1.0, 1500.0, 700.0);
        assert!(flight(Some(area), img, to, false).is_some());
        // less motion: the card only fades in
        assert_eq!(flight(Some(area), img, to, true), None);
        // where it was taken is not known
        assert_eq!(flight(None, img, to, false), None);
        assert_eq!(flight(Some([0.0, 0.0, 0.0, 0.0]), img, to, false), None);
        // a tall page shows its top on the card, not the whole picture: nothing to fly
        let page = (1200u32, 6000u32);
        let (w, h) = shown_size(page.0, page.1, 1.0);
        assert_eq!(flight(Some([0.0, 0.0, 1200.0, 900.0]), page, [1500.0, 700.0, w as f32, h as f32], false), None);
        // an area that is not the picture's shape (a recording's first frame, a picture laid
        // on the screen): the picture in its own shape, as large as the area holds, in its middle
        let f = flight(Some([100.0, 100.0, 1000.0, 1000.0]), (800, 400), lands((800, 400), 1.0, 1500.0, 700.0), false).unwrap();
        assert_eq!(f.from, [100.0, 350.0, 1000.0, 500.0]);
        // a whole large screen: fewer pixels than the limit, same shape, same middle
        let f = flight(Some([0.0, 0.0, 3840.0, 2160.0]), (3840, 2160), lands((3840, 2160), 2.0, 3200.0, 1700.0), false).unwrap();
        assert!(f.from[2] * f.from[3] <= FLY_MAX_PX * 1.001 && f.from[2] > 2000.0);
        assert!((f.from[2] / f.from[3] - 16.0 / 9.0).abs() < 0.001);
        assert!((f.from[0] + f.from[2] / 2.0 - 1920.0).abs() < 0.01 && (f.from[1] + f.from[3] / 2.0 - 1080.0).abs() < 0.01);
    }

    #[test]
    fn the_flying_picture_lands_on_the_very_pixels_the_card_shows() {
        // a picture of one loud colour with a line of another along its top and left
        let (w, h) = (600u32, 400u32);
        let mut px = [10u8, 220, 30, 255].repeat((w * h) as usize);
        for i in 0..w as usize {
            px[i * 4..i * 4 + 4].copy_from_slice(&[250, 20, 20, 255]);
        }
        let img = Image { w, h, px };
        for s in [1.0f32, 1.5, 2.0] {
            let pic = small(&img, s).unwrap();
            let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
            let mut card = vec![0u8; (lw * lh * 4) as usize];
            draw_of(&mut card, lw, lh, s, &View { label: "Copied".into(), hover: None }, Kind::Shot, None, &pic);
            // the slot is where the card has the picture
            let (sx, sy) = slot(pic.width(), pic.height(), s);
            let (pw, ph) = (pic.width() as i32, pic.height() as i32);
            // (but for its outermost pixels, which the thin line around it touches: the flying
            // picture fades away over them, `fly_alpha`)
            for (x, y) in [(pw / 2, 1), (pw - 2, ph / 2), (1, ph / 2), (pw / 2, ph - 2), (1, 1), (pw - 2, ph - 2), (pw / 2, ph / 2)] {
                let (i, j) = ((((sy + y) * lw + sx + x) * 4) as usize, ((y * pw + x) * 4) as usize);
                assert_eq!(card[i..i + 4], pic.data()[j..j + 4], "at {x}, {y}, scale {s}");
            }
            // the landed frame of the flight is that picture, pixel for pixel, in a window of
            // its own with a shadow around and clear corners
            let m = (FLY_M * s).ceil() as i32;
            let (bw, win) = (pw + 2 * m + 40, (pw + 2 * m, ph + 2 * m));
            let mut buf = vec![7u8; (bw * (win.1 + 3) * 4) as usize];
            paint(&mut buf, bw, win, [m, m, pw, ph], &pic, 1.0, s);
            for y in 0..ph {
                let i = (((m + y) * bw + m) * 4) as usize;
                assert_eq!(buf[i..i + pw as usize * 4], pic.data()[(y * pw * 4) as usize..((y + 1) * pw * 4) as usize]);
            }
            let a = |x: i32, y: i32| buf[((y * bw + x) * 4 + 3) as usize];
            assert_eq!(a(0, 0), 0);
            assert!(a(m - 1, m + ph / 2) > 30 && a(m + pw, m + ph / 2) > 30 && a(m + pw / 2, m + ph) > 30);
            assert!(a(m + pw / 2, m + ph + 2) >= a(m + pw / 2, m - 3), "the shadow lies lower");
            assert!(a(2, m + ph / 2) < a(m - 2, m + ph / 2));
            // (nothing outside its part of the buffer is touched)
            assert_eq!(buf[((win.0 + 1) * 4) as usize], 7);
            assert_eq!(buf[((win.1 * bw) * 4) as usize], 7);
            // no shadow: only the picture
            paint(&mut buf, bw, win, [m, m, pw, ph], &pic, 0.0, s);
            assert_eq!(a_of(&buf, bw, m - 1, m + ph / 2), 0);
        }
    }

    fn a_of(buf: &[u8], bw: i32, x: i32, y: i32) -> u8 {
        buf[((y * bw + x) * 4 + 3) as usize]
    }

    #[test]
    fn the_flying_picture_is_drawn_at_any_size_on_the_way() {
        // left half one colour, right half another: so it stays at every size, from the
        // level kept nearest above it
        let (w, h) = (1600u32, 1000u32);
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..h {
            for x in 0..w {
                px.extend_from_slice(if x < w / 2 { &[200u8, 40, 40, 255] } else { &[40u8, 40, 200, 255] });
            }
        }
        let full = crate::ui::pin::prepare(&Image { w, h, px }).unwrap();
        let sprite = Sprite::new(full, 220, false);
        assert_eq!(sprite.levels.iter().map(|l| l.width()).collect::<Vec<_>>(), vec![1600, 800, 400]);
        let (m, bw) = (30, 1700);
        let mut buf = vec![0u8; (bw * 1100 * 4) as usize];
        for (pw, ph) in [(1600, 1000), (1337, 836), (800, 500), (611, 382), (221, 138)] {
            sprite.draw(&mut buf, bw, (pw + 2 * m, ph + 2 * m), [m, m, pw, ph], 0.5, 1.0);
            let at = |x: i32, y: i32| {
                let i = ((y * bw + x) * 4) as usize;
                [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
            };
            assert_eq!(at(m + pw / 4, m + ph / 2), [200, 40, 40, 255], "{pw} x {ph}");
            assert_eq!(at(m + pw * 3 / 4, m + ph / 2), [40, 40, 200, 255]);
            assert_eq!(at(m, m), [200, 40, 40, 255]);
            assert_eq!(at(m + pw - 1, m + ph - 1), [40, 40, 200, 255]);
            // around it only shadow: black, see-through
            let side = at(m - 2, m + ph / 2);
            assert!(side[..3] == [0, 0, 0] && side[3] > 0 && side[3] < 120, "{side:?}");
            assert_eq!(at(0, 0)[3], 0);
        }
        // a freeform picture flies without a (rectangular) shadow
        let clear = Sprite::new(crate::ui::pin::prepare(&Image { w: 400, h: 300, px: [9u8, 9, 9, 255].repeat(400 * 300) }).unwrap(), 200, true);
        clear.draw(&mut buf, bw, (400 + 2 * m, 300 + 2 * m), [m, m, 400, 300], 1.0, 1.0);
        assert_eq!(a_of(&buf, bw, m - 2, m + 150), 0);
        assert_eq!(a_of(&buf, bw, m + 200, m + 150), 255);
    }

    #[test]
    fn the_card_grows_in_around_the_picture() {
        let (lw, lh) = (300, 240);
        let pic = [80.0f32, 60.0, 120.0, 70.0];
        let feather = 12.0;
        // nothing grown: only the picture's place; all grown: the whole window, untouched
        assert_eq!(reveal(0.0, lw, lh, pic, feather), [80.0, 60.0, 200.0, 130.0]);
        assert_eq!(reveal(1.0, lw, lh, pic, feather), [-12.0, -12.0, 312.0, 252.0]);
        let drawn = vec![200u8; (lw * lh * 4) as usize];
        let mut all = drawn.clone();
        mask(&mut all, lw, lh, reveal(1.0, lw, lh, pic, feather), feather);
        assert_eq!(all, drawn);
        let at = |b: &[u8], x: i32, y: i32| b[((y * lw + x) * 4 + 3) as usize];
        let mut last = 0usize;
        for k in [0.0f32, 0.3, 0.6, 0.9, 1.0] {
            let mut b = drawn.clone();
            mask(&mut b, lw, lh, reveal(k, lw, lh, pic, feather), feather);
            // the picture's middle always shows; more of the card with every step
            assert_eq!(at(&b, 140, 95), 200);
            let showing = b.chunks_exact(4).filter(|p| p[3] > 0).count();
            assert!(showing > last || (k > 0.6 && showing == last), "{k}");
            last = showing;
            if k == 0.0 {
                assert_eq!(at(&b, 10, 10), 0);
                assert_eq!(at(&b, 290, 230), 0);
                assert_eq!(at(&b, 70, 95), 0);
            }
            // (its edge is soft)
            if k == 0.3 {
                let r = reveal(k, lw, lh, pic, feather);
                let edge = at(&b, r[0] as i32 + 3, 95);
                assert!(edge > 0 && edge < 200, "{edge}");
            }
        }
    }
}
