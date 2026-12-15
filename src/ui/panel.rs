//! The panel behind the tray (menu bar) icon, in Skyfold's glass look: actions, switches,
//! folders. Here is what is on it and how it is drawn; its window is the platform's.

use crate::draw::*;
use crate::text::{self, Font};
use crate::{config, glass, output};
use tiny_skia::{FillRule, PathBuilder, Pixmap, PixmapMut, Transform};

// Everything below is in design units (pixels at 100 %).
pub const W: f32 = 320.0;
pub const M: f32 = 36.0; // room around the panel for its shadow
pub const P: f32 = 12.0;
pub const HEAD: f32 = 52.0;
pub const ACT_H: f32 = 54.0;
pub const TOG_H: f32 = 40.0;
pub const FOOT_H: f32 = 52.0;
pub const GAP: f32 = 10.0;

pub const ACTS: [(&str, &str, Icon, u32); 6] = [
    ("Capture area", "Select, mark up, copy or save", Icon::Area, 0x7dacff),
    (crate::ui::overlay::names::FULL, "Saved straight to your folder", Icon::Monitor, 0xb6a3ff),
    ("Freeform area", "Any shape you draw", Icon::Lasso, 0xd99cf5),
    (crate::ui::overlay::names::RECORD, "Select an area to record", Icon::Video, 0xf6809e),
    (crate::ui::overlay::names::OCR, "From an area you select", Icon::Ocr, 0xf2c078),
    ("Clipboard history", "Text and pictures you copied", Icon::Copy, 0x7fd9a4),
];

/// Where each action is: its row in the panel (`ACTS`, then `QUICK`), and its place in
/// `config::hotkeys` (its shortcut's id is one more).
pub const ACT_AREA: usize = 0;
pub const ACT_FULL: usize = 1;
pub const ACT_FREE: usize = 2;
pub const ACT_VIDEO: usize = 3;
pub const ACT_TEXT: usize = 4;
pub const ACT_HISTORY: usize = 5;
pub const ACT_REPEAT: usize = 6;
pub const ACT_WINDOW: usize = 7;

/// The actions that have a shortcut and no row in the panel (it stays short): Settings >
/// Shortcuts lists them after `ACTS`, and their shortcuts follow those of `ACTS` in
/// `config::hotkeys`.
pub const QUICK: [(&str, &str, Icon, u32); 2] = [
    ("Repeat last area", "The same area again, copied at once", Icon::Undo, 0x7dacff),
    ("Active window", "The window in front, copied at once", Icon::Rect, 0x8fd3e8),
];

/// Every action with a shortcut, in the order of `config::hotkeys`.
pub fn shortcut_acts() -> impl Iterator<Item = &'static (&'static str, &'static str, Icon, u32)> {
    ACTS.iter().chain(QUICK.iter())
}

thread_local! {
    /// Which action's shortcut is waiting for new keys.
    pub static CAPTURING: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// What moves on the panel: the highlight that follows the mouse from row to row (where it
/// is, how high, how much it shows), and since when the panel is open (its rows arrive one
/// after the other).
struct Motion {
    y: crate::ui::anim::Glide,
    h: crate::ui::anim::Glide,
    on: crate::ui::anim::Glide,
    opened: std::time::Instant,
    /// The buttons (Settings, Quit, the chips) and the rows: their hover and press (`Hot`).
    hot: Hot<Item>,
}

/// One window's buttons under the pointer (DESIGN "Motion": 90 ms): the one pointed at fades
/// in over `anim::HOVER_IN`, the one left fades out over `anim::HOVER_OUT` (`anim::Leave`), and
/// one held down is firmer at once, easing back when let go (`anim::Press`). The panel, Devices
/// and the list to pick from keep one each in their shared drawing, so that every system's
/// window gets it by drawing; only the press needs the window to say when the button goes down
/// and up.
#[derive(Clone, Copy)]
pub struct Hot<T: Copy + PartialEq> {
    item: Option<T>,
    since: Option<std::time::Instant>,
    leave: crate::ui::anim::Leave<T>,
    press: crate::ui::anim::Press<T>,
}

impl<T: Copy + PartialEq> Hot<T> {
    pub const fn new() -> Hot<T> {
        Hot { item: None, since: None, leave: crate::ui::anim::Leave::new(), press: crate::ui::anim::Press::new() }
    }

    /// What the pointer is on at this frame.
    pub fn track(&mut self, item: Option<T>) {
        if item != self.item {
            self.item = item;
            self.since = Some(crate::ui::anim::now());
        }
        self.leave.track(self.item, self.in_a());
    }

    fn in_a(&self) -> f32 {
        match (self.item, self.since) {
            (Some(_), Some(t)) => crate::ui::anim::progress(crate::ui::anim::since(t).as_secs_f32(), crate::ui::anim::HOVER_IN),
            (Some(_), None) => 1.0,
            _ => 0.0,
        }
    }

    /// How lit `item` is by its hover alone, 0 to 1.
    pub fn hover(&self, item: T) -> f32 {
        if self.item == Some(item) { self.in_a() } else { self.leave.of(item) }
    }

    /// How pressed `item` looks, 0 to 1 (held down but with the pointer gone off it: not, as
    /// letting go there does nothing).
    pub fn down_of(&self, item: T) -> f32 {
        if self.press.held() == Some(item) && self.item != Some(item) { 0.0 } else { self.press.of(item) }
    }

    /// How lit `item` is: 0 to 1 by its hover, up to 1.5 held down (`anim::lit`).
    pub fn of(&self, item: T) -> f32 {
        crate::ui::anim::lit(self.hover(item), self.down_of(item))
    }

    /// The button goes down (`None`: nothing pressable there).
    pub fn down(&mut self, item: Option<T>) {
        self.press.down(item);
    }

    /// The button is let go, or the press given up (the pointer left the window).
    pub fn up(&mut self) {
        self.press.release();
    }

    /// Still fading or easing back.
    pub fn busy(&self) -> bool {
        (self.item.is_some() && self.in_a() < 1.0) || self.leave.busy() || self.press.busy()
    }
}

thread_local! {
    static MOTION: std::cell::RefCell<Option<Motion>> = const { std::cell::RefCell::new(None) };
}

/// How long the rows take to arrive, the last of them included.
const ARRIVE: f32 = 0.4;

/// The panel was just opened: its window calls this, and then draws again for as long as
/// `animating` says so. Without the call nothing on the panel moves.
pub fn opened() {
    use crate::ui::anim::Glide;
    MOTION.with(|m| *m.borrow_mut() = Some(Motion { y: Glide::at(0.0), h: Glide::at(0.0), on: Glide::at(0.0), opened: crate::ui::anim::now(), hot: Hot::new() }));
}

/// A button or row of the panel goes down under the pointer (`None`: nothing there): it shows
/// pressed at once (its window then draws). What it does still waits for the button to come up.
pub fn press(item: Option<Item>) {
    MOTION.with(|m| {
        if let Some(mo) = m.borrow_mut().as_mut() {
            mo.hot.down(item);
        }
    });
}

/// The mouse button came up, or the press was given up: what was pressed eases back.
pub fn release() {
    MOTION.with(|m| {
        if let Some(mo) = m.borrow_mut().as_mut() {
            mo.hot.up();
        }
    });
}

/// The panel was closed.
pub fn closed() {
    MOTION.with(|m| *m.borrow_mut() = None);
}

/// True while something on the panel is moving: its window draws it again for every frame.
pub fn animating() -> bool {
    !crate::ui::anim::reduced() && MOTION.with(|m| m.borrow().as_ref().map(|m| m.y.busy() || m.h.busy() || m.on.busy() || m.hot.busy() || crate::ui::anim::since(m.opened).as_secs_f32() < ARRIVE).unwrap_or(false))
}

pub fn capturing() -> Option<usize> {
    CAPTURING.with(|c| c.get())
}

/// What the shortcut chips say.
pub fn key_labels() -> Vec<String> {
    let cap = capturing();
    config::hotkeys()
        .iter()
        .enumerate()
        .map(|(i, h)| if cap == Some(i) { "Press keys…".to_string() } else { crate::hotkey_name(*h) })
        .collect()
}
pub const TOGGLES: [&str; 6] = [
    "Capture the cursor in screenshots",
    "Show a note after copying and saving",
    "Keep the selected area position",
    "Ask where to save each file",
    "Check for updates",
    if cfg!(windows) { "Start with Windows" } else { "Start at login" },
];
/// Which of the switches is "Check for updates".
pub const UPDATES: usize = 4;
/// The Devices row under the folders (sharing between computers). Only where the system has
/// the Devices window: TODO (Mac): switch on when src/mac has one.
pub const DEVICES_ROW: bool = true;
/// The slim panel: only what Skyshot does (the actions), a line about the devices while this
/// computer is in a group, and Settings and Quit. Everything else is in the Settings window
/// (ui/settings.rs). Only where the system has that window: TODO (Mac): switch on when
/// src/mac has one.
pub const SLIM: bool = true;
pub const FOLDERS: [(&str, Icon); 2] = [("Screenshots folder", Icon::Folder), ("Recordings folder", Icon::Video)];
pub const FOLD_H: f32 = 48.0;
pub const THEMES: [&str; 3] = ["Dark", "Light", "OLED"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    Act(usize),
    Toggle(usize),
    /// Opens the folder.
    Folder(usize),
    /// Picks another folder.
    Change(usize),
    /// The shortcut chip of an action: a click changes the shortcut.
    Key(usize),
    /// One of the three themes.
    Theme(usize),
    /// The "Check now" chip on the "Check for updates" row: looks for a newer version at once.
    CheckNow,
    /// The Devices row: opens the Devices window.
    Devices,
    /// Opens the Settings window (the slim panel).
    Settings,
    Install,
    Uninstall,
    Quit,
}

pub fn folder(i: usize) -> std::path::PathBuf {
    if i == 0 {
        output::pictures_dir()
    } else {
        output::videos_dir()
    }
}

/// The text broken into lines of at most `max` design units, at its spaces, at most `lines` of
/// them: what is said in full takes a second line instead of ending in an ellipsis. Only what
/// would need more lines still (a long name) is cut, in its last line.
pub fn wrap(t: &str, max: f32, font: Font, s: f32, lines: usize) -> Vec<String> {
    let wide = |t: &str| text::measure(t, font, s).0 as f32 / s;
    let mut out: Vec<String> = Vec::new();
    let mut words = t.split(' ').peekable();
    let mut line = String::new();
    while let Some(w) = words.next() {
        let longer = if line.is_empty() { w.to_string() } else { format!("{line} {w}") };
        if line.is_empty() || wide(&longer) <= max {
            line = longer;
        } else if out.len() + 1 == lines {
            // (the last line allowed: the rest goes on it, cut)
            line = std::iter::once(longer).chain(words.by_ref().map(str::to_string)).collect::<Vec<_>>().join(" ");
            break;
        } else {
            out.push(std::mem::take(&mut line));
            line = w.to_string();
        }
    }
    out.push(fit_end(&line, max, font, s));
    out
}

/// The start of the text that fits in `max` design units, with an ellipsis after it.
pub fn fit_end(t: &str, max: f32, font: Font, s: f32) -> String {
    if text::measure(t, font, s).0 as f32 / s <= max {
        return t.to_string();
    }
    // (nothing longer than this fits any row; and the longest start that fits is found by
    // halving, not by trying every length: a copied page of text took half a second)
    let chars: Vec<char> = t.chars().take(400).collect();
    let cut = |end: usize| chars[..end].iter().collect::<String>().trim_end().to_string() + "…";
    let fits = |end: usize| text::measure(&cut(end), font, s).0 as f32 / s <= max;
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        String::new()
    } else {
        cut(lo)
    }
}

/// The text that fits in `max` design units with its start and its end, an ellipsis between:
/// for names that differ only at the end ("Studio … Floor A", "Studio … Floor B"). About two
/// fifths of what is kept is the end.
pub fn fit_middle(t: &str, max: f32, font: Font, s: f32) -> String {
    if text::measure(t, font, s).0 as f32 / s <= max {
        return t.to_string();
    }
    let chars: Vec<char> = t.chars().take(400).collect();
    let cut = |n: usize| {
        let tail = n * 2 / 5;
        let head: String = chars[..n - tail].iter().collect();
        let end: String = chars[chars.len() - tail..].iter().collect();
        format!("{}…{}", head.trim_end(), end.trim_start())
    };
    let fits = |n: usize| text::measure(&cut(n), font, s).0 as f32 / s <= max;
    let (mut lo, mut hi) = (0, chars.len().saturating_sub(1));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 { String::new() } else { cut(lo) }
}

/// The end of the path that fits in `max` design units, with an ellipsis in front.
pub fn fit(path: &str, max: f32, s: f32) -> String {
    if text::measure(path, Font::Small, s).0 as f32 / s <= max {
        return path.to_string();
    }
    let chars: Vec<char> = path.chars().collect();
    for start in 1..chars.len() {
        let t: String = std::iter::once('…').chain(chars[start..].iter().copied()).collect();
        if text::measure(&t, Font::Small, s).0 as f32 / s <= max {
            return t;
        }
    }
    String::new()
}

/// The height of the slim panel's line about the devices.
const SLIM_ROW: f32 = 38.0;

/// How many rows the card under the switches has: the folders, and Devices where it is.
fn rows_below() -> usize {
    FOLDERS.len() + DEVICES_ROW as usize
}

/// An action's row with a shortcut too long to stand beside its title: the chip has a line of
/// its own under the description, and only that row is this high.
pub const ACT_TALL: f32 = 72.0;
/// The least room an action's title keeps beside its shortcut chip.
const TITLE_ROOM: f32 = 100.0;

/// An action's row: its top and height, its shortcut chip, and how wide its title and its
/// description may be (they begin `P + 52` from the left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActRow {
    pub y: f32,
    pub h: f32,
    pub chip: [f32; 4],
    pub words: f32,
}

/// The actions' rows for these shortcut chips (`key_labels`), one under the other from
/// `P + HEAD`. Each chip is measured: its row's title and description end 8 units before it.
/// A shortcut so long that less than `TITLE_ROOM` would be left for the title (five keys, say)
/// goes on a line of its own under the description, and its row alone grows; the whole chord
/// stays readable either way. The drawing and the mouse both go by this.
pub fn act_rows(keys: &[String], s: f32) -> Vec<ActRow> {
    let (left, right) = (P + 52.0, W - P - 10.0);
    let mut y = P + HEAD;
    (0..ACTS.len())
        .map(|i| {
            // (7 units inside the chip on each side of its words)
            let kw = keys.get(i).map(|k| text::measure(k, Font::Small, s).0 as f32 / s + 14.0).unwrap_or(0.0);
            let beside = right - kw - 8.0 - left;
            let row = if kw > 0.0 && beside < TITLE_ROOM {
                ActRow { y, h: ACT_TALL, chip: [left, y + 46.0, kw.min(right - left), 20.0], words: right - left }
            } else {
                ActRow { y, h: ACT_H, chip: [right - kw, y + (ACT_H - 20.0) / 2.0, kw, 20.0], words: if kw > 0.0 { beside } else { right - left } }
            };
            y += row.h;
            row
        })
        .collect()
}

/// Every clickable row as (item, [x, y, w, h]) in panel coordinates, and the panel's height.
pub fn layout(s: f32) -> (Vec<(Item, [f32; 4])>, f32) {
    let mut v = Vec::new();
    let rows = act_rows(&key_labels(), s);
    for (i, r) in rows.iter().enumerate() {
        // (the chips first: they lie on their rows and must win the hit test)
        v.push((Item::Key(i), r.chip));
    }
    for (i, r) in rows.iter().enumerate() {
        v.push((Item::Act(i), [P, r.y, W - 2.0 * P, r.h]));
    }
    let mut y = P + HEAD + rows.iter().map(|r| r.h).sum::<f32>() + GAP;
    if SLIM {
        // (the shortcut chips only show the shortcut here: they are changed in Settings)
        v.retain(|(i, _)| !matches!(i, Item::Key(_)));
        if crate::sync::view().in_group {
            v.push((Item::Devices, [P, y, W - 2.0 * P, SLIM_ROW]));
            y += SLIM_ROW + GAP;
        }
        y += P - GAP;
        v.push((Item::Quit, [W - P - 78.0, y + 10.0, 78.0, 32.0]));
        v.push((Item::Settings, [W - P - 78.0 - 8.0 - 100.0, y + 10.0, 100.0, 32.0]));
        return (v, y + FOOT_H);
    }
    // (the chip first: it lies on its row, left of the switch, and must win the hit test)
    let cw = (text::measure("Check now", Font::Small, s).0 as f32 / s).max(text::measure("Checking", Font::Small, s).0 as f32 / s + 16.0) + 14.0;
    v.push((Item::CheckNow, [W - P - 12.0 - 36.0 - 8.0 - cw, y + UPDATES as f32 * TOG_H + (TOG_H - 20.0) / 2.0, cw, 20.0]));
    for i in 0..TOGGLES.len() {
        v.push((Item::Toggle(i), [P, y + i as f32 * TOG_H, W - 2.0 * P, TOG_H]));
    }
    // (the theme row closes the settings card: Dark, Light, OLED side by side)
    let ty = y + TOGGLES.len() as f32 * TOG_H;
    for i in 0..THEMES.len() {
        v.push((Item::Theme(i), [W - P - 12.0 - (THEMES.len() - i) as f32 * 56.0, ty + 7.0, 56.0, TOG_H - 14.0]));
    }
    y += (TOGGLES.len() + 1) as f32 * TOG_H + GAP;
    for i in 0..FOLDERS.len() {
        // (the button first: it lies on its row and must win the hit test)
        v.push((Item::Change(i), [W - P - 10.0 - 68.0, y + i as f32 * FOLD_H + 11.0, 68.0, 26.0]));
        v.push((Item::Folder(i), [P, y + i as f32 * FOLD_H, W - 2.0 * P, FOLD_H]));
    }
    if DEVICES_ROW {
        v.push((Item::Devices, [P, y + FOLDERS.len() as f32 * FOLD_H, W - 2.0 * P, FOLD_H]));
    }
    y += rows_below() as f32 * FOLD_H + P;
    v.push((Item::Quit, [W - P - 78.0, y + 10.0, 78.0, 32.0]));
    // (a Mac app is dragged into Applications: there is nothing to install or remove)
    // (nor for a portable copy: it stays where it is, and its folder is the user's own)
    #[cfg(windows)]
    if config::portable().is_some() {
    } else if !crate::installed() {
        v.push((Item::Install, [W - P - 78.0 - 8.0 - 88.0, y + 10.0, 88.0, 32.0]));
    } else {
        v.push((Item::Uninstall, [W - P - 78.0 - 8.0 - 100.0, y + 10.0, 100.0, 32.0]));
    }
    (v, y + FOOT_H)
}

pub fn toggles() -> [bool; 6] {
    let c = config::get();
    [c.capture_cursor, c.toasts, c.keep_selection, c.ask_save, c.check_updates, crate::autostart_on()]
}

/// The item under a point of the panel's window (in pixels; the window has `M` of room around
/// the panel).
pub fn item_at(s: f32, mx: i32, my: i32) -> Option<Item> {
    let (x, y) = (mx as f32 / s - M, my as f32 / s - M);
    layout(s)
        .0
        .into_iter()
        .find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
        .map(|(i, _)| i)
}

thread_local! {
    /// The part of the panel that does not change while it is open (its shadow and glass, the
    /// footer strip, the header, the cards and their lines), drawn once and kept: a frame of
    /// its motion then draws only the rows over a copy of it.
    static CHROME: std::cell::RefCell<Option<(ChromeKey, Vec<u8>)>> = const { std::cell::RefCell::new(None) };
}

/// What the unchanging part depends on: the size, the scaling, the panel's height, the theme,
/// whether the Devices line has its card, and what is behind the panel (a quick sum of its
/// blurred picture).
type ChromeKey = (i32, i32, u32, u32, u8, bool, u64);

fn chrome_key(lw: i32, lh: i32, s: f32, ph: f32, devices: bool, rows: &[ActRow], bd: Option<&Pixmap>) -> ChromeKey {
    let behind = bd.map(|b| b.data().iter().step_by(61).fold(b.data().len() as u64, |a, &x| a.wrapping_mul(31).wrapping_add(x as u64))).unwrap_or(0);
    // (and where the lines between the actions are: a row grows for a long shortcut)
    let lines = rows.iter().fold(behind, |a, r| a.wrapping_mul(31).wrapping_add(r.y.to_bits() as u64));
    (lw, lh, s.to_bits(), ph.to_bits(), theme(), devices, lines)
}

/// Draws the part of the panel that does not change (see `CHROME`).
fn draw_chrome(buf: &mut [u8], lw: i32, lh: i32, s: f32, ph: f32, devices: bool, rows: &[ActRow], bd: Option<&Pixmap>) {
    let mut labels: Vec<(&str, f32, f32, Font, u32)> = Vec::new();
    let th = |f: Font| text::measure("Ag", f, s).1 as f32 / s;
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        let o = M * s;
        let u = |v: f32| o + v * s;
        // (whole pixels for the bottom edge, so it stays one sharp line at 125 % and 150 %)
        let bottom = u(ph).round();
        glass::panel(&mut pm, bd, o, o, W * s, bottom - o, 12.0 * s, s, 132);

        // The footer: a darker strip that follows the panel's bottom corners.
        let y_foot = ph - FOOT_H;
        {
            let (x0, y0, x1, y1, r) = (u(0.0) + 1.0, u(y_foot).round(), u(W) - 1.0, bottom - 1.0, 11.0 * s);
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
        labels.push((concat!("Skyshot ", env!("CARGO_PKG_VERSION")), P + 10.0, y_foot + (FOOT_H - th(Font::Small)) / 2.0, Font::Small, quiet()));

        // Header: the logo lines up with the icon tiles, the text with the row text.
        draw_logo(&mut pm, u(P + 6.0), u(P + 6.0), 40.0 * s);
        labels.push(("Skyshot", P + 52.0, P + 8.0, Font::Title, ink()));
        labels.push(("Screenshots and screen recording", P + 52.0, P + 29.0, Font::Small, muted()));

        // Cards behind the three groups
        let card = |pm: &mut PixmapMut, y: f32, h: f32| {
            // Both bounds are rounded together so the fill and its one-pixel edge line up.
            let top = u(y).round();
            let height = u(y + h).round() - top;
            fill_rrect(pm, u(P).round(), top, ((W - 2.0 * P) * s).round(), height, 10.0 * s, layer(), la(13));
            stroke_rrect(pm, u(P).round(), top, ((W - 2.0 * P) * s).round(), height, 10.0 * s, 1.0, layer(), la(20));
        };
        let y_act = P + HEAD;
        let acts_h = rows.iter().map(|r| r.h).sum::<f32>();
        let y_tog = y_act + acts_h + GAP;
        let y_fold = y_tog + (TOGGLES.len() + 1) as f32 * TOG_H + GAP;
        card(&mut pm, y_act, acts_h);
        for r in rows.iter().skip(1) {
            fill_rect(&mut pm, u(P + 52.0), u(r.y).round(), (W - 2.0 * P - 52.0) * s, 1.0, layer(), la(16));
        }
        if SLIM {
            if devices {
                card(&mut pm, y_tog, SLIM_ROW);
            }
        } else {
            card(&mut pm, y_tog, (TOGGLES.len() + 1) as f32 * TOG_H);
            card(&mut pm, y_fold, rows_below() as f32 * FOLD_H);
            // The theme row: its label, and the track the three segments lie on.
            let y_theme = y_tog + TOGGLES.len() as f32 * TOG_H;
            labels.push(("Theme", P + 12.0, y_theme + (TOG_H - th(Font::Body)) / 2.0, Font::Body, soft()));
            fill_rrect(&mut pm, u(W - P - 12.0 - THEMES.len() as f32 * 56.0 - 2.0), u(y_theme + 5.0), (THEMES.len() as f32 * 56.0 + 4.0) * s, (TOG_H - 10.0) * s, 8.0 * s, layer(), la(18));
            for i in 1..=TOGGLES.len() {
                fill_rect(&mut pm, u(P + 12.0), u(y_tog + i as f32 * TOG_H).round(), (W - 2.0 * P - 24.0) * s, 1.0, layer(), la(16));
            }
            for i in 1..rows_below() {
                fill_rect(&mut pm, u(P + 52.0), u(y_fold + i as f32 * FOLD_H).round(), (W - 2.0 * P - 52.0) * s, 1.0, layer(), la(16));
            }
        }
    }
    let o = M * s;
    for (t, x, y, font, rgb) in labels {
        text::draw(buf, lw, lh, (o + x * s).round() as i32, (o + y * s).round() as i32, t, font, rgb, 255, s);
    }
}

/// Draws the panel into a premultiplied BGRA buffer of lw x lh pixels (the panel and the room
/// for its shadow). `bd` is the blurred screen behind it.
pub fn render(buf: &mut [u8], lw: i32, lh: i32, s: f32, hover: Option<Item>, bd: Option<&Pixmap>) {
    let (items, ph) = layout(s);
    let keys = key_labels();
    let rows = act_rows(&keys, s);
    let on = toggles();
    let devices = SLIM && items.iter().any(|(it, _)| *it == Item::Devices);
    let key = chrome_key(lw, lh, s, ph, devices, &rows, bd);
    let cached = CHROME.with(|c| match c.borrow().as_ref() {
        Some((k, px)) if *k == key && px.len() == buf.len() => {
            buf.copy_from_slice(px);
            true
        }
        _ => false,
    });
    if !cached {
        buf.fill(0);
        draw_chrome(buf, lw, lh, s, ph, devices, &rows, bd);
        CHROME.with(|c| *c.borrow_mut() = Some((key, buf.to_vec())));
    }
    let path_w = W - 2.0 * P - 52.0 - 68.0 - 26.0;
    let paths: Vec<String> = (0..FOLDERS.len()).map(|i| fit(&folder(i).to_string_lossy(), path_w, s)).collect();
    // (when Skyshot last looked for a newer version: up to the "Check now" chip)
    let chip = items.iter().find(|(it, _)| *it == Item::CheckNow).map(|(_, r)| r[0]).unwrap_or(W - P);
    let update_fit = fit_end(&crate::update::status(), chip - 8.0 - (P + 12.0), Font::Small, s);
    let devices_line = if DEVICES_ROW { fit_end(&crate::ui::devices::summary(&crate::sync::view()), path_w, Font::Small, s) } else { String::new() };
    // An action's title and description stop 8 units short of its shortcut chip, however
    // long the shortcut is (`act_rows`; the slim panel has no chip among its items, so the
    // room used to be taken from the panel's edge and a long shortcut lay over the words).
    let act_text: Vec<(String, String)> = rows.iter().enumerate().map(|(i, r)| (fit_end(ACTS[i].0, r.words, Font::Strong, s), fit_end(ACTS[i].1, r.words, Font::Small, s))).collect();
    // Text is laid on afterwards: (text, x, y, font, colour), in design units.
    let mut labels: Vec<(&str, f32, f32, Font, u32)> = Vec::new();
    let th = |f: Font| text::measure("Ag", f, s).1 as f32 / s;
    let tw = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        let o = M * s;
        let u = |v: f32| o + v * s;
        // A switch at the right of a row.
        let switch = |pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, on: bool| {
            let (sw, sh) = (36.0, 20.0);
            let (sx, sy) = (x + w - 12.0 - sw, y + (h - sh) / 2.0);
            if on {
                fill_rrect(pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, ACCENT, 255);
                fill_circle(pm, u(sx + sw - 10.0), u(sy + 10.0), 6.5 * s, 0xffffff, 255);
            } else {
                fill_rrect(pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, layer(), la(30));
                stroke_rrect(pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, 1.0, layer(), la(36));
                fill_circle(pm, u(sx + 10.0), u(sy + 10.0), 6.0 * s, muted(), 255);
            }
        };
        if SLIM {
            // (the shortcuts show as quiet chips: they are changed in Settings)
            for (k, r) in keys.iter().zip(&rows) {
                let [x, y, kw, kh] = r.chip;
                fill_rrect(&mut pm, u(x), u(y), kw * s, kh * s, 5.0 * s, layer(), la(16));
                labels.push((k.as_str(), x + 7.0, y + (kh - th(Font::Small)) / 2.0, Font::Small, muted()));
            }
        }

        // The row under the mouse: a highlight that glides from row to row. And since when
        // the panel is open, while its rows are still arriving.
        let row = items.iter().find(|(it, _)| hover == Some(*it) && matches!(it, Item::Act(_) | Item::Toggle(_) | Item::Folder(_) | Item::Devices)).map(|(_, r)| *r);
        let (lit, since, hot_of) = MOTION.with(|m| match m.borrow_mut().as_mut() {
            Some(mo) if !crate::ui::anim::reduced() => {
                mo.hot.track(hover);
                let hot = mo.hot;
                match row {
                    Some(r) => {
                        if mo.on.val() <= 0.0 {
                            (mo.y, mo.h) = (crate::ui::anim::Glide::at(r[1]), crate::ui::anim::Glide::at(r[3]));
                        }
                        mo.y.go(r[1], 0.12, true);
                        mo.h.go(r[3], 0.12, true);
                        mo.on.go(1.0, 0.09, true);
                    }
                    None => mo.on.go(0.0, 0.12, true),
                }
                let t = crate::ui::anim::since(mo.opened).as_secs_f32();
                (Some((mo.y.val(), mo.h.val(), mo.on.val())), (t < ARRIVE).then_some(t), Some(hot))
            }
            _ => (row.map(|r| (r[1], r[3], 1.0)), None, None),
        });
        // How lit a button is (`Hot`: its hover fading in and out, its press); without the
        // window's motion, or with less motion, lit or not at once.
        let lit_of = |item: Item| match hot_of {
            Some(h) => h.of(item),
            None => (hover == Some(item)) as u8 as f32,
        };
        if let Some((y, h, on)) = lit.filter(|l| l.2 > 0.01) {
            // (a row held down: its gliding tile firmer)
            let down = row.and(hover).zip(hot_of).map(|(i, h)| h.down_of(i)).unwrap_or(0.0);
            hover_tile(&mut pm, u(P + 2.0), u(y + 2.0), (W - 2.0 * P - 4.0) * s, (h - 4.0) * s, 8.0 * s, crate::ui::anim::lit(on, down), false, false, s);
        }

        for (item, r) in &items {
            let [x, y, w, h] = *r;
            let hot = hover == Some(*item);
            match item {
                Item::Act(i) => {
                    let (_, _, icon, tint) = ACTS[*i];
                    // (the pastels are for dark glass: on the light theme, the same hues darker)
                    let tint = tinted(tint);
                    // (each action a moment after the one above it, rising into its place)
                    let y = y + since.map(|t| (1.0 - crate::ui::anim::ease_out((t - *i as f32 * 0.03) / 0.2)) * 8.0).unwrap_or(0.0);
                    let (title, sub) = (act_text[*i].0.as_str(), act_text[*i].1.as_str());
                    fill_rrect(&mut pm, u(x + 10.0), u(y + 11.0), 32.0 * s, 32.0 * s, 8.0 * s, tint, 46);
                    stroke_rrect(&mut pm, u(x + 10.0), u(y + 11.0), 32.0 * s, 32.0 * s, 8.0 * s, 1.0, tint, 60);
                    draw_icon(&mut pm, icon, u(x + 26.0), u(y + 27.0), 18.0 * s, tint);
                    labels.push((title, x + 52.0, y + 9.0, Font::Strong, ink()));
                    labels.push((sub, x + 52.0, y + 29.0, Font::Small, if hot { muted_hot() } else { muted() }));
                }
                Item::Key(i) => {
                    // The shortcut as a quiet chip; a click on it waits for new keys.
                    let waiting = capturing() == Some(*i);
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 5.0 * s, layer(), la(if waiting { 36 } else { 16 }));
                    if !waiting {
                        hover_tile(&mut pm, u(x), u(y), w * s, h * s, 5.0 * s, lit_of(*item), false, true, s);
                    }
                    if waiting {
                        stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 5.0 * s, 1.0, ACCENT, 255);
                    }
                    labels.push((keys[*i].as_str(), x + 7.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if waiting || hot { ink() } else { muted() }));
                }
                Item::Install => {
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, lit_of(*item), false, true, s);
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, ACCENT, 80);
                    stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, 0x97c0ff, 90);
                    let lw_ = tw("Install", Font::Small);
                    let cx = x + (w - (16.0 + 6.0 + lw_)) / 2.0;
                    draw_icon(&mut pm, Icon::Install, u(cx + 8.0), u(y + h / 2.0), 16.0 * s, ink());
                    labels.push(("Install", cx + 22.0, y + (h - th(Font::Small)) / 2.0, Font::Small, ink()));
                }
                Item::Uninstall => {
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, layer(), la(18));
                    stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, layer(), la(20));
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, lit_of(*item), true, true, s);
                    let lw_ = tw("Uninstall", Font::Small);
                    let cx = x + (w - (16.0 + 6.0 + lw_)) / 2.0;
                    draw_icon(&mut pm, Icon::Trash, u(cx + 8.0), u(y + h / 2.0), 16.0 * s, if hot { lit_ink(true) } else { muted() });
                    labels.push(("Uninstall", cx + 22.0, y + (h - th(Font::Small)) / 2.0, Font::Small, ink()));
                }
                Item::Theme(i) => {
                    // The theme in use is a raised segment in the accent colour.
                    let on = theme() as usize == *i;
                    if on {
                        fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, ACCENT_FILL, 255);
                    } else {
                        hover_tile(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, lit_of(*item), false, true, s);
                    }
                    labels.push((THEMES[*i], x + (w - tw(THEMES[*i], Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if on { 0xffffff } else { soft() }));
                }
                Item::Toggle(i) if *i == UPDATES => {
                    // Two lines: the switch's name, and when Skyshot last looked.
                    labels.push((TOGGLES[*i], x + 12.0, y + 3.0, Font::Body, soft()));
                    labels.push((update_fit.as_str(), x + 12.0, y + 21.0, Font::Small, if crate::update::checking() { tool_ink() } else { muted() }));
                    switch(&mut pm, x, y, w, h, on[*i]);
                }
                Item::Toggle(i) => {
                    labels.push((TOGGLES[*i], x + 12.0, y + (h - th(Font::Body)) / 2.0, Font::Body, soft()));
                    switch(&mut pm, x, y, w, h, on[*i]);
                }
                Item::Folder(i) => {
                    let (title, icon) = FOLDERS[*i];
                    draw_icon(&mut pm, icon, u(x + 26.0), u(y + h / 2.0), 18.0 * s, muted());
                    labels.push((title, x + 52.0, y + 7.0, Font::Body, soft()));
                    labels.push((paths[*i].as_str(), x + 52.0, y + 26.0, Font::Small, if hot { muted_hot() } else { muted() }));
                }
                Item::Devices if SLIM => {
                    // One line: a dot (lit when another computer is connected) and how many.
                    let lit = crate::sync::view().peers.iter().any(|p| p.connected);
                    fill_circle(&mut pm, u(x + 18.0), u(y + h / 2.0), 3.5 * s, if lit { 0x34c759 } else { 0x8e8e93 }, 255);
                    labels.push(("Devices", x + 32.0, y + (h - th(Font::Body)) / 2.0, Font::Body, soft()));
                    let lw_ = tw(devices_line.as_str(), Font::Small);
                    labels.push((devices_line.as_str(), x + w - 12.0 - lw_, y + (h - th(Font::Small)) / 2.0, Font::Small, if hot { muted_hot() } else { muted() }));
                }
                Item::Settings => {
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, layer(), la(18));
                    stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, layer(), la(20));
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, lit_of(*item), false, true, s);
                    let lw_ = tw("Settings", Font::Small);
                    let cx = x + (w - (16.0 + 6.0 + lw_)) / 2.0;
                    draw_icon(&mut pm, Icon::Gear, u(cx + 8.0), u(y + h / 2.0), 16.0 * s, if hot { lit_ink(false) } else { muted() });
                    labels.push(("Settings", cx + 22.0, y + (h - th(Font::Small)) / 2.0, Font::Small, ink()));
                }
                Item::Devices => {
                    draw_icon(&mut pm, Icon::Monitor, u(x + 26.0), u(y + h / 2.0), 18.0 * s, muted());
                    labels.push(("Devices", x + 52.0, y + 7.0, Font::Body, soft()));
                    labels.push((devices_line.as_str(), x + 52.0, y + 26.0, Font::Small, if hot { muted_hot() } else { muted() }));
                    // (a chip that says what a click does, as the folders' Change)
                    let (bw, bx, by) = (68.0, x + w - 10.0 - 68.0, y + 11.0);
                    fill_rrect(&mut pm, u(bx), u(by), bw * s, 26.0 * s, 6.0 * s, layer(), la(18));
                    stroke_rrect(&mut pm, u(bx), u(by), bw * s, 26.0 * s, 6.0 * s, 1.0, layer(), la(22));
                    hover_tile(&mut pm, u(bx), u(by), bw * s, 26.0 * s, 6.0 * s, lit_of(*item), false, true, s);
                    labels.push(("Open", bx + (bw - tw("Open", Font::Small)) / 2.0, by + (26.0 - th(Font::Small)) / 2.0, Font::Small, ink()));
                }
                Item::CheckNow if crate::update::checking() => {
                    // While it looks: a turning arc and "Checking".
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 5.0 * s, layer(), la(16));
                    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
                    let a0 = (t % 900) as f32 / 900.0 * std::f32::consts::TAU;
                    draw_spinner(&mut pm, u(x + 13.0), u(y + h / 2.0), 5.0 * s, a0, (1.6 * s).max(1.0), ACCENT);
                    labels.push(("Checking", x + 23.0, y + (h - th(Font::Small)) / 2.0, Font::Small, muted()));
                }
                Item::CheckNow => {
                    // A quiet chip, as the shortcuts': a click looks for a newer version now.
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 5.0 * s, layer(), la(16));
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 5.0 * s, lit_of(*item), false, true, s);
                    let tx = x + (w - tw("Check now", Font::Small)) / 2.0;
                    labels.push(("Check now", tx, y + (h - th(Font::Small)) / 2.0, Font::Small, if hot { ink() } else { muted() }));
                }
                Item::Change(_) => {
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, layer(), la(18));
                    stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, 1.0, layer(), la(22));
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, lit_of(*item), false, true, s);
                    labels.push(("Change", x + (w - tw("Change", Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, ink()));
                }
                Item::Quit => {
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, layer(), la(18));
                    stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, layer(), la(20));
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, lit_of(*item), true, true, s);
                    let lw_ = tw("Quit", Font::Small);
                    let cx = x + (w - (16.0 + 6.0 + lw_)) / 2.0;
                    draw_icon(&mut pm, Icon::Power, u(cx + 8.0), u(y + h / 2.0), 16.0 * s, if hot { lit_ink(true) } else { muted() });
                    labels.push(("Quit", cx + 22.0, y + (h - th(Font::Small)) / 2.0, Font::Small, ink()));
                }
            }
        }
    }
    let o = M * s;
    for (t, x, y, font, rgb) in labels {
        text::draw(buf, lw, lh, (o + x * s).round() as i32, (o + y * s).round() as i32, t, font, rgb, 255, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shortcut chip of an action is measured, and the action's title and description end
    /// 8 units before it. A shortcut of five keys leaves too little for the title beside it:
    /// its chip gets a line of its own under the description, and only that row grows. The
    /// whole chord is written either way. (A long one used to lie over both lines.)
    /// A text too long for its room goes on a second line at a space; only what would need a
    /// third is cut, in the last line.
    #[test]
    fn a_long_line_wraps_before_it_is_cut() {
        let wide = |t: &str| text::measure(t, Font::Small, 1.0).0 as f32;
        assert_eq!(wrap("Short", 200.0, Font::Small, 1.0, 2), ["Short"]);
        let t = "The printer did not take it";
        let two = wrap(t, wide(t) * 0.6, Font::Small, 1.0, 2);
        assert_eq!(two.len(), 2);
        assert_eq!(two.join(" "), t, "nothing is lost and nothing is cut");
        assert!(two.iter().all(|l| wide(l) <= wide(t) * 0.6));
        let long = wrap("Joined through OFFICE-PC, a very long name of a computer indeed", 90.0, Font::Small, 1.0, 2);
        assert_eq!(long.len(), 2);
        assert!(long[1].ends_with('…') && long.iter().all(|l| wide(l) <= 90.0));
        assert_eq!(wrap(t, 10_000.0, Font::Small, 1.0, 1), [t]);
    }

    #[test]
    fn a_shortcut_chip_never_meets_its_rows_words() {
        let keys: Vec<String> = ["PrtSc", "Shift+PrtSc", "Ctrl+Shift+Alt+Win+PrtSc", "Ctrl+PrtSc", "Ctrl+Shift+PrtSc", "Ctrl+Shift+Alt+Win+Scroll Lock"].iter().map(|k| k.to_string()).collect();
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let wide = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
            let line = text::measure("Ag", Font::Small, s).1 as f32 / s;
            let rows = act_rows(&keys, s);
            assert_eq!(rows.len(), ACTS.len());
            let (left, right) = (P + 52.0, W - P - 10.0);
            let mut y = P + HEAD;
            for (i, r) in rows.iter().enumerate() {
                let [cx, cy, cw, ch] = r.chip;
                assert_eq!(r.y, y, "the rows stand one under the other");
                y += r.h;
                // the chip holds the whole chord with 7 units at each side, inside the card
                assert!((cw - (wide(&keys[i], Font::Small) + 14.0)).abs() < 0.01, "{}: the chip is {cw} wide at {s}", keys[i]);
                assert!(cx >= left - 0.01 && cx + cw <= right + 0.01 && cy >= r.y && cy + ch <= r.y + r.h - 4.0, "{}: {:?} at {s}", keys[i], r.chip);
                // what is written of the title and the description ends where the room ends
                let (title, sub) = (fit_end(ACTS[i].0, r.words, Font::Strong, s), fit_end(ACTS[i].1, r.words, Font::Small, s));
                assert!(wide(&title, Font::Strong) <= r.words && wide(&sub, Font::Small) <= r.words);
                if r.h == ACT_H {
                    // beside the words: 8 units between them and the chip, and room for a title
                    assert!((left + r.words + 8.0 - cx).abs() < 0.01 && r.words >= TITLE_ROOM, "{} at {s}", keys[i]);
                    assert_eq!(cy, r.y + (ACT_H - ch) / 2.0);
                    assert_eq!(title, ACTS[i].0, "the title is whole beside {}", keys[i]);
                } else {
                    // on its own line: under the description, and the words have the whole row
                    assert_eq!(r.h, ACT_TALL);
                    assert!(cy >= r.y + 29.0 + line, "{}: the chip at {cy} lies on the description at {s}", keys[i]);
                    assert_eq!(r.words, right - left);
                    assert_eq!((title.as_str(), sub.as_str()), (ACTS[i].0, ACTS[i].1));
                }
            }
            // only the two long ones grew
            assert_eq!(rows.iter().map(|r| r.h).collect::<Vec<_>>(), [ACT_H, ACT_H, ACT_TALL, ACT_H, ACT_H, ACT_TALL], "at {s}");
        }
        // with the shortcuts a fresh Skyshot has, every title and description is whole
        let fresh: Vec<String> = config::default_hotkeys().iter().map(|h| crate::hotkey_name(*h)).collect();
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            for (i, r) in act_rows(&fresh, s).iter().enumerate() {
                assert_eq!((fit_end(ACTS[i].0, r.words, Font::Strong, s), fit_end(ACTS[i].1, r.words, Font::Small, s)), (ACTS[i].0.to_string(), ACTS[i].1.to_string()), "beside {} at {s}", fresh[i]);
            }
        }
        // with the shortcuts a fresh Skyshot has, no row grows
        let fresh: Vec<String> = ["PrtSc", "Shift+PrtSc", "Alt+PrtSc", "Ctrl+PrtSc", "Ctrl+Shift+T", "Ctrl+Shift+V"].iter().map(|k| k.to_string()).collect();
        assert!(act_rows(&fresh, 1.0).iter().all(|r| r.h == ACT_H));
    }

    #[test]
    fn a_button_fades_in_and_out_and_a_press_is_firmer_at_once() {
        use crate::ui::anim::{test_clock, test_reduced};
        test_clock(Some(60_000_000));
        let mut h: Hot<u8> = Hot::new();
        h.track(Some(1));
        assert_eq!(h.of(1), 0.0, "it fades in, not at once");
        assert!(h.busy());
        test_clock(Some(60_000_000 + 45_000));
        h.track(Some(1));
        assert!((h.of(1) - 0.5).abs() < 0.02, "{}", h.of(1));
        test_clock(Some(60_000_000 + 100_000));
        h.track(Some(1));
        assert_eq!(h.of(1), 1.0);
        assert!(!h.busy());
        // held down: firmer at once; let go: back to its hover in 90 ms
        h.down(Some(1));
        assert_eq!(h.of(1), 1.5);
        h.up();
        assert!(h.busy());
        test_clock(Some(60_000_000 + 200_000));
        assert_eq!(h.of(1), 1.0);
        // held down and the pointer gone off it: it looks up again
        h.down(Some(1));
        h.track(Some(2));
        assert!(h.of(1) <= 1.0, "{}", h.of(1));
        h.up();
        // the one left fades out over 120 ms
        test_clock(Some(60_000_000 + 260_000));
        h.track(Some(2));
        assert!(h.of(1) > 0.0 && h.of(1) < 1.0, "{}", h.of(1));
        test_clock(Some(60_000_000 + 400_000));
        h.track(Some(2));
        assert_eq!(h.of(1), 0.0);
        // with less motion: lit or not at once, and a press does not linger
        test_reduced(Some(true));
        h.track(Some(3));
        assert_eq!(h.of(3), 1.0);
        assert_eq!(h.of(2), 0.0);
        h.down(Some(3));
        h.up();
        assert_eq!(h.of(3), 1.0);
        test_reduced(None);
        test_clock(None);
    }
}
