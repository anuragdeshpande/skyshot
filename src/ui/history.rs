//! The clipboard history window as a picture: the pinned entries, then the last things copied,
//! newest first, with where each came from and how long ago. A click pastes an entry where the
//! user was typing; a right click only copies it. The window can be pinned (it then stays open
//! above everything), and so can entries. The same on every system, in the look of the Devices
//! window; the window itself is each system's own (src/mac/history.rs, src/win/history.rs).
//! What it shows comes from src/history.rs.

use crate::draw::*;
use crate::glass;
use crate::history::{age, Entry};
use crate::text::{self, Font};
use tiny_skia::{FillRule, PathBuilder, Pixmap, PixmapMut, PixmapPaint, Transform};

thread_local! {
    /// Thumbnails already read from disk, by picture.
    static THUMBS: std::cell::RefCell<std::collections::HashMap<String, Option<Pixmap>>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

thread_local! {
    /// The part of the window that does not change while it is open (its shadow, the glass,
    /// the footer strip, the feather, the card), drawn once: what it was drawn for, and the
    /// pixels. Scrolling then only draws the rows over a copy of it.
    static CHROME: std::cell::RefCell<Option<((i32, i32, u32, u8, u64), Vec<u8>)>> = const { std::cell::RefCell::new(None) };
}

/// What the unchanging part depends on: the size, the scaling, the theme and what is behind
/// the window (a quick sum of its blurred picture).
fn chrome_key(lw: i32, lh: i32, s: f32, bd: Option<&Pixmap>) -> (i32, i32, u32, u8, u64) {
    let behind = bd.map(|b| b.data().iter().step_by(61).fold(b.data().len() as u64, |a, &x| a.wrapping_mul(31).wrapping_add(x as u64))).unwrap_or(0);
    (lw, lh, s.to_bits(), theme(), behind)
}

/// What moves in the list: the highlight that follows the mouse (and the arrow keys) from
/// row to row (where it is, how much it shows), and since when the window is open (its rows
/// arrive one after the other).
struct Motion {
    y: crate::ui::anim::Glide,
    on: crate::ui::anim::Glide,
    opened: std::time::Instant,
}

thread_local! {
    static MOTION: std::cell::RefCell<Option<Motion>> = const { std::cell::RefCell::new(None) };
}

/// How long the rows take to arrive, the last of them included.
const ARRIVE: f32 = 0.45;

/// The window was just opened: it calls this, and then draws again for as long as
/// `animating` says so. Without the call nothing in the list moves.
pub fn opened() {
    use crate::ui::anim::Glide;
    MOTION.with(|m| *m.borrow_mut() = Some(Motion { y: Glide::at(0.0), on: Glide::at(0.0), opened: crate::ui::anim::now() }));
}

/// The window was closed.
pub fn closed() {
    MOTION.with(|m| *m.borrow_mut() = None);
}

/// True while something in the list is moving: its window draws it again for every frame.
pub fn animating() -> bool {
    !crate::ui::anim::reduced() && MOTION.with(|m| m.borrow().as_ref().map(|m| m.y.busy() || m.on.busy() || crate::ui::anim::since(m.opened).as_secs_f32() < ARRIVE).unwrap_or(false))
}

/// A picture entry's thumbnail, ready to draw (read once, then kept).
fn thumb(e: &Entry) -> Option<Pixmap> {
    THUMBS.with(|t| {
        let mut t = t.borrow_mut();
        if t.len() > 64 {
            t.clear();
        }
        t.entry(e.image.clone())
            .or_insert_with(|| crate::history::thumb(e).and_then(|(w, h, px)| Pixmap::from_vec(px, tiny_skia::IntSize::from_wh(w, h)?)))
            .clone()
    })
}

// Design units (multiplied by the display scaling).
pub const W: f32 = 420.0;
pub const H: f32 = 522.0;
/// Room around the window for its shadow.
pub const M: f32 = 24.0;
const P: f32 = 20.0;
const CARD_Y: f32 = 128.0;
/// The part at the top by which the window is moved (the × excepted).
pub const HEAD: f32 = 84.0;
/// The row of pills that choose what the list shows: Text, Pictures.
const PILLS_Y: f32 = 88.0;
const PILL_H: f32 = 28.0;
pub const ROW_H: f32 = 40.0;
/// How many entries show at once; the wheel and the arrow keys move through the rest.
pub const ROWS: usize = 8;
const CARD_H: f32 = ROWS as f32 * ROW_H + 8.0;
const FOOT_H: f32 = 56.0;

/// Whether this system's window can be pinned, pins entries and pastes on a click (both do:
/// src/win/history.rs, src/mac/history.rs).
pub const PINS: bool = true;

/// Whether this system opens a picture of the history in the capture overlay to mark it up
/// again (ui/laid.rs; src/win/overlay.rs `open_picture`). Where it does not yet, the rows have
/// no "Mark up" and a right click on a picture copies it, as on a text.
pub const MARK_UP: bool = cfg!(windows);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    /// "Mark up", beside the pin of a picture (by its place in the whole list): opens the
    /// picture in the capture overlay, to draw on it again.
    RowEdit(usize),
    /// The pin at the top right: keeps the window open, above everything.
    Pin,
    /// The pin at the right of an entry (by its place in the whole list): keeps the entry.
    RowPin(usize),
    /// An entry, by its place in the whole list.
    Row(usize),
    /// "Clear all".
    Clear,
    /// The × at the top right.
    Close,
    /// A pill at the top: the list shows copied text (false) or screenshots (true).
    Show(bool),
}

/// The pills at the top, as (picture, label, [x, y, w, h]).
fn pills() -> [(bool, &'static str, [f32; 4]); 2] {
    // (room for the label and its count, up to three digits)
    let (tw, pw) = (100.0, 124.0);
    [(false, "Text", [P, PILLS_Y, tw, PILL_H]), (true, "Pictures", [P + tw + 8.0, PILLS_Y, pw, PILL_H])]
}

/// The pill shows its kind now.
pub fn showing(picture: bool) -> bool {
    let c = crate::config::get();
    if picture { c.history_pictures } else { c.history_text }
}

/// The entries the list shows: those of the kinds whose pill is on, newest first.
pub fn shown() -> Vec<Entry> {
    crate::history::entries().into_iter().filter(|e| showing(e.is_image())).collect()
}

/// A click on a pill: it turns its kind on or off; the last one on stays on (with only one
/// on, the list would otherwise show nothing).
pub fn toggle_show(picture: bool) {
    let other = showing(!picture);
    if showing(picture) && !other {
        return;
    }
    crate::config::update(|c| {
        if picture {
            c.history_pictures = !c.history_pictures;
        } else {
            c.history_text = !c.history_text;
        }
    });
}

/// The pills count the entries the view holds, not the history kept on this computer.
static COUNT_SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// For a render of made-up entries (`--selftest-history`): the pills count those rows. They
/// used to read the real history, so a picture of five made-up rows said "Text 0" over them.
/// The window itself never calls this.
#[allow(dead_code)]
pub fn count_shown() {
    COUNT_SHOWN.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// What the window shows at this moment.
#[derive(Clone)]
pub struct View {
    pub entries: Vec<Entry>,
    /// The first entry that shows.
    pub scroll: usize,
    /// The entry the arrow keys are on.
    pub selected: usize,
    pub hover: Option<Item>,
    /// What this computer is called in the list ("This Mac", "This PC").
    pub this: &'static str,
    /// The window is pinned: it stays open, above everything.
    pub pinned: bool,
    /// Something was just done with an entry: which one, how far the sign of it has faded
    /// (0 to 1), and what.
    pub flash: Option<(usize, f32, Did)>,
}

/// What was just done with an entry; its row says so for a moment.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Did {
    Copied,
    Pasted,
    Pinned,
    Unpinned,
}

impl Did {
    pub fn word(self) -> &'static str {
        match self {
            Did::Copied => "Copied",
            Did::Pasted => "Pasted",
            Did::Pinned => "Pinned",
            Did::Unpinned => "Unpinned",
        }
    }
}

/// How wide the part of a row is that belongs to its pin (the whole height of the row: a
/// target that is easy to hit).
pub const PIN_W: f32 = 38.0;
/// How wide the part of a picture's row is that belongs to "Mark up", left of its pin: a
/// small pill with a pen and the words (`EDIT_WORD`), on every picture's row, so that it is
/// seen without pointing at the row. (It was a pen alone, and only on the row pointed at.)
pub const EDIT_W: f32 = 78.0;
pub const EDIT_WORD: &str = "Mark up";
/// The pill itself, inside that part: how far in it begins, and how high it is.
const EDIT_IN: f32 = 2.0;
const EDIT_H: f32 = 24.0;

/// How much room a row has for where its entry came from and how long ago, at the right: less
/// on a picture's row, which has "Mark up" there too, so that its size still fits at the left.
fn meta_room(e: &Entry) -> f32 {
    let pin_side = if PINS { 26.0 } else { 0.0 };
    if marks_up(e) { 150.0 - pin_side - 48.0 } else { 150.0 - pin_side }
}

/// How much of a row's right end is its pin's and its "Mark up": the words of the row end
/// before it, a little clear of the pill.
fn row_side(e: &Entry) -> f32 {
    match (PINS, marks_up(e)) {
        (_, true) => (if PINS { PIN_W } else { 4.0 }) + EDIT_W + 4.0,
        (true, false) => 26.0,
        _ => 0.0,
    }
}

/// Whether the entry's row has "Mark up": a picture, where this system can open it.
pub fn marks_up(e: &Entry) -> bool {
    MARK_UP && e.is_image()
}

/// What the header says under the title.
fn hint(pictures: bool) -> &'static str {
    match (PINS, MARK_UP && pictures) {
        (true, true) => "Click pastes; right click copies, or marks up a picture",
        (true, false) => "A click pastes it; a right click only copies",
        _ => "What you copied lately; a click copies it again",
    }
}

/// Every clickable part as (item, [x, y, w, h]) in design units.
pub fn items(v: &View) -> Vec<(Item, [f32; 4])> {
    let mut out = vec![(Item::Close, [W - P - 26.0, P - 4.0, 28.0, 28.0])];
    if PINS {
        out.push((Item::Pin, [W - P - 26.0 - 32.0, P - 4.0, 28.0, 28.0]));
    }
    for (picture, _, r) in pills() {
        out.push((Item::Show(picture), r));
    }
    if v.entries.iter().any(|e| !e.pinned) {
        out.push((Item::Clear, [W - P - 124.0, H - FOOT_H + 12.0, 124.0, 32.0]));
    }
    for (k, i) in (v.scroll..v.entries.len().min(v.scroll + ROWS)).enumerate() {
        let (x, y, w) = (P + 4.0, CARD_Y + 4.0 + k as f32 * ROW_H, W - 2.0 * P - 8.0);
        // (the pin first: it lies on its row and must win the hit test)
        if PINS {
            out.push((Item::RowPin(i), [x + w - PIN_W, y, PIN_W, ROW_H]));
        }
        if marks_up(&v.entries[i]) {
            out.push((Item::RowEdit(i), [x + w - if PINS { PIN_W } else { 4.0 } - EDIT_W, y, EDIT_W, ROW_H]));
        }
        out.push((Item::Row(i), [x, y, w, ROW_H]));
    }
    out
}

/// The first line of the text, with its runs of spaces made one, and a mark when there is more.
fn first_line(t: &str) -> String {
    let mut lines = t.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or_default();
    if lines.next().is_some() {
        first + " …"
    } else {
        first
    }
}

/// The part of the window that does not change while it is open (see `CHROME`).
fn draw_chrome(buf: &mut [u8], lw: i32, lh: i32, s: f32, bd: Option<&Pixmap>) {
    let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
    let o = M * s;
    let u = |x: f32| o + x * s;
        let bottom = u(H).round();
        glass::panel(&mut pm, bd, o, o, W * s, bottom - o, 14.0 * s, s, 132);

        // The footer: a darker strip that follows the window's bottom corners.
        let y_foot = H - FOOT_H;
        {
            let (x0, y0, x1, y1, r) = (u(0.0) + 1.0, u(y_foot).round(), u(W) - 1.0, bottom - 1.0, 13.0 * s);
            let k = r * 0.5523;
            let mut pb = PathBuilder::new();
            pb.move_to(x0, y0);
            pb.line_to(x1, y0);
            pb.line_to(x1, y1 - r);
            pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
            pb.line_to(x0 + r, y1);
            pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
            pb.close();
            if let Some(p) = pb.finish() {
                pm.fill_path(&p, &paint(0x000000, la(34)), FillRule::Winding, Transform::identity(), None);
            }
            fill_rect(&mut pm, u(0.0) + 1.0, u(y_foot).round(), W * s - 2.0, 1.0, layer(), la(20));
        }

        // Header: the feather, the title, what it is.
        draw_logo(&mut pm, u(P + 2.0), u(P + 2.0), 44.0 * s);
        // The card with the entries.
        let top = u(CARD_Y).round();
        let height = u(CARD_Y + CARD_H).round() - top;
        fill_rrect(&mut pm, u(P).round(), top, ((W - 2.0 * P) * s).round(), height, 10.0 * s, layer(), la(13));
        stroke_rrect(&mut pm, u(P).round(), top, ((W - 2.0 * P) * s).round(), height, 10.0 * s, 1.0, layer(), la(20));
}

/// Draws the window into a premultiplied BGRA buffer of lw x lh pixels (the window and the
/// room for its shadow). `bd` is the blurred screen behind it.
pub fn draw(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, bd: Option<&Pixmap>) {
    let key = chrome_key(lw, lh, s, bd);
    let cached = CHROME.with(|c| match c.borrow().as_ref() {
        Some((k, px)) if *k == key && px.len() == buf.len() => {
            buf.copy_from_slice(px);
            true
        }
        _ => false,
    });
    if !cached {
        buf.fill(0);
        draw_chrome(buf, lw, lh, s, bd);
        CHROME.with(|c| *c.borrow_mut() = Some((key, buf.to_vec())));
    }
    let mut labels: Vec<(String, f32, f32, Font, u32)> = Vec::new();
    let th = |f: Font| text::measure("Ag", f, s).1 as f32 / s;
    let tw = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        let o = M * s;
        let u = |x: f32| o + x * s;
        let what = hint(v.entries.iter().any(|e| e.is_image()));
        labels.push((what.into(), P + 62.0, P + 32.0, Font::Small, muted()));
        // (pointed at: the glowing tile of the rest of Skyshot, red on the close button)
        let hot = v.hover == Some(Item::Close);
        if hot {
            hover_tile(&mut pm, u(W - P - 26.0), u(P - 4.0), 28.0 * s, 28.0 * s, 7.0 * s, 1.0, true, true, s);
        }
        draw_icon(&mut pm, Icon::Close, u(W - P - 12.0), u(P + 10.0), 14.0 * s, if hot { lit_ink(true) } else { muted() });
        if PINS {
            // The window's pin: coloured while the window is pinned.
            let (x, y) = (W - P - 26.0 - 32.0, P - 4.0);
            let hot = v.hover == Some(Item::Pin);
            if hot {
                hover_tile(&mut pm, u(x), u(y), 28.0 * s, 28.0 * s, 7.0 * s, 1.0, false, true, s);
            } else if v.pinned {
                in_use_tile(&mut pm, u(x), u(y), 28.0 * s, 28.0 * s, 7.0 * s, 1.0);
            }
            draw_icon(&mut pm, Icon::Pin, u(x + 14.0), u(y + 14.0), 15.0 * s, if hot { lit_ink(false) } else if v.pinned { tool_ink() } else { muted() });
        }

        // The pills: one that is on has a blue edge and a blue tint.
        // (each pill says how many of its kind the history holds: "Text 22", "Pictures 28")
        let (texts, pictures) = crate::history::counts();
        let mut counts = [texts, pictures];
        // (a render of made-up entries counts those: `count_shown`, or `SKYSHOT_HISTORY_COUNTED`
        // in test mode)
        if COUNT_SHOWN.load(std::sync::atomic::Ordering::Relaxed) || crate::test_env("SKYSHOT_HISTORY_COUNTED").is_some() {
            let p = v.entries.iter().filter(|e| e.is_image()).count();
            counts = [v.entries.len() - p, p];
        }
        for (picture, label, [x, y, w, h]) in pills() {
            let on = showing(picture);
            let hot = v.hover == Some(Item::Show(picture));
            let fill = if on { la(1) } else { la(if hot { 22 } else { 10 }) };
            if on {
                fill_rrect(&mut pm, u(x), u(y), w * s, h * s, h / 2.0 * s, ACCENT, if hot { 70 } else { 46 });
                stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, h / 2.0 * s, 1.5 * s, ACCENT, 255);
            } else {
                fill_rrect(&mut pm, u(x), u(y), w * s, h * s, h / 2.0 * s, layer(), fill);
                stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, h / 2.0 * s, 1.0, layer(), la(30));
            }
            let icon = if picture { Icon::Area } else { Icon::Text };
            let count = counts[picture as usize].to_string();
            let (lw_, cw, iw) = (tw(label, Font::Small), tw(&count, Font::Small), 14.0);
            let x0 = x + (w - iw - 6.0 - lw_ - 6.0 - cw) / 2.0;
            draw_icon(&mut pm, icon, u(x0 + iw / 2.0), u(y + h / 2.0), iw * s, if on { ACCENT } else { muted() });
            labels.push((label.into(), x0 + iw + 6.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if on { ink() } else { muted() }));
            labels.push((count, x0 + iw + 6.0 + lw_ + 6.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if on { ACCENT } else { faint() }));
        }
        if v.entries.is_empty() {
            let mid = W / 2.0;
            draw_icon(&mut pm, Icon::Copy, u(mid), u(CARD_Y + CARD_H / 2.0 - 22.0), 22.0 * s, faint());
            let t = match (showing(false), showing(true)) {
                (true, false) => "No copied text here",
                (false, true) => "No screenshots here",
                _ => "Nothing copied yet",
            };
            labels.push((t.into(), mid - tw(t, Font::Body) / 2.0, CARD_Y + CARD_H / 2.0, Font::Body, soft()));
            let t = "Text and screenshots you copy show here";
            labels.push((t.into(), mid - tw(t, Font::Small) / 2.0, CARD_Y + CARD_H / 2.0 + 20.0, Font::Small, muted()));
        }
        // The row under the mouse (or the one the arrow keys chose): a highlight that glides
        // from row to row. And since when the window is open, while its rows still arrive.
        let rows: Vec<(Item, [f32; 4])> = items(v).into_iter().filter(|(it, _)| matches!(it, Item::Row(_))).collect();
        let lit_row = rows.iter().find(|(it, _)| match it {
            Item::Row(i) => v.hover == Some(*it) || v.hover == Some(Item::RowPin(*i)) || v.hover == Some(Item::RowEdit(*i)) || (v.hover.is_none() && v.selected == *i && !v.pinned),
            _ => false,
        });
        let target = lit_row.map(|(_, r)| r[1]);
        let (lit, since) = MOTION.with(|m| match m.borrow_mut().as_mut() {
            Some(mo) if !crate::ui::anim::reduced() => {
                match target {
                    Some(y) => {
                        if mo.on.val() <= 0.0 {
                            mo.y = crate::ui::anim::Glide::at(y);
                        }
                        mo.y.go(y, 0.11, true);
                        mo.on.go(1.0, 0.09, true);
                    }
                    None => mo.on.go(0.0, 0.12, true),
                }
                let t = crate::ui::anim::since(mo.opened).as_secs_f32();
                (Some((mo.y.val(), mo.on.val())), (t < ARRIVE).then_some(t))
            }
            _ => (target.map(|y| (y, 1.0)), None),
        });
        if let (Some((y, on)), Some((_, [x, _, w, h]))) = (lit.filter(|l| l.1 > 0.01), rows.first()) {
            hover_tile(&mut pm, u(*x), u(y + 2.0), w * s, (h - 4.0) * s, 7.0 * s, on, false, false, s);
        }
        for (item, [x, y, w, h]) in rows.iter().copied() {
            let Item::Row(i) = item else { continue };
            let e = &v.entries[i];
            let k = i - v.scroll;
            // (each row a moment after the one above it, rising into its place)
            let y = y + since.map(|t| (1.0 - crate::ui::anim::ease_out((t - k as f32 * 0.025) / 0.2)) * 8.0).unwrap_or(0.0);
            if k > 0 {
                fill_rect(&mut pm, u(P + 12.0), u(y).round(), (W - 2.0 * P - 24.0) * s, 1.0, layer(), la(14));
            }
            let on_row = v.hover == Some(item) || v.hover == Some(Item::RowPin(i)) || v.hover == Some(Item::RowEdit(i));
            // Just pasted or copied: the row lights up and says so, and both fade.
            let flash = v.flash.filter(|(row, _, _)| *row == i).map(|(_, p, did)| (1.0 - p.clamp(0.0, 1.0), did));
            if let Some((a, _)) = flash {
                fill_rrect(&mut pm, u(x), u(y + 2.0), w * s, (h - 4.0) * s, 7.0 * s, ACCENT, (70.0 * a) as u8);
            }
            // The entry's pin, at the far right, on every row: coloured on a pinned entry,
            // faint on the others, clearer under the pointer.
            // (a picture keeps room for "Mark up" beside it, so that nothing moves when the
            // row is pointed at and the pen shows)
            let side = row_side(e);
            if marks_up(e) {
                // "Mark up": a pill with the pen and the words, on every picture's row; clearer
                // on the row pointed at, and lit as any button under the pointer itself.
                let ex = x + w - if PINS { PIN_W } else { 4.0 } - EDIT_W + EDIT_IN;
                let (pw_, py) = (EDIT_W - 2.0 * EDIT_IN, y + (h - EDIT_H) / 2.0);
                let hot = v.hover == Some(Item::RowEdit(i));
                if hot {
                    hover_tile(&mut pm, u(ex), u(py), pw_ * s, EDIT_H * s, 7.0 * s, 1.0, false, true, s);
                } else {
                    fill_rrect(&mut pm, u(ex), u(py), pw_ * s, EDIT_H * s, 7.0 * s, layer(), la(if on_row { 26 } else { 14 }));
                    stroke_rrect(&mut pm, u(ex), u(py), pw_ * s, EDIT_H * s, 7.0 * s, 1.0, layer(), la(if on_row { 40 } else { 24 }));
                }
                let rgb = if hot { lit_ink(false) } else if on_row { ink() } else { muted() };
                // (the pen and the words together stand in the pill's middle, on one line)
                let ww = tw(EDIT_WORD, Font::Small);
                let x0 = ex + (pw_ - (13.0 + 4.0 + ww)) / 2.0;
                draw_icon(&mut pm, Icon::Pen, u(x0 + 6.5), u(y + h / 2.0), 13.0 * s, rgb);
                labels.push((EDIT_WORD.into(), x0 + 17.0, y + (h - th(Font::Small)) / 2.0, Font::Small, rgb));
            }
            if PINS {
                let hot = v.hover == Some(Item::RowPin(i));
                if hot {
                    hover_tile(&mut pm, u(x + w - 32.0), u(y + 6.0), 28.0 * s, (h - 12.0) * s, 6.0 * s, 1.0, false, true, s);
                }
                let rgb = if e.pinned { ACCENT } else if hot { ink() } else if on_row { soft() } else { faint() };
                draw_icon(&mut pm, Icon::Pin, u(x + w - 18.0), u(y + h / 2.0), 13.0 * s, rgb);
            }
            // Right: where it came from and how long ago (or what was just done with it);
            // left: the text, up to them.
            let (meta, meta_rgb) = match flash {
                Some((a, did)) if a > 0.25 => (did.word().to_string(), ACCENT),
                _ => (came(if e.from.is_empty() { v.this } else { e.from.as_str() }, &age(e.at), meta_room(e), s), muted()),
            };
            let meta = crate::ui::panel::fit_end(&meta, meta_room(e), Font::Small, s);
            let mw = tw(&meta, Font::Small);
            if let Some((a, _)) = flash.filter(|(a, _)| *a > 0.25) {
                draw_icon(&mut pm, Icon::Check, u(x + w - 10.0 - side - mw - 12.0), u(y + h / 2.0), 13.0 * s * (0.7 + 0.3 * a.min(1.0)), ACCENT);
            }
            let (x, w) = (x, w - side);
            labels.push((meta, x + w - 10.0 - mw, y + (h - th(Font::Small)) / 2.0, Font::Small, meta_rgb));
            let mut left = x + 10.0;
            if e.is_image() {
                // A picture: its thumbnail in a box at the left, then its size.
                let (bw, bh) = (46.0, h - 10.0);
                let (bx, by) = (left, y + 5.0);
                fill_rrect(&mut pm, u(bx), u(by), bw * s, bh * s, 4.0 * s, layer(), la(24));
                if let Some(t) = thumb(e) {
                    let k = (bw * s / t.width() as f32).min(bh * s / t.height() as f32);
                    let (tw_, th_) = (t.width() as f32 * k, t.height() as f32 * k);
                    let (tx, ty) = (u(bx) + (bw * s - tw_) / 2.0, u(by) + (bh * s - th_) / 2.0);
                    let paint = PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..PixmapPaint::default() };
                    pm.draw_pixmap(0, 0, t.as_ref(), &paint, Transform::from_scale(k, k).post_translate(tx, ty), None);
                }
                stroke_rrect(&mut pm, u(bx), u(by), bw * s, bh * s, 4.0 * s, 1.0, layer(), la(30));
                left += bw + 10.0;
            }
            let room = x + w - 10.0 - mw - 14.0 - left;
            // (a picture's size is said in full where there is room beside "Mark up", else
            // as the two numbers alone: they are never cut short)
            let what = if e.is_image() {
                let long = format!("Screenshot {} × {}", e.size.0, e.size.1);
                if tw(&long, Font::Body) <= room { long } else { format!("{} × {}", e.size.0, e.size.1) }
            } else {
                first_line(&e.text)
            };
            let line = crate::ui::panel::fit_end(&what, room, Font::Body, s);
            labels.push((line, left, y + (h - th(Font::Body)) / 2.0, Font::Body, soft()));
        }
        // A thin bar at the right when there is more than fits.
        if v.entries.len() > ROWS {
            let track = CARD_H - 16.0;
            let len = track * ROWS as f32 / v.entries.len() as f32;
            let at = track * v.scroll as f32 / v.entries.len() as f32;
            fill_rrect(&mut pm, u(W - P - 6.0), u(CARD_Y + 8.0 + at), 3.0 * s, len * s, 1.5 * s, layer(), la(60));
        }

        // The footer: how much is kept, and "Clear all".
        let y_foot = H - FOOT_H;
        let pins = v.entries.iter().filter(|e| e.pinned).count();
        let t = if pins > 0 {
            format!("{} of {} kept on this computer · {} pinned", v.entries.len() - pins, crate::history::max_items(), pins)
        } else {
            format!("{} of {} kept on this computer", v.entries.len(), crate::history::max_items())
        };
        labels.push((t, P + 4.0, y_foot + (FOOT_H - th(Font::Small)) / 2.0, Font::Small, faint()));
        for (item, [x, y, w, h]) in items(v) {
            if item != Item::Clear {
                continue;
            }
            let hot = v.hover == Some(item);
            // (a plain button: it keeps its fill and edge, and glows when pointed at)
            fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, layer(), la(18));
            stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, layer(), la(20));
            if hot {
                hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, false, true, s);
            }
            // (the pinned entries stay: the button says so when there are some)
            let t = if pins > 0 { "Clear unpinned" } else { "Clear all" };
            labels.push((t.into(), x + (w - tw(t, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if hot { lit_ink(false) } else { ink() }));
        }
    }
    let o = M * s;
    for (t, x, y, font, rgb) in labels {
        text::draw(buf, lw, lh, (o + x * s).round() as i32, (o + y * s).round() as i32, &t, font, rgb, 255, s);
    }
    // (the title is larger than any of the interface's fonts)
    text::draw_px(buf, lw, lh, (o + (P + 62.0) * s).round() as i32, (o + (P + 4.0) * s).round() as i32, "Clipboard history", 22.0 * s, ink());
}

/// Keeps the selected entry in view.
pub fn follow(v: &mut View) {
    if v.selected < v.scroll {
        v.scroll = v.selected;
    } else if v.selected >= v.scroll + ROWS {
        v.scroll = v.selected + 1 - ROWS;
    }
    v.scroll = v.scroll.min(v.entries.len().saturating_sub(ROWS));
}

/// Where an entry came from and how long ago, in `room` units: a long name of a computer is
/// cut short, and how long ago always shows whole.
fn came(from: &str, ago: &str, room: f32, s: f32) -> String {
    let tail = format!(" · {ago}");
    let tail_w = text::measure(&tail, Font::Small, s).0 as f32 / s;
    format!("{}{tail}", crate::ui::panel::fit_end(from, (room - tail_w).max(0.0), Font::Small, s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(n: usize) -> View {
        let entries = (0..n).map(|i| Entry { text: format!("entry {i}"), at: 1000 - i as u64, ..Default::default() }).collect();
        View { entries, scroll: 0, selected: 0, hover: None, this: "This PC", pinned: false, flash: None }
    }

    #[test]
    fn a_long_computer_name_never_hides_how_long_ago() {
        for s in [1.0, 1.5, 2.0] {
            for ago in ["now", "5 min", "23 h", "12 d"] {
                let m = came("Zoran's MacBook Pro of many words", ago, 112.0, s);
                assert!(m.ends_with(&format!(" · {ago}")), "{m}");
                assert!(m.contains('…'), "the name was not cut: {m}");
                assert!(text::measure(&m, Font::Small, s).0 as f32 / s <= 112.0 + 1.0, "{m} is too wide at {s}");
            }
            // (a short name stays whole)
            assert_eq!(came("This PC", "5 min", 112.0, s), "This PC · 5 min");
        }
    }

    fn at(v: &View, x: f32, y: f32) -> Option<Item> {
        items(v).into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }

    #[test]
    fn every_row_has_a_pin_that_wins_over_its_row() {
        let v = view(4);
        for i in 0..4 {
            let (_, r) = items(&v).into_iter().find(|(it, _)| *it == Item::Row(i)).expect("a row");
            // (anywhere in the pin's part of the row, top to bottom)
            for dy in [1.0, r[3] / 2.0, r[3] - 1.0] {
                assert_eq!(at(&v, r[0] + r[2] - 5.0, r[1] + dy), Some(Item::RowPin(i)));
                assert_eq!(at(&v, r[0] + r[2] - PIN_W + 1.0, r[1] + dy), Some(Item::RowPin(i)));
            }
            assert_eq!(at(&v, r[0] + r[2] - PIN_W - 2.0, r[1] + r[3] / 2.0), Some(Item::Row(i)));
            assert_eq!(at(&v, r[0] + 5.0, r[1] + r[3] / 2.0), Some(Item::Row(i)));
        }
    }

    /// A list of a text, a picture, a text, a picture.
    fn mixed() -> View {
        let mut v = view(4);
        for i in [1, 3] {
            v.entries[i].text.clear();
            v.entries[i].image = format!("made-up-{i}");
            v.entries[i].size = (1920, 1080);
        }
        v
    }

    fn rect_of(v: &View, item: Item) -> Option<[f32; 4]> {
        items(v).into_iter().find(|(it, _)| *it == item).map(|(_, r)| r)
    }

    #[test]
    fn a_picture_has_mark_up_beside_its_pin_and_a_text_has_none() {
        let v = mixed();
        for i in 0..4 {
            let edit = rect_of(&v, Item::RowEdit(i));
            assert_eq!(edit.is_some(), MARK_UP && v.entries[i].is_image(), "row {i}");
            let Some(e) = edit else { continue };
            let (row, pin) = (rect_of(&v, Item::Row(i)).unwrap(), rect_of(&v, Item::RowPin(i)).unwrap());
            // (beside the pin, touching it, the whole height of the row, wide enough to hit)
            assert_eq!(e[0] + e[2], pin[0]);
            assert_eq!((e[1], e[3]), (row[1], row[3]));
            assert!(e[2] >= 32.0);
            // (it wins over its row, the pin over neither's part)
            for dy in [1.0, e[3] / 2.0, e[3] - 1.0] {
                assert_eq!(at(&v, e[0] + 1.0, e[1] + dy), Some(Item::RowEdit(i)));
                assert_eq!(at(&v, e[0] + e[2] - 1.0, e[1] + dy), Some(Item::RowEdit(i)));
            }
            assert_eq!(at(&v, e[0] - 2.0, e[1] + 5.0), Some(Item::Row(i)));
            assert_eq!(at(&v, e[0] + e[2] + 1.0, e[1] + 5.0), Some(Item::RowPin(i)));
        }
    }

    /// The window drawn at scale `s`, and the pixels of a part of it (design units).
    fn drawn(v: &View, s: f32, part: [f32; 4]) -> Vec<u8> {
        let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        draw(&mut buf, lw, lh, s, v, None);
        let px = |d: f32| ((M + d) * s).round() as usize;
        let mut out = Vec::new();
        for y in px(part[1])..px(part[1] + part[3]) {
            out.extend_from_slice(&buf[(y * lw as usize + px(part[0])) * 4..(y * lw as usize + px(part[0] + part[2])) * 4]);
        }
        out
    }

    /// "Mark up" is one line in its pill at every scaling, beside the pin, and leaves the
    /// row's own words whole: the picture's size at the left, where from and when at the right.
    #[test]
    fn mark_up_is_a_pill_with_its_words_on_one_line_at_every_scale() {
        if !MARK_UP {
            return;
        }
        let v = mixed();
        let (e, pin, row) = (rect_of(&v, Item::RowEdit(1)).unwrap(), rect_of(&v, Item::RowPin(1)).unwrap(), rect_of(&v, Item::Row(1)).unwrap());
        assert_eq!(e[0] + e[2], pin[0], "beside the pin");
        assert!(!EDIT_WORD.contains('\n') && EDIT_WORD == "Mark up");
        for s in [1.0f32, 1.25, 1.5, 1.75, 2.0, 3.0] {
            let m = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
            // (the pen, a gap, the words, and three units free at each end of the pill)
            let need = 13.0 + 4.0 + m(EDIT_WORD, Font::Small) + 6.0;
            assert!(need <= EDIT_W - 2.0 * EDIT_IN, "at {s}: the pill needs {need} of {}", EDIT_W - 2.0 * EDIT_IN);
            assert!(text::measure(EDIT_WORD, Font::Small, s).1 as f32 / s <= EDIT_H - 4.0);
            // (with the longest it can say at the right, the size's two numbers fit at the left)
            let side = row_side(&v.entries[1]);
            let left = row[0] + 10.0 + 46.0 + 10.0;
            let room = row[0] + row[2] - side - 10.0 - meta_room(&v.entries[1]) - 14.0 - left;
            assert!(m("3840 × 2160", Font::Body) <= room, "at {s}: {} for the size in {room}", m("3840 × 2160", Font::Body));
        }
    }

    #[test]
    fn mark_up_shows_on_every_picture_row_and_lights_under_the_pointer() {
        if !MARK_UP {
            return;
        }
        let mut v = mixed();
        // (a pinned window lights no row of its own accord)
        v.pinned = true;
        let e = rect_of(&v, Item::RowEdit(1)).unwrap();
        // (the pen's own place, clear of the row's highlight's edge)
        let part = [e[0] + 5.0, e[1] + 8.0, e[2] - 10.0, e[3] - 16.0];
        // (other tests change the theme for a moment while this one draws: what it sees is
        // taken again then, a few times)
        let look = |v: &mut View, s: f32| -> Result<(), &'static str> {
            let away = drawn(v, s, part);
            v.hover = Some(Item::Row(3));
            let other = drawn(v, s, part);
            v.hover = Some(Item::Row(1));
            let on_row = drawn(v, s, part);
            v.hover = Some(Item::RowEdit(1));
            let on_pen = drawn(v, s, part);
            v.hover = Some(Item::RowPin(1));
            let on_pin = drawn(v, s, part);
            // (the row's highlight alone, without the pen: a text row pointed at, same place)
            let t = rect_of(v, Item::Row(0)).unwrap();
            v.hover = Some(Item::Row(0));
            let plain = drawn(v, s, [part[0], t[1] + 8.0, part[2], part[3]]);
            v.hover = None;
            if away != other {
                return Err("another row pointed at changed this one");
            }
            // (the pill is there without the row being pointed at: a text row has none there)
            let text_row = drawn(v, s, [part[0], t[1] + 8.0, part[2], part[3]]);
            if away == text_row {
                return Err("no Mark up on a picture's row that is not pointed at");
            }
            if on_row == away {
                return Err("nothing shows on the row pointed at");
            }
            if on_row == plain {
                return Err("no pen on the picture's row");
            }
            if on_pen == on_row {
                return Err("the pen does not light under the pointer");
            }
            if on_pin != on_row {
                return Err("the pen is lit while the pin is pointed at");
            }
            Ok(())
        };
        for s in [1.0, 2.0] {
            let mut last = Ok(());
            for _ in 0..6 {
                let before = theme();
                last = look(&mut v, s);
                if last.is_ok() && theme() == before {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            last.unwrap();
        }
    }

    #[test]
    fn the_header_says_what_a_right_click_does() {
        assert_eq!(hint(false), if PINS { "A click pastes it; a right click only copies" } else { "What you copied lately; a click copies it again" });
        if MARK_UP {
            assert!(hint(true).contains("marks up"));
            let wide = text::measure(hint(true), Font::Small, 1.0).0 as f32;
            assert!(wide <= W - P - 62.0 - P, "the hint is {wide} wide");
        }
    }

    #[test]
    fn the_pin_is_wide_enough_to_hit() {
        assert!(PIN_W >= 32.0);
        assert!(ROW_H >= 32.0);
    }

    #[test]
    fn what_was_done_has_its_word() {
        assert_eq!(Did::Copied.word(), "Copied");
        assert_eq!(Did::Pasted.word(), "Pasted");
        assert_eq!(Did::Pinned.word(), "Pinned");
        assert_eq!(Did::Unpinned.word(), "Unpinned");
    }

    #[test]
    fn the_list_follows_the_chosen_entry() {
        let mut v = view(ROWS + 6);
        v.selected = ROWS + 3;
        follow(&mut v);
        assert!(v.selected >= v.scroll && v.selected < v.scroll + ROWS);
        v.selected = 0;
        follow(&mut v);
        assert_eq!(v.scroll, 0);
    }
}
