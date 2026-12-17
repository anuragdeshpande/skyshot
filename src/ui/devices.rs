//! The Devices window as a picture: the computers of the group, "Add device" with its code,
//! "Join a group" with six boxes to type the code in. The same on every system, in the look of
//! the installer's window; the window itself is each system's own (src/win/devices.rs).
//! What it shows comes from src/sync.

use crate::draw::*;
use crate::glass;
use crate::sync::View as Sync;
use crate::text::{self, Font};
use tiny_skia::{FillRule, PathBuilder, Pixmap, PixmapMut, Transform};

// Design units (multiplied by the display scaling).
pub const W: f32 = 420.0;
pub const H: f32 = 364.0;
/// Room around the window for its shadow.
pub const M: f32 = 24.0;
/// The part at the top by which the window is moved.
pub const HEAD: f32 = 84.0;
const P: f32 = 20.0;
const CARD_Y: f32 = 92.0;
const CARD_H: f32 = 200.0;
const FOOT_H: f32 = 56.0;
const ROW_H: f32 = 36.0;
/// How many computers the card has room for (under them, the switch).
const ROWS: usize = 3;
/// The two switches under the list: copied text, copied screenshots.
const SWITCH_Y: f32 = CARD_Y + CARD_H - 88.0;
const SWITCH_H: f32 = 44.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    /// The computers of the group (or, outside one, what a group is).
    Main,
    /// "Add device": the code to type on the other computer.
    Code,
    /// "Join a group": typing the code.
    Join,
    /// Joining is under way.
    Joining,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Item {
    /// The coloured button: Add device, Done, Join.
    Primary,
    /// The other one: Join a group, Leave group, Back.
    Secondary,
    /// The × at the top right.
    Close,
    /// The "Share copied text" switch.
    ShareClip,
    /// The "Share copied screenshots" switch.
    SharePictures,
    /// A computer of the list (0: this one): a click gives it another name, a right click
    /// asks whether to take it out of the group.
    Name(usize),
    /// "Remove" (or "Leave") in the row that asks.
    RemoveYes,
    /// "Cancel" there.
    RemoveNo,
}

/// What the window shows at this moment.
#[derive(Clone)]
/// The tile under the row the pointer is on, gliding from row to row (as on the panel and the
/// history): where it is, how tall, how much it shows. Only while the window is open (its
/// window calls `opened` and `closed`, and draws again while `animating`); without, the tile
/// stands under the row at once.
struct Motion {
    y: crate::ui::anim::Glide,
    h: crate::ui::anim::Glide,
    on: crate::ui::anim::Glide,
    /// The knobs of the two sharing switches, 0 (off) to 1 (on), travelling as the Settings
    /// window's do (140 ms); None until first drawn (they start where the settings are).
    share: Option<[crate::ui::anim::Glide; 2]>,
    /// The computers' rows by who they are (None: this computer): where each is (it glides
    /// to a new place in 140 ms when the list changes order) and how much it shows (a new one
    /// fades in over 90 ms). None until the list is first drawn: what is there then just is.
    rows: Option<Vec<(Option<String>, crate::ui::anim::Glide, crate::ui::anim::Glide)>>,
    /// The buttons' hover and press (Add device, Back, ×, Remove, Cancel).
    hot: crate::ui::panel::Hot<Item>,
    /// The page drawn last, and since when and which way the page now shown arrives (1 on, -1
    /// back): its card's content slides `anim::RISE` and the old page fades into it over
    /// `anim::SWAP_S`; `from` is the old page's picture (none when it showed a pairing code:
    /// that goes at once).
    page: Option<Page>,
    swap: Option<(std::time::Instant, f32)>,
    from: Option<Vec<u8>>,
    /// The row being renamed or asked about (who, 1 renamed or 2 asked) and since when: its
    /// field or its question shows over 110 ms.
    chrome: Option<(Option<String>, u8, std::time::Instant)>,
}

/// How long a row's new field or question takes to show (the change of one row only).
const CHROME_S: f32 = 0.11;
/// How long a computer's row takes to move to its new place.
const MOVE_S: f32 = 0.14;

thread_local! {
    static MOTION: std::cell::RefCell<Option<Motion>> = const { std::cell::RefCell::new(None) };
}

pub fn opened() {
    use crate::ui::anim::Glide;
    MOTION.with(|m| *m.borrow_mut() = Some(Motion { y: Glide::at(0.0), h: Glide::at(0.0), on: Glide::at(0.0), share: None, rows: None, hot: crate::ui::panel::Hot::new(), page: None, swap: None, from: None, chrome: None }));
}

/// A button goes down under the pointer (`None`: none there): it shows pressed at once; what
/// it does still waits for the mouse button to come up.
pub fn press(item: Option<Item>) {
    MOTION.with(|m| {
        if let Some(mo) = m.borrow_mut().as_mut() {
            mo.hot.down(item);
        }
    });
}

/// The mouse button came up, or the press was given up (the pointer left): it eases back.
pub fn release() {
    MOTION.with(|m| {
        if let Some(mo) = m.borrow_mut().as_mut() {
            mo.hot.up();
        }
    });
}

pub fn closed() {
    MOTION.with(|m| *m.borrow_mut() = None);
}

/// True while the tile is still on its way.
pub fn animating() -> bool {
    !crate::ui::anim::reduced()
        && MOTION.with(|m| {
            m.borrow().as_ref().is_some_and(|m| {
                m.y.busy()
                    || m.h.busy()
                    || m.on.busy()
                    || m.share.is_some_and(|k| k.iter().any(|g| g.busy()))
                    || m.rows.as_ref().is_some_and(|r| r.iter().any(|(_, y, a)| y.busy() || a.busy()))
                    || m.hot.busy()
                    || m.swap.is_some_and(|(t, _)| crate::ui::anim::since(t).as_secs_f32() < crate::ui::anim::SWAP_S)
                    || m.chrome.as_ref().is_some_and(|c| crate::ui::anim::since(c.2).as_secs_f32() < CHROME_S)
            })
        })
}

/// Where each computer's row is drawn now and how much it shows, going to its place in the
/// list (`want`: who, and the top of its row). A row that moved glides there; a new one fades
/// in where it goes; what went is gone. Without the window's motion, or with less motion,
/// everything is where it goes at once.
fn row_places(want: &[(Option<String>, f32)]) -> Vec<(f32, f32)> {
    use crate::ui::anim::Glide;
    MOTION.with(|m| match m.borrow_mut().as_mut() {
        Some(mo) if !crate::ui::anim::reduced() => {
            let first = mo.rows.is_none();
            let old = mo.rows.take().unwrap_or_default();
            let mut now = Vec::with_capacity(want.len());
            for (id, y) in want {
                let (mut gy, mut ga) = match old.iter().find(|(k, ..)| k == id) {
                    Some((_, gy, ga)) => (*gy, *ga),
                    None if first => (Glide::at(*y), Glide::at(1.0)),
                    None => (Glide::at(*y), Glide::at(0.0)),
                };
                gy.go(*y, MOVE_S, true);
                ga.go(1.0, crate::ui::anim::HOVER_IN, true);
                now.push((id.clone(), gy, ga));
            }
            let out = now.iter().map(|(_, y, a)| (y.val(), a.val().clamp(0.0, 1.0))).collect();
            mo.rows = Some(now);
            out
        }
        _ => want.iter().map(|(_, y)| (*y, 1.0)).collect(),
    })
}

/// The order of the pages, for which way a new one comes in.
fn page_rank(p: Page) -> u8 {
    match p {
        Page::Main => 0,
        Page::Code | Page::Join => 1,
        Page::Joining => 2,
    }
}

/// What one frame of the window draws besides the view: where the rows are, how much the
/// row being renamed or asked about shows its field or question, and the buttons' hover.
struct Frame {
    places: Vec<(f32, f32)>,
    /// Leave out the rows still fading in (the picture they fade in over).
    bare: bool,
    chrome: f32,
    hot: Option<crate::ui::panel::Hot<Item>>,
}

impl Frame {
    /// How lit a button is: its hover fading in and out and its press, or lit at once.
    fn lit(&self, item: Item, v: &View) -> f32 {
        match &self.hot {
            Some(h) => h.of(item),
            None => (v.hover == Some(item)) as u8 as f32,
        }
    }
}

/// Where the knob of sharing switch `k` (0 text, 1 pictures) is now, going to `on`: 0 (off)
/// to 1 (on). Where it is at once without the window's motion, or with less motion.
fn knob(k: usize, on: [bool; 2]) -> f32 {
    let to = |b: bool| if b { 1.0 } else { 0.0 };
    MOTION.with(|m| match m.borrow_mut().as_mut() {
        Some(mo) if !crate::ui::anim::reduced() => {
            let g = mo.share.get_or_insert_with(|| [crate::ui::anim::Glide::at(to(on[0])), crate::ui::anim::Glide::at(to(on[1]))]);
            for (g, b) in g.iter_mut().zip(on) {
                g.go(to(b), 0.14, true);
            }
            g[k].val().clamp(0.0, 1.0)
        }
        _ => to(on[k]),
    })
}

/// Where the tile is drawn now (y, height, how much it shows), going to `row` ([y, height] of
/// the row the pointer is on, or none).
fn glide_tile(row: Option<[f32; 2]>) -> Option<(f32, f32, f32)> {
    MOTION.with(|m| match m.borrow_mut().as_mut() {
        Some(mo) if !crate::ui::anim::reduced() => {
            match row {
                Some([y, h]) => {
                    if mo.on.val() <= 0.0 {
                        (mo.y, mo.h) = (crate::ui::anim::Glide::at(y), crate::ui::anim::Glide::at(h));
                    }
                    mo.y.go(y, 0.12, true);
                    mo.h.go(h, 0.12, true);
                    mo.on.go(1.0, 0.09, true);
                }
                None => mo.on.go(0.0, 0.12, true),
            }
            Some((mo.y.val(), mo.h.val(), mo.on.val()))
        }
        _ => row.map(|[y, h]| (y, h, 1.0)),
    })
}

pub struct View {
    pub page: Page,
    pub hover: Option<Item>,
    /// What sharing says (computers, the code, the last note).
    pub sync: Sync,
    /// The digits typed so far on the Join page.
    pub typed: String,
    /// "Share copied text" is on.
    pub share_clip: bool,
    /// "Share copied screenshots" is on.
    pub share_pictures: bool,
    /// Why copied text cannot go from this computer yet (on a Mac: macOS has not allowed
    /// reading what is copied); shown under the switch in place of its description.
    pub clip_note: Option<String>,
    /// Why joining did not work, on the Join page.
    pub error: String,
    /// Where the moving part of the progress bar is, 0..1.
    pub phase: f32,
    /// A computer being renamed: which one (None: this computer; else its id) and the name
    /// typed so far.
    pub editing: Option<(Option<String>, String)>,
    /// Where the caret stands in the name being typed, in characters (None: at its end).
    pub caret: Option<usize>,
    /// A computer whose row asks whether to take it out of the group: which one (None: this
    /// computer, which then leaves) and its name.
    pub removing: Option<(Option<String>, String)>,
}

/// The two buttons of the row that asks to take a computer out: (Remove, Cancel) as [x, y, w, h].
fn remove_buttons(v: &View) -> Option<([f32; 4], [f32; 4])> {
    let (id, _) = v.removing.as_ref()?;
    let (rows, shown) = rows(v);
    let n = rows.iter().take(shown).position(|r| &r.0 == id)?;
    let y = CARD_Y + 4.0 + n as f32 * ROW_H + 5.0;
    let (cw, rw) = (64.0, 74.0);
    let cancel = [W - P - 10.0 - cw, y, cw, ROW_H - 10.0];
    Some(([cancel[0] - 6.0 - rw, y, rw, ROW_H - 10.0], cancel))
}

/// Where the caret of the name being typed stands, in characters.
pub fn caret(v: &View) -> usize {
    let len = v.editing.as_ref().map(|e| e.1.chars().count()).unwrap_or(0);
    v.caret.unwrap_or(len).min(len)
}

/// The field a name is typed in: its left edge and width, in design units.
pub const FIELD_X: f32 = P + 36.0;
const FIELD_W: f32 = W - 2.0 * P - 48.0;

/// The line at the right of the field. (The key is called Return on a Mac's keyboard.)
fn edit_hint(me: bool) -> &'static str {
    match (me, cfg!(target_os = "macos")) {
        (true, false) => "Enter saves · the others see it",
        (false, false) => "Enter saves · Esc cancels",
        (true, true) => "Return saves · the others see it",
        (false, true) => "Return saves · Esc cancels",
    }
}

/// What of the name being typed shows in its field: (the first character shown, the text
/// shown). All of it when it fits; else as much as fits, from where the caret is kept in view.
fn field_text(typed: &str, caret: usize, me: bool, s: f32) -> (usize, String) {
    let room = FIELD_W - 16.0 - text::measure(edit_hint(me), Font::Small, s).0 as f32 / s - 12.0;
    let chars: Vec<char> = typed.chars().collect();
    let fits = |a: usize, b: usize| text::measure(&chars[a..b].iter().collect::<String>(), Font::Body, s).0 as f32 / s <= room;
    if fits(0, chars.len()) {
        return (0, typed.to_string());
    }
    // (the caret at the right edge when it is far in; the shown part runs on as far as fits)
    let mut start = 0;
    while start < caret && !fits(start, caret) {
        start += 1;
    }
    let mut end = caret;
    while end < chars.len() && fits(start, end + 1) {
        end += 1;
    }
    (start, chars[start..end].iter().collect())
}

/// The caret position nearest to `x` (design units, from the window's left) in the name being
/// typed: for a click in its field.
pub fn caret_at(v: &View, x: f32, s: f32) -> usize {
    let Some((id, typed)) = v.editing.as_ref() else { return 0 };
    let (start, shown) = field_text(typed, caret(v), id.is_none(), s);
    let at = x - (FIELD_X + 8.0);
    let chars: Vec<char> = shown.chars().collect();
    let width = |k: usize| text::measure(&chars[..k].iter().collect::<String>(), Font::Body, s).0 as f32 / s;
    let mut best = 0;
    for k in 0..=chars.len() {
        if (width(k) - at).abs() < (width(best) - at).abs() {
            best = k;
        }
    }
    start + best
}

/// The computers of the list as shown: (id, None for this computer; name; connected), and
/// how many rows of them fit.
fn rows(v: &View) -> (Vec<(Option<String>, String, bool)>, usize) {
    let mut rows: Vec<(Option<String>, String, bool)> = vec![(None, v.sync.name.clone(), true)];
    rows.extend(v.sync.peers.iter().map(|p| (Some(p.id.clone()), p.name.clone(), p.connected)));
    let shown = if rows.len() > ROWS { ROWS - 1 } else { rows.len() };
    (rows, shown)
}

/// The computer of row `n` (for `View::editing`): None for this one, or its id, with its name.
pub fn row_of(v: &View, n: usize) -> Option<(Option<String>, String)> {
    let (rows, shown) = rows(v);
    rows.into_iter().take(shown).nth(n).map(|(id, name, _)| (id, name))
}

fn primary_label(v: &View) -> &'static str {
    match v.page {
        Page::Main => "Add device",
        Page::Code => "Done",
        Page::Join | Page::Joining => "Join",
    }
}

fn secondary_label(v: &View) -> &'static str {
    match v.page {
        Page::Main if v.sync.in_group => "Leave group",
        Page::Main => "Join a group",
        _ => "Back",
    }
}

/// Every clickable part as (item, [x, y, w, h]) in design units.
pub fn items(v: &View) -> Vec<(Item, [f32; 4])> {
    let fy = H - FOOT_H + 12.0;
    let close = (Item::Close, [W - P - 26.0, P - 4.0, 28.0, 28.0]);
    let primary = (Item::Primary, [W - P - 104.0, fy, 104.0, 32.0]);
    let secondary = (Item::Secondary, [W - P - 104.0 - 8.0 - 104.0, fy, 104.0, 32.0]);
    match v.page {
        Page::Joining => vec![close],
        Page::Code => vec![close, primary],
        Page::Main if v.sync.in_group => {
            let mut it = vec![close, primary, secondary, (Item::ShareClip, [P, SWITCH_Y, W - 2.0 * P, SWITCH_H]), (Item::SharePictures, [P, SWITCH_Y + SWITCH_H, W - 2.0 * P, SWITCH_H])];
            // (the row that asks takes clicks only on its two buttons; they come first)
            if let Some((yes, no)) = remove_buttons(v) {
                it.insert(0, (Item::RemoveYes, yes));
                it.insert(1, (Item::RemoveNo, no));
            }
            for n in 0..rows(v).1 {
                it.push((Item::Name(n), [P, CARD_Y + 4.0 + n as f32 * ROW_H, W - 2.0 * P, ROW_H]));
            }
            it
        }
        _ => vec![close, primary, secondary],
    }
}

/// Draws the window into a premultiplied BGRA buffer of lw x lh pixels (the window and the
/// room for its shadow). `bd` is the blurred screen behind it. While the window is open
/// (`opened`), `buf` is expected to hold what was drawn last: a new page comes in over it.
pub fn draw(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, bd: Option<&Pixmap>) {
    use crate::ui::anim;
    let calm = anim::reduced();
    // The rows of the computers, by who they are.
    let want: Vec<(Option<String>, f32)> = if v.page == Page::Main && v.sync.in_group {
        let (rows, shown) = rows(v);
        rows.into_iter().take(shown).enumerate().map(|(n, r)| (r.0, CARD_Y + 4.0 + n as f32 * ROW_H)).collect()
    } else {
        Vec::new()
    };
    let places = row_places(&want);
    // What this frame changes: the page, the row renamed or asked about, the hover.
    let (hot, chrome, swap) = MOTION.with(|m| match m.borrow_mut().as_mut() {
        Some(mo) => {
            mo.hot.track(v.hover);
            if let Some(was) = mo.page.filter(|p| *p != v.page) {
                if calm {
                    mo.swap = None;
                    mo.from = None;
                } else {
                    let dir = if page_rank(v.page) >= page_rank(was) { 1.0 } else { -1.0 };
                    mo.swap = Some((anim::now(), dir));
                    // (a pairing code is never seen fading away: it goes at once)
                    mo.from = (was != Page::Code).then(|| buf.to_vec());
                }
            }
            mo.page = Some(v.page);
            let row = v.editing.as_ref().map(|e| (e.0.clone(), 1u8)).or_else(|| v.removing.as_ref().map(|r| (r.0.clone(), 2u8)));
            match row {
                Some((id, k)) if !mo.chrome.as_ref().is_some_and(|c| c.0 == id && c.1 == k) => mo.chrome = Some((id, k, anim::now())),
                None => mo.chrome = None,
                _ => {}
            }
            let chrome = match &mo.chrome {
                Some(c) if !calm => anim::ease_out(anim::since(c.2).as_secs_f32() / CHROME_S),
                _ => 1.0,
            };
            let swap = match mo.swap {
                Some((t, dir)) if anim::since(t).as_secs_f32() < anim::SWAP_S => Some((anim::ease_out(anim::since(t).as_secs_f32() / anim::SWAP_S), dir, mo.from.take())),
                _ => {
                    mo.swap = None;
                    mo.from = None;
                    None
                }
            };
            (Some(mo.hot), chrome, swap)
        }
        None => (None, 1.0, None),
    });
    let mut f = Frame { places, bare: false, chrome, hot };
    // Rows fading in: over the picture without them.
    let fading: Vec<[f32; 2]> = f.places.iter().filter(|p| p.1 < 1.0).map(|p| [p.0, p.1]).collect();
    let under = (!fading.is_empty()).then(|| {
        let mut b = vec![0u8; buf.len()];
        f.bare = true;
        draw_frame(&mut b, lw, lh, s, v, bd, &f);
        f.bare = false;
        b
    });
    draw_frame(buf, lw, lh, s, v, bd, &f);
    if let Some(under) = under {
        for [y, a] in fading {
            let (y0, y1) = ((((M + y) * s).floor() as i32).clamp(0, lh), (((M + y + ROW_H) * s).ceil() as i32).clamp(0, lh));
            let (a0, b0) = ((y0 * lw * 4) as usize, (y1 * lw * 4) as usize);
            crate::ui::anim::blend_from(&mut buf[a0..b0], &under[a0..b0], a);
        }
    }
    // A new page: its card's content comes the last few units of its way while the old page
    // fades into it.
    if let Some((e, dir, from)) = swap {
        let dx = (anim::RISE * (1.0 - e) * dir * s).round() as i32;
        let (x0, x1) = ((((M + P) * s).ceil() as i32 + 2).clamp(0, lw), (((M + W - P) * s).floor() as i32 - 2).clamp(0, lw));
        let (y0, y1) = ((((M + CARD_Y) * s).ceil() as i32 + 2).clamp(0, lh), (((M + CARD_Y + CARD_H) * s).floor() as i32 - 2).clamp(0, lh));
        let n = (x1 - x0).max(0) as usize * 4;
        let d = dx.unsigned_abs() as usize * 4;
        if dx != 0 && d < n {
            for y in y0..y1 {
                let a = ((y * lw + x0) * 4) as usize;
                let row = &mut buf[a..a + n];
                if dx > 0 {
                    row.copy_within(0..n - d, d);
                } else {
                    row.copy_within(d..n, 0);
                }
            }
        }
        if let Some(old) = &from {
            anim::blend_from(buf, old, e);
        }
        MOTION.with(|m| {
            if let Some(mo) = m.borrow_mut().as_mut() {
                if mo.from.is_none() {
                    mo.from = from;
                }
            }
        });
    }
}

fn draw_frame(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, bd: Option<&Pixmap>, f: &Frame) {
    buf.fill(0);
    // Text is laid on afterwards: (text, x, y, font, colour), in design units.
    let mut labels: Vec<(String, f32, f32, Font, u32)> = Vec::new();
    // Text larger than the interface's fonts: (text, x, y, pixel size at 100 %, colour).
    let mut big: Vec<(String, f32, f32, f32, u32)> = Vec::new();
    let th = |f: Font| text::measure("Ag", f, s).1 as f32 / s;
    let tw = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
    let mid = W / 2.0;
    {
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

        // Header: the feather, the title, a line about what it is.
        draw_logo(&mut pm, u(P + 4.0), u(P + 2.0), 46.0 * s);
        big.push(("Devices".into(), P + 64.0, P + 2.0, 22.0, ink()));
        labels.push(("Share between your computers on this network".into(), P + 64.0, P + 32.0, Font::Small, quiet()));

        // The card in the middle.
        let top = u(CARD_Y).round();
        let height = u(CARD_Y + CARD_H).round() - top;
        fill_rrect(&mut pm, u(P).round(), top, ((W - 2.0 * P) * s).round(), height, 10.0 * s, layer(), la(13));
        stroke_rrect(&mut pm, u(P).round(), top, ((W - 2.0 * P) * s).round(), height, 10.0 * s, 1.0, layer(), la(20));
        let line = |pm: &mut PixmapMut, y: f32| fill_rect(pm, u(P + 12.0), u(y).round(), (W - 2.0 * P - 24.0) * s, 1.0, layer(), la(16));
        match v.page {
            Page::Main if v.sync.in_group => {
                // This computer first, then the others: a dot says whether each is connected.
                // (more than fit: the last row says how many more there are) A click on a row
                // renames that computer: the row becomes a field until Enter or Esc.
                let (rows, shown) = rows(v);
                let more = rows.len() - shown;
                // The tile under the row or switch the pointer is on, gliding between them.
                let lit = items(v).into_iter().find(|(it, _)| v.hover == Some(*it) && matches!(it, Item::Name(_) | Item::ShareClip | Item::SharePictures)).map(|(it, r)| if matches!(it, Item::Name(_)) { [r[1] + 3.0, r[3] - 6.0] } else { [r[1] + crate::ui::settings::ROW_PAD, r[3] - 2.0 * crate::ui::settings::ROW_PAD] });
                // (not while a row is being renamed or asked about)
                let lit = lit.filter(|_| v.editing.is_none() && v.removing.is_none());
                if let Some((ty, th_, on)) = glide_tile(lit) {
                    hover_tile(&mut pm, u(P + 4.0), u(ty), (W - 2.0 * P - 8.0) * s, th_ * s, 7.0 * s, on, false, false, s);
                }
                for (n, (id, name, on)) in rows.iter().take(shown).enumerate() {
                    let me = id.is_none();
                    // (where it is on its way, and how much it shows: `row_places`)
                    let (y, a) = f.places.get(n).copied().unwrap_or((CARD_Y + 4.0 + n as f32 * ROW_H, 1.0));
                    if f.bare && a < 1.0 {
                        continue;
                    }
                    if n > 0 {
                        line(&mut pm, y);
                    }
                    draw_icon(&mut pm, Icon::Monitor, u(P + 24.0), u(y + ROW_H / 2.0), 16.0 * s, muted());
                    if let Some((_, typed)) = v.editing.as_ref().filter(|(e, _)| e == id) {
                        let (fx, fw) = (FIELD_X, FIELD_W);
                        // (the field shows over 110 ms; what is typed and the caret at once)
                        let k = f.chrome;
                        fill_rrect(&mut pm, u(fx), u(y + 4.0), fw * s, (ROW_H - 8.0) * s, 6.0 * s, layer(), (la(22) as f32 * k) as u8);
                        stroke_rrect(&mut pm, u(fx), u(y + 4.0), fw * s, (ROW_H - 8.0) * s, 6.0 * s, 1.5 * s, ACCENT, (255.0 * k) as u8);
                        let hint = edit_hint(me);
                        let hw = tw(hint, Font::Small);
                        let at = caret(v);
                        let (start, shown_text) = field_text(typed, at, me, s);
                        labels.push((shown_text.clone(), fx + 8.0, y + (ROW_H - th(Font::Body)) / 2.0, Font::Body, ink()));
                        let before: String = shown_text.chars().take(at.saturating_sub(start)).collect();
                        let cx = fx + 8.0 + tw(&before, Font::Body) + if before.is_empty() { 0.0 } else { 1.0 };
                        fill_rect(&mut pm, u(cx), u(y + 10.0), (1.5 * s).max(1.0), (ROW_H - 20.0) * s, ACCENT, 255);
                        labels.push((hint.into(), fx + fw - 8.0 - hw, y + (ROW_H - th(Font::Small)) / 2.0, Font::Small, soft()));
                        continue;
                    }
                    if v.removing.as_ref().is_some_and(|(r, _)| r == id) {
                        // The row asks: "Remove NAME from the group?" (or "Leave the group?"
                        // for this computer), and two buttons.
                        // (its red and its buttons show over 110 ms; the words at once)
                        let k = f.chrome;
                        fill_rrect(&mut pm, u(P + 4.0), u(y + 3.0), (W - 2.0 * P - 8.0) * s, (ROW_H - 6.0) * s, 7.0 * s, RED, (34.0 * k) as u8);
                        let ask = if me { "Leave the group?".to_string() } else { format!("Remove {name}?") };
                        if let Some((yes, no)) = remove_buttons(v) {
                            let room = yes[0] - 10.0 - (P + 44.0);
                            labels.push((crate::ui::panel::fit_end(&ask, room, Font::Body, s), P + 44.0, y + (ROW_H - th(Font::Body)) / 2.0, Font::Body, ink()));
                            for (item, [bx, by, bw, bh], label, red) in [(Item::RemoveYes, yes, if me { "Leave" } else { "Remove" }, true), (Item::RemoveNo, no, "Cancel", false)] {
                                let hot = v.hover == Some(item);
                                let lit = f.lit(item, v);
                                // (the buttons sit where the row asks: they come with its red)
                                let by = by + (y - (CARD_Y + 4.0 + n as f32 * ROW_H));
                                // (as every button: red behind white words in `RED_FILL`, a
                                // plain one with its fill, and the glow when pointed at)
                                hover_tile(&mut pm, u(bx), u(by), bw * s, bh * s, 6.0 * s, lit, red, true, s);
                                if red {
                                    fill_rrect(&mut pm, u(bx), u(by), bw * s, bh * s, 6.0 * s, RED_FILL, (255.0 * k) as u8);
                                    fill_rrect(&mut pm, u(bx), u(by), bw * s, bh * s, 6.0 * s, 0xffffff, (FILL_LIT as f32 * lit.min(1.0)) as u8);
                                } else {
                                    fill_rrect(&mut pm, u(bx), u(by), bw * s, bh * s, 6.0 * s, layer(), (la(20) as f32 * k * (1.0 - lit.min(1.0))) as u8);
                                }
                                labels.push((label.into(), bx + (bw - tw(label, Font::Small)) / 2.0, by + (bh - th(Font::Small)) / 2.0, Font::Small, if red { 0xffffff } else if hot { lit_ink(false) } else { ink() }));
                            }
                        }
                        continue;
                    }
                    if v.hover == Some(Item::Name(n)) {
                        draw_icon(&mut pm, Icon::Pen, u(P + 44.0 + tw(name, Font::Body) + 14.0), u(y + ROW_H / 2.0), 13.0 * s, muted());
                    }
                    labels.push((name.clone(), P + 44.0, y + (ROW_H - th(Font::Body)) / 2.0, Font::Body, soft()));
                    let state = if me { "This computer" } else if *on { "Connected" } else { "Not connected" };
                    let sw = tw(state, Font::Small);
                    labels.push((state.into(), W - P - 14.0 - sw, y + (ROW_H - th(Font::Small)) / 2.0, Font::Small, quiet()));
                    let dot = if me || *on { 0x34c759 } else { 0x8e8e93 };
                    fill_circle(&mut pm, u(W - P - 24.0 - sw), u(y + ROW_H / 2.0), 3.5 * s, dot, 255);
                }
                if rows.len() == 1 {
                    let t = "No other computer yet: Add device, then type its code there";
                    labels.push((t.into(), mid - tw(t, Font::Small) / 2.0, CARD_Y + 4.0 + ROW_H + 22.0, Font::Small, quiet()));
                } else if more > 0 {
                    let t = format!("and {more} more");
                    let y = CARD_Y + 4.0 + shown as f32 * ROW_H;
                    line(&mut pm, y);
                    labels.push((t.clone(), P + 44.0, y + (ROW_H - th(Font::Small)) / 2.0, Font::Small, quiet()));
                }
                // What is shared: two switches under the list.
                let text_line = match (&v.clip_note, v.share_clip) {
                    (Some(n), true) => (n.clone(), warn()),
                    _ => ("What you copy here can be pasted on the others".to_string(), quiet()),
                };
                let rows = [
                    (Item::ShareClip, "Share copied text", text_line, v.share_clip),
                    (Item::SharePictures, "Share copied screenshots", ("Screenshots you copy go to the others too".to_string(), quiet()), v.share_pictures),
                ];
                for (k, (_item, title, (sub, sub_rgb), _on)) in rows.into_iter().enumerate() {
                    let y = SWITCH_Y + k as f32 * SWITCH_H;
                    line(&mut pm, y);
                    // (the two lines as in Settings, in the middle of this taller row: both inside
                    // the hover highlight)
                    let mid = (SWITCH_H - 42.0) / 2.0;
                    labels.push((title.into(), P + 12.0, y + mid + crate::ui::settings::TITLE_Y, Font::Body, soft()));
                    labels.push((sub, P + 12.0, y + mid + crate::ui::settings::SUB_Y, Font::Small, sub_rgb));
                    let (sw, sh) = (36.0, 20.0);
                    let (sx, sy) = (W - P - 12.0 - sw, y + (SWITCH_H - sh) / 2.0);
                    // (its knob travels and its track fills as the Settings window's do)
                    let k = knob(k, [v.share_clip, v.share_pictures]);
                    let mix = crate::ui::anim::mix;
                    fill_rrect(&mut pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, layer(), la(30));
                    stroke_rrect(&mut pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, 1.0, layer(), (la(36) as f32 * (1.0 - k)) as u8);
                    fill_rrect(&mut pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, ACCENT, (255.0 * k) as u8);
                    let kx = mix(sx + 10.0, sx + sw - 10.0, k);
                    fill_circle(&mut pm, u(kx), u(sy + 10.0), mix(6.0, 6.5, k) * s, muted(), 255);
                    fill_circle(&mut pm, u(kx), u(sy + 10.0), mix(6.0, 6.5, k) * s, 0xffffff, (255.0 * k) as u8);
                }
            }
            Page::Main => {
                // Outside a group: what it is, and the two ways in.
                draw_icon(&mut pm, Icon::Monitor, u(P + 26.0), u(CARD_Y + 30.0), 18.0 * s, muted());
                labels.push(("Make a group on one computer".into(), P + 52.0, CARD_Y + 13.0, Font::Body, soft()));
                labels.push(("Add device shows a six-digit code".into(), P + 52.0, CARD_Y + 32.0, Font::Small, quiet()));
                line(&mut pm, CARD_Y + 58.0);
                draw_icon(&mut pm, Icon::Check, u(P + 26.0), u(CARD_Y + 84.0), 18.0 * s, muted());
                labels.push(("Type it on the other one".into(), P + 52.0, CARD_Y + 67.0, Font::Body, soft()));
                labels.push(("Join a group, then the code: they connect".into(), P + 52.0, CARD_Y + 86.0, Font::Small, quiet()));
                line(&mut pm, CARD_Y + 112.0);
                draw_icon(&mut pm, Icon::Info, u(P + 26.0), u(CARD_Y + 139.0), 18.0 * s, muted());
                labels.push(("Encrypted, on your local network only".into(), P + 52.0, CARD_Y + 122.0, Font::Body, soft()));
                labels.push(("No account, nothing goes to the internet".into(), P + 52.0, CARD_Y + 141.0, Font::Small, quiet()));
            }
            Page::Code => {
                let (code, left) = v.sync.code.clone().unwrap_or_default();
                let shown = if code.len() == 6 { format!("{} {}", &code[..3], &code[3..]) } else { code };
                let (cw, _) = text::measure_px(&shown, 44.0 * s);
                big.push((shown, mid - cw as f32 / s / 2.0, CARD_Y + 24.0, 44.0, ink()));
                let t = "On the other computer: Devices, Join a group, this code";
                labels.push((t.into(), mid - tw(t, Font::Small) / 2.0, CARD_Y + 92.0, Font::Small, quiet()));
                let t = format!("Good for {}:{:02}, and for one try", left / 60, left % 60);
                labels.push((t.clone(), mid - tw(&t, Font::Small) / 2.0, CARD_Y + 114.0, Font::Small, quiet()));
            }
            Page::Join | Page::Joining => {
                // Six boxes, the digits typed so far in them.
                let (bw, gap) = (40.0, 8.0);
                let x0 = mid - (6.0 * bw + 5.0 * gap + 12.0) / 2.0;
                for n in 0..6 {
                    let x = x0 + n as f32 * (bw + gap) + if n >= 3 { 12.0 } else { 0.0 };
                    let cur = v.page == Page::Join && n == v.typed.len();
                    fill_rrect(&mut pm, u(x), u(CARD_Y + 26.0), bw * s, 50.0 * s, 8.0 * s, layer(), la(20));
                    stroke_rrect(&mut pm, u(x), u(CARD_Y + 26.0), bw * s, 50.0 * s, 8.0 * s, if cur { 2.0 * s } else { 1.0 }, if cur { ACCENT } else { layer() }, if cur { 255 } else { la(30) });
                    if let Some(c) = v.typed.chars().nth(n) {
                        let d = c.to_string();
                        let (dw, _) = text::measure_px(&d, 28.0 * s);
                        big.push((d, x + bw / 2.0 - dw as f32 / s / 2.0, CARD_Y + 34.0, 28.0, ink()));
                    }
                }
                if v.page == Page::Joining {
                    let (bx, bw, by) = (P + 60.0, W - 2.0 * P - 120.0, CARD_Y + 112.0);
                    fill_rrect(&mut pm, u(bx), u(by), bw * s, 4.0 * s, 2.0 * s, layer(), la(30));
                    let part = bw * 0.3;
                    let at = bx + (bw - part) * crate::ui::anim::to_and_fro(v.phase);
                    fill_rrect(&mut pm, u(at), u(by), part * s, 4.0 * s, 2.0 * s, ACCENT, 255);
                    let t = "Looking for the other computer…";
                    labels.push((t.into(), mid - tw(t, Font::Small) / 2.0, CARD_Y + 126.0, Font::Small, quiet()));
                } else if !v.error.is_empty() {
                    // (what went wrong: the icon of every failure in its colour; the words in
                    // ink, as the red read at 3.2 to 1 on this card in the dark theme)
                    let x = mid - (tw(&v.error, Font::Small) + 20.0) / 2.0;
                    draw_icon(&mut pm, Icon::Warn, u(x + 7.0), u(CARD_Y + 100.0 + th(Font::Small) / 2.0), 14.0 * s, warn());
                    labels.push((v.error.clone(), x + 20.0, CARD_Y + 100.0, Font::Small, ink()));
                } else {
                    let t = "Type the code that Add device shows on the other computer";
                    labels.push((t.into(), mid - tw(t, Font::Small) / 2.0, CARD_Y + 100.0, Font::Small, quiet()));
                }
            }
        }

        // The footer: the last note, and the buttons.
        if v.page == Page::Main && !v.sync.note.is_empty() {
            // (up to the buttons, on two lines if one is too short; only a name too long for
            // both ends in "…")
            let room = W - P - 104.0 - 8.0 - 104.0 - 12.0 - (P + 4.0);
            let lines = crate::ui::panel::wrap(&v.sync.note, room, Font::Small, s, 2);
            let step = th(Font::Small) + 1.0;
            let top = y_foot + (FOOT_H - step * lines.len() as f32 + 1.0) / 2.0;
            for (i, l) in lines.into_iter().enumerate() {
                labels.push((l, P + 4.0, top + i as f32 * step, Font::Small, quiet()));
            }
        }
        for (item, [x, y, w, h]) in items(v) {
            let hot = v.hover == Some(item);
            // (its glow fades in and out over 90 and 120 ms, firmer while held down)
            let lit = f.lit(item, v);
            match item {
                Item::Primary => {
                    let t = primary_label(v);
                    let off = v.page == Page::Join && v.typed.len() != 6;
                    // (a main button glows under its fill when pointed at)
                    if !off {
                        hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, lit, false, true, s);
                    }
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, ACCENT_FILL, if off { 110 } else { 255 });
                    if !off {
                        fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 0xffffff, (FILL_LIT as f32 * lit.min(1.0)) as u8);
                    }
                    labels.push((t.into(), x + (w - tw(t, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, 0xffffff));
                }
                Item::Secondary => {
                    let t = secondary_label(v);
                    // (a plain button keeps its fill and edge, and glows when pointed at)
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, layer(), la(18));
                    stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, layer(), la(20));
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, lit, false, true, s);
                    labels.push((t.into(), x + (w - tw(t, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if hot { lit_ink(false) } else { ink() }));
                }
                Item::ShareClip | Item::SharePictures | Item::Name(_) | Item::RemoveYes | Item::RemoveNo => {}
                Item::Close => {
                    // (pointed at: the glowing tile of the rest of Skyshot, red on the close button)
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, lit, true, true, s);
                    draw_icon(&mut pm, Icon::Close, u(x + w / 2.0), u(y + h / 2.0), crate::draw::CLOSE_GLYPH * s, crate::draw::close_ink(hot));
                }
            }
        }
    }
    let o = M * s;
    for (t, x, y, font, rgb) in labels {
        text::draw(buf, lw, lh, (o + x * s).round() as i32, (o + y * s).round() as i32, &t, font, rgb, 255, s);
    }
    for (t, x, y, px, rgb) in big {
        text::draw_px(buf, lw, lh, (o + x * s).round() as i32, (o + y * s).round() as i32, &t, px * s, rgb);
    }
}

/// What the panel's Devices row says under its title.
pub fn summary(v: &Sync) -> String {
    if !v.in_group {
        return "Not set up".into();
    }
    if !v.running {
        return "Sharing is off".into();
    }
    // (this computer counts too: three computers, all of them on, say "All 3 connected")
    let on = v.peers.iter().filter(|p| p.connected).count() + 1;
    match v.peers.len() + 1 {
        1 => "No other computer yet".into(),
        n if on == n => format!("All {n} connected"),
        n => format!("{on} of {n} connected"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::PeerView;
    use crate::ui::anim::{test_clock, test_reduced};

    fn view(page: Page, peers: &[(&str, &str)]) -> View {
        let sync = Sync { running: true, name: "STUDIO-PC".into(), in_group: true, code: (page == Page::Code).then(|| ("482915".into(), 100)), peers: peers.iter().map(|(id, n)| PeerView { id: (*id).into(), name: (*n).into(), connected: true }).collect(), note: String::new() };
        View { page, hover: None, sync, typed: String::new(), share_clip: true, share_pictures: false, clip_note: None, error: String::new(), phase: 0.0, editing: None, caret: None, removing: None }
    }

    fn size(s: f32) -> (i32, i32) {
        (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32)
    }

    /// Draws `v` into `buf` as the open window does (keeping what was drawn before).
    fn frame(buf: &mut Vec<u8>, v: &View, s: f32) -> Vec<u8> {
        let (lw, lh) = size(s);
        buf.resize((lw * lh * 4) as usize, 0);
        draw(buf, lw, lh, s, v, None);
        buf.clone()
    }

    /// The same view drawn by a window with no motion: where everything ends up.
    fn still(v: &View, s: f32) -> Vec<u8> {
        let kept = MOTION.with(|m| m.borrow_mut().take());
        let mut b = Vec::new();
        let out = frame(&mut b, v, s);
        MOTION.with(|m| *m.borrow_mut() = kept);
        out
    }

    #[test]
    fn a_computer_keeps_its_row_and_glides_to_its_new_place() {
        test_clock(Some(10_000_000));
        opened();
        let at = |n: usize| CARD_Y + 4.0 + n as f32 * ROW_H;
        let first = row_places(&[(None, at(0)), (Some("a".into()), at(1)), (Some("b".into()), at(2))]);
        assert_eq!(first, vec![(at(0), 1.0), (at(1), 1.0), (at(2), 1.0)], "what is there at first just is");
        // b and a change places, and c comes
        let swapped = [(None, at(0)), (Some("b".into()), at(1)), (Some("a".into()), at(2)), (Some("c".into()), at(3))];
        let now = row_places(&swapped);
        assert_eq!(now[1].0, at(2), "b sets off from where it was");
        assert_eq!(now[2].0, at(1));
        assert_eq!(now[3], (at(3), 0.0), "c fades in where it goes");
        assert!(animating());
        test_clock(Some(10_000_000 + 70_000));
        let mid = row_places(&swapped);
        assert!(mid[1].0 < at(2) && mid[1].0 > at(1), "b is on its way: {}", mid[1].0);
        assert!(mid[3].1 > 0.5 && mid[3].1 < 1.0, "c half in: {}", mid[3].1);
        test_clock(Some(10_000_000 + 150_000));
        assert_eq!(row_places(&swapped), vec![(at(0), 1.0), (at(1), 1.0), (at(2), 1.0), (at(3), 1.0)]);
        assert!(!animating());
        // with less motion: where it goes, at once
        test_reduced(Some(true));
        let back = row_places(&[(None, at(0)), (Some("a".into()), at(1))]);
        assert_eq!(back, vec![(at(0), 1.0), (at(1), 1.0)]);
        test_reduced(None);
        closed();
        test_clock(None);
    }

    #[test]
    fn a_new_page_slides_in_over_the_old_one_and_a_code_goes_at_once() {
        let s = 1.5;
        test_clock(Some(20_000_000));
        opened();
        let mut buf = Vec::new();
        let main = view(Page::Main, &[("a", "MacBook")]);
        frame(&mut buf, &main, s);
        let join = view(Page::Join, &[("a", "MacBook")]);
        let start = frame(&mut buf, &join, s);
        assert!(animating(), "the page change asks for frames");
        assert!(start != still(&join, s), "the new page does not stand there at once");
        assert!(MOTION.with(|m| m.borrow().as_ref().unwrap().from.is_some()), "the old page fades into the new one");
        test_clock(Some(20_000_000 + 90_000));
        let mid = frame(&mut buf, &join, s);
        assert!(mid != still(&join, s));
        test_clock(Some(20_000_000 + 200_000));
        assert!(frame(&mut buf, &join, s) == still(&join, s), "in place after 180 ms");
        assert!(!animating());
        // from the code: nothing of it fades away
        let code = view(Page::Code, &[("a", "MacBook")]);
        frame(&mut buf, &code, s);
        test_clock(Some(20_000_000 + 500_000));
        frame(&mut buf, &code, s);
        frame(&mut buf, &main, s);
        assert!(MOTION.with(|m| m.borrow().as_ref().unwrap().from.is_none()), "a pairing code is never cross-faded");
        // with less motion: the page is there at once
        test_clock(Some(20_000_000 + 900_000));
        frame(&mut buf, &main, s);
        test_reduced(Some(true));
        assert!(frame(&mut buf, &join, s) == still(&join, s));
        test_reduced(None);
        closed();
        test_clock(None);
    }

    #[test]
    fn a_rows_field_or_question_shows_over_110_ms() {
        let s = 1.0;
        test_clock(Some(30_000_000));
        opened();
        let mut buf = Vec::new();
        let plain = view(Page::Main, &[("a", "MacBook")]);
        frame(&mut buf, &plain, s);
        let mut t = 30_000_000;
        for (editing, removing) in [(Some((Some("a".to_string()), "MacBook".to_string())), None), (None, Some((Some("a".to_string()), "MacBook".to_string())))] {
            let v = View { editing, removing, ..view(Page::Main, &[("a", "MacBook")]) };
            let first = frame(&mut buf, &v, s);
            assert!(first != still(&v, s), "the new field or question does not stand there fully lit at once");
            assert!(animating());
            t += 200_000;
            test_clock(Some(t));
            assert!(frame(&mut buf, &v, s) == still(&v, s), "whole after 110 ms");
            frame(&mut buf, &plain, s);
            t += 200_000;
            test_clock(Some(t));
            frame(&mut buf, &plain, s);
        }
        closed();
        test_clock(None);
    }

    #[test]
    fn a_footer_button_fades_in_and_out_and_a_press_is_firmer() {
        let s = 1.0;
        test_clock(Some(40_000_000));
        opened();
        let mut buf = Vec::new();
        let v = view(Page::Main, &[("a", "MacBook")]);
        frame(&mut buf, &v, s);
        let hot = View { hover: Some(Item::Primary), ..view(Page::Main, &[("a", "MacBook")]) };
        let entering = frame(&mut buf, &hot, s);
        assert!(entering != still(&hot, s), "the glow fades in, not at once");
        test_clock(Some(40_000_000 + 100_000));
        let lit = frame(&mut buf, &hot, s);
        assert!(lit == still(&hot, s));
        press(Some(Item::Primary));
        let held = frame(&mut buf, &hot, s);
        assert!(held != lit, "held down it is firmer than hovered");
        release();
        assert!(animating(), "let go, it eases back");
        test_clock(Some(40_000_000 + 200_000));
        assert!(frame(&mut buf, &hot, s) == lit);
        // the pointer leaves: the glow fades out rather than going in one frame
        let left = frame(&mut buf, &v, s);
        assert!(left != still(&v, s) && animating());
        test_clock(Some(40_000_000 + 340_000));
        assert!(frame(&mut buf, &v, s) == still(&v, s));
        closed();
        test_clock(None);
    }
}
