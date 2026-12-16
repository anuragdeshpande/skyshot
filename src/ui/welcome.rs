//! The first-run welcome as a picture: a few steps, each with a small moving illustration, a
//! title, a line or two and its controls; a footer with the step dots, Back, Skip and Next
//! (docs/DESIGN.md, "The first-run welcome"). The same on every system; the window, the mouse,
//! the keys, "Try it now" and the Mac's permission checks are each system's own
//! (src/win/welcome.rs). What a click on a switch, a theme or the folder does is what the
//! panel's rows do: those parts are the panel's own items (`Item::P`). The step "How should the
//! menu look?" saves its choices as Settings > Menu does (`pick`), and its three small pictures
//! are the program's own toolbar and rings (ui/preview.rs).

// (the permission states are the Mac's; a system without the window yet uses none of this)
#![allow(dead_code)]

use crate::draw::*;
use crate::glass;
use crate::text::{self, Font};
use crate::ui::anim::{ease_out, mix, spring};
use crate::ui::panel::{self, fit, Item as PItem, ACTS, THEMES, TOGGLES, UPDATES};
use crate::ui::preview;
use crate::ui::settings::{FOCUSES, LOOKS, MENUS, MENU_SWITCHES};
use tiny_skia::{FillRule, PathBuilder, Pixmap, PixmapMut, PixmapPaint, Transform};

// Design units (multiplied by the display scaling).
pub const W: f32 = 560.0;
pub const H: f32 = 420.0;
/// Room around the window for its shadow.
pub const M: f32 = 24.0;
/// The part at the top by which the window is moved (the × excepted).
pub const HEAD: f32 = 28.0;
const P: f32 = 24.0;
const ROW: f32 = 42.0;
use crate::ui::settings::{ROW_PAD, SUB_Y, TITLE_Y};
/// The footer's buttons.
const FOOT_Y: f32 = H - 54.0;
const BTN_H: f32 = 32.0;
/// The menu step: its three tiles (the picture in each, and the whole tile), the rows of
/// chips under them and the row of the switch, and how wide a chip of each row is.
const PIC_H: f32 = 80.0;
const TILE_H: f32 = PIC_H + 46.0;
const CHIPS_Y: f32 = 92.0 + TILE_H + 12.0;
const CHIP_ROW: f32 = 36.0;
const FAV_ROW: f32 = 44.0;
const LOOK_CHIP: f32 = 84.0;
const SEE_CHIP: f32 = 76.0;

/// A step's time from which its pictures stand as at their end (the window gives 100 with
/// less motion asked for, and so does a render of the step).
const STILL: f32 = 50.0;

/// Whether this system has the welcome window (src/win/welcome.rs, src/mac/welcome.rs).
pub const HERE: bool = true;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Hello,
    Yours,
    /// The Mac's permissions.
    Access,
    /// "How should the menu look?": the toolbar, one ring or two, and their look.
    Menu,
    Extras,
    Ready,
}

/// The steps in their order. The permissions step only where the system has permissions to
/// give.
pub fn pages() -> &'static [Page] {
    if cfg!(target_os = "macos") {
        &[Page::Hello, Page::Yours, Page::Access, Page::Menu, Page::Extras, Page::Ready]
    } else {
        &[Page::Hello, Page::Yours, Page::Menu, Page::Extras, Page::Ready]
    }
}

/// The permission rows (Mac): name, what it is for, whether Skyshot works without it.
/// (The Mac App Store build asks no Accessibility: a sandboxed app cannot have it, and has
/// nothing that needs it.)
#[cfg(not(feature = "appstore"))]
pub const ACCESS: &[(&str, &str, bool)] = &[
    ("Screen Recording", "Needed: without it nothing can be captured", true),
    ("Accessibility", "Optional: for auto-scroll & click-to-paste", false),
    ("Paste from Other Apps", "For sharing what you copy with your computers", false),
];
#[cfg(feature = "appstore")]
pub const ACCESS: &[(&str, &str, bool)] = &[("Screen Recording", "Needed: without it nothing can be captured", true), ("Paste from Other Apps", "For sharing what you copy with your computers", false)];

/// How a permission stands.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Access {
    Needs,
    Granted,
    /// Granted, but it counts only after Skyshot starts again.
    NeedsRestart,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    /// The × at the top right: closes the welcome, as skipping everything would.
    Close,
    Back,
    /// Goes on without this step (only on steps that may be skipped).
    Skip,
    /// Next, or Done on the last step.
    Next,
    /// "Try it now": the welcome steps aside and the capture opens.
    Try,
    /// A row the panel has: Start with the system, a theme, the screenshots folder, Check for
    /// updates.
    P(PItem),
    /// The "Guide lines" switch.
    Guides,
    /// "Set up now" (true) / "Not now" (false) for more than one computer.
    Devices(bool),
    /// "Open System Settings" on a permission's row (Mac).
    OpenAccess(usize),
    /// "Restart" on a permission's row (Mac).
    Restart(usize),
    /// What shows after an area is chosen: 0 the toolbar, 1 one ring, 2 two rings (`MENUS`).
    Menu(u8),
    /// The look of the menu (`LOOKS`), and how its far side goes see-through (`FOCUSES`).
    Look(u8),
    See(u8),
    /// The "Favourite under the pointer" switch.
    Fav,
}

/// What the window shows at this moment.
#[derive(Clone)]
pub struct View {
    /// Which of `pages()`.
    pub page: usize,
    pub hover: Option<Item>,
    /// How far the hover highlight has faded in, 0 to 1.
    pub hover_a: f32,
    /// Where each switch's knob is, 0 (off) to 1 (on): start with the system, check for
    /// updates, guide lines, favourite under the pointer.
    pub knobs: [f32; 4],
    /// How far the step's content is still shifted to the side (design units, signed): it
    /// slides in from the side it travels from.
    pub slide: f32,
    /// Where the lit step dot is, as a step number that may lie between two steps.
    pub dot: f32,
    /// Seconds since this step came up: its illustration moves by it. (With less motion asked
    /// for, the window gives a large number: everything stands as at its end.)
    pub time: f32,
    /// "Set up now" was chosen for more than one computer.
    pub devices: bool,
    /// The permissions (Mac), and how far each one's check mark has popped, 0 to 1.
    pub access: [Access; 3],
    pub pop: [f32; 3],
    /// Next was pressed on the permissions step without Screen Recording: the line that says
    /// so shows.
    pub warn: bool,
    /// What the keyboard has reached with Tab (Space or Enter then works it), if anything.
    pub focus: Option<Item>,
}

impl View {
    pub fn new() -> View {
        View { page: 0, hover: None, hover_a: 1.0, knobs: knob_targets(), slide: 0.0, dot: 0.0, time: 0.0, devices: false, access: [Access::Needs; 3], pop: [0.0; 3], warn: false, focus: None }
    }

    pub fn current(&self) -> Page {
        pages()[self.page.min(pages().len() - 1)]
    }

    pub fn last(&self) -> bool {
        self.page + 1 >= pages().len()
    }

    /// True while this step's illustration still moves, or a highlight the pointer left still
    /// fades (the window then asks for frames).
    pub fn moving(&self) -> bool {
        if LEFT.with(|l| l.borrow().0.busy()) {
            return true;
        }
        match self.current() {
            Page::Hello => self.time < 1.6,
            Page::Extras | Page::Ready => true,
            Page::Menu => preview::moving(),
            _ => false,
        }
    }
}

thread_local! {
    /// What the pointer last left, fading out while the new one fades in (D02), and the step
    /// it was on (what was left on another step is not drawn on this one).
    static LEFT: std::cell::RefCell<(crate::ui::anim::Leave<Item>, usize)> = const { std::cell::RefCell::new((crate::ui::anim::Leave::new(), 0)) };
}

/// How lit `item` is: the hover's own amount under the pointer; just left, what it still has
/// of its way out (`anim::HOVER_OUT`).
fn hot_in(v: &View, item: Item) -> f32 {
    if v.hover == Some(item) {
        v.hover_a
    } else {
        LEFT.with(|l| l.borrow().0.of(item))
    }
}

/// How the switches stand now: start with the system, check for updates, guide lines,
/// favourite under the pointer.
pub fn switches() -> [bool; 4] {
    let (t, c) = (panel::toggles(), crate::config::get());
    [t[5], t[UPDATES], c.guides, c.menu_fav]
}

pub fn knob_targets() -> [f32; 4] {
    switches().map(|on| if on { 1.0 } else { 0.0 })
}

fn skippable(p: Page) -> bool {
    matches!(p, Page::Yours | Page::Access | Page::Menu | Page::Extras)
}

/// A choice of the menu step is clicked (or worked by the keyboard): it is saved as Settings >
/// Menu saves it, so the next capture, the first one too, opens with it. True when `item` was
/// one of those choices.
pub fn pick(item: Item) -> bool {
    use crate::ui::settings::{pick_menu, toggle_menu_switch, Item as SItem};
    match item {
        Item::Menu(i) => pick_menu(SItem::Menu(i)),
        Item::Look(i) => pick_menu(SItem::Look(i)),
        Item::See(i) => pick_menu(SItem::Focus(i)),
        Item::Fav => toggle_menu_switch(2),
        _ => return false,
    }
    // (the chosen picture shows the change at once: asked here, before the window draws, so
    // that the window already knows it has frames to give)
    preview::play(crate::config::get().capture_menu.min(2));
    true
}

/// What Tab goes through on the step shown: its own parts in their order, then Back, Skip and
/// Next (not the x at the top: Esc is that).
pub fn focusable(v: &View, s: f32) -> Vec<Item> {
    let all: Vec<Item> = items(v, s).into_iter().map(|(i, _)| i).collect();
    let foot = [Item::Back, Item::Skip, Item::Next];
    let mut out: Vec<Item> = all.iter().copied().filter(|i| *i != Item::Close && !foot.contains(i)).collect();
    out.extend(foot.into_iter().filter(|f| all.contains(f)));
    out
}

/// The next part for Tab (Shift+Tab: the one before), round the step.
pub fn focus_step(v: &View, s: f32, back: bool) -> Option<Item> {
    let all = focusable(v, s);
    if all.is_empty() {
        return None;
    }
    let n = all.len();
    let k = match (v.focus.and_then(|f| all.iter().position(|i| *i == f)), back) {
        (None, false) => 0,
        (None, true) => n - 1,
        (Some(i), false) => (i + 1) % n,
        (Some(i), true) => (i + n - 1) % n,
    };
    Some(all[k])
}

/// With the keyboard on one of a row of choices (the menu's tiles, a row of chips, the
/// themes): the choice beside it, `by` to the right (it stops at the row's ends). None
/// anywhere else: there the arrows go through the steps.
pub fn beside(v: &View, by: i32) -> Option<Item> {
    let to = |i: usize, n: usize| (i as i32 + by).clamp(0, n as i32 - 1);
    match v.focus? {
        Item::Menu(i) => Some(Item::Menu(to(i as usize, MENUS.len()) as u8)),
        Item::Look(i) => Some(Item::Look(to(i as usize, LOOKS.len()) as u8)),
        Item::See(i) => Some(Item::See(to(i as usize, FOCUSES.len()) as u8)),
        Item::P(PItem::Theme(i)) => Some(Item::P(PItem::Theme(to(i, THEMES.len()) as usize))),
        _ => None,
    }
}

/// The keys the welcome hears, as each system's window names them to `key`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Esc,
    Tab,
    /// Shift+Tab.
    BackTab,
    Left,
    Right,
    Enter,
    Space,
}

/// What a key asks of the window.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Press {
    Nothing,
    Close,
    /// A step on (1) or back (-1), as Next and Back.
    Step(i32),
    /// As a click on that part.
    Do(Item),
}

/// A key is pressed. Esc closes. Tab and Shift+Tab go through the parts of the step (the
/// place moves in `v.focus`, and a ring is drawn round it); Space or Enter works the part
/// reached, and with none reached Enter goes on. The arrows go through the steps, except on a
/// row of choices, where they move to the choice beside and take it.
pub fn key(v: &mut View, s: f32, k: Key) -> Press {
    match k {
        Key::Esc => Press::Close,
        Key::Tab | Key::BackTab => {
            v.focus = focus_step(v, s, k == Key::BackTab);
            Press::Nothing
        }
        Key::Left | Key::Right => {
            let by = if k == Key::Right { 1 } else { -1 };
            match beside(v, by).filter(|_| v.focus.map(|f| focusable(v, s).contains(&f)).unwrap_or(false)) {
                Some(item) if v.focus == Some(item) => Press::Nothing,
                Some(item) => {
                    v.focus = Some(item);
                    Press::Do(item)
                }
                None => Press::Step(by),
            }
        }
        Key::Enter | Key::Space => match v.focus.filter(|f| focusable(v, s).contains(f)) {
            Some(Item::Next) | Some(Item::Skip) => Press::Step(1),
            Some(Item::Back) => Press::Step(-1),
            Some(item) => Press::Do(item),
            None if k == Key::Enter => Press::Step(1),
            None => Press::Nothing,
        },
    }
}

const NEXT_W: f32 = 92.0;
const SMALL_W: f32 = 68.0;

/// Every clickable part as (item, [x, y, w, h]) in design units.
pub fn items(v: &View, s: f32) -> Vec<(Item, [f32; 4])> {
    let chip = |label: &str| text::measure(label, Font::Small, s).0 as f32 / s + 16.0;
    let page = v.current();
    let mut out = vec![(Item::Close, [W - 16.0 - 28.0, 12.0, 28.0, 28.0])];
    let mut x = W - P - NEXT_W;
    out.push((Item::Next, [x, FOOT_Y, NEXT_W, BTN_H]));
    if skippable(page) {
        x -= 8.0 + SMALL_W;
        out.push((Item::Skip, [x, FOOT_Y, SMALL_W, BTN_H]));
    }
    if v.page > 0 {
        x -= 8.0 + SMALL_W;
        out.push((Item::Back, [x, FOOT_Y, SMALL_W, BTN_H]));
    }
    let cw = W - 2.0 * P;
    match page {
        Page::Hello => {
            let w = chip("Try it now") + 36.0;
            out.push((Item::Try, [(W - w) / 2.0, 300.0, w, 34.0]));
        }
        Page::Yours => {
            out.push((Item::P(PItem::Toggle(5)), [P, 92.0, cw, ROW]));
            let tw = (cw - 2.0 * 12.0) / 3.0;
            for i in 0..THEMES.len() {
                out.push((Item::P(PItem::Theme(i)), [P + i as f32 * (tw + 12.0), 148.0, tw, 104.0]));
            }
            out.push((Item::P(PItem::Change(0)), [P + cw - 12.0 - 72.0, 266.0 + 12.0, 72.0, 26.0]));
        }
        Page::Access => {
            for (i, a) in v.access.iter().enumerate().take(ACCESS.len()) {
                let y = 92.0 + i as f32 * 62.0;
                match a {
                    Access::Needs => {
                        let w = chip("Open System Settings") + 8.0;
                        out.push((Item::OpenAccess(i), [P + cw - 12.0 - w, y + 17.0, w, 28.0]));
                    }
                    Access::NeedsRestart => {
                        let w = chip("Restart") + 12.0;
                        out.push((Item::Restart(i), [P + cw - 12.0 - w, y + 17.0, w, 28.0]));
                    }
                    Access::Granted => {}
                }
            }
        }
        Page::Menu => {
            let tw = (cw - 2.0 * 12.0) / 3.0;
            for i in 0..MENUS.len() {
                out.push((Item::Menu(i as u8), [P + i as f32 * (tw + 12.0), 92.0, tw, TILE_H]));
            }
            // (the chips of a row end at the card's right edge, as in Settings)
            for (k, n, w) in [(0, LOOKS.len(), LOOK_CHIP), (1, FOCUSES.len(), SEE_CHIP)] {
                for i in 0..n {
                    let item = if k == 0 { Item::Look(i as u8) } else { Item::See(i as u8) };
                    out.push((item, [P + cw - 12.0 - (n - i) as f32 * w, CHIPS_Y + k as f32 * CHIP_ROW + 6.0, w, CHIP_ROW - 12.0]));
                }
            }
            out.push((Item::Fav, [P, CHIPS_Y + 2.0 * CHIP_ROW, cw, FAV_ROW]));
        }
        Page::Extras => {
            let (a, b) = (chip("Set up now") + 8.0, chip("Not now") + 8.0);
            out.push((Item::Devices(true), [P + cw - 12.0 - b - a, 92.0 + 12.0, a, 26.0]));
            out.push((Item::Devices(false), [P + cw - 12.0 - b, 92.0 + 12.0, b, 26.0]));
            if crate::ui::store_copy() {
                out.push((Item::Guides, [P, 142.0, cw, ROW]));
            } else {
                out.push((Item::P(PItem::Toggle(UPDATES)), [P, 142.0, cw, 48.0]));
                out.push((Item::Guides, [P, 190.0, cw, ROW]));
            }
        }
        Page::Ready => {}
    }
    out
}

/// The logo, wiped in from its lower left to its upper right as `t` goes from 0 to 1.
fn logo_in(pm: &mut PixmapMut, x: f32, y: f32, size: f32, t: f32) {
    if t >= 1.0 {
        draw_logo(pm, x, y, size);
        return;
    }
    let n = size.ceil().max(1.0) as u32;
    let Some(mut tmp) = Pixmap::new(n, n) else { return };
    draw_logo(&mut tmp.as_mut(), 0.0, 0.0, size);
    let reach = t * 1.35;
    for (i, px) in tmp.data_mut().chunks_exact_mut(4).enumerate() {
        let (cx, cy) = ((i as u32 % n) as f32, (i as u32 / n) as f32);
        let along = (cx + (n as f32 - cy)) / (2.0 * n as f32);
        let k = ((reach - along) / 0.35).clamp(0.0, 1.0);
        if k < 1.0 {
            for c in px.iter_mut() {
                *c = (*c as f32 * k) as u8;
            }
        }
    }
    pm.draw_pixmap(x.round() as i32, y.round() as i32, tmp.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
}

/// A small picture of the panel in one of the themes (for choosing the theme).
fn theme_preview(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, s: f32, theme: usize) {
    let (bg, fg, line): (u32, u32, u8) = match theme {
        0 => (0x2c2e35, 0xffffff, 38),
        1 => (0xf1f2f5, 0x1c1e24, 34),
        _ => (0x000000, 0xffffff, 44),
    };
    fill_rrect(pm, x, y, w, h, 7.0 * s, bg, 255);
    stroke_rrect(pm, x, y, w, h, 7.0 * s, 1.0, 0x808080, 90);
    fill_circle(pm, x + 12.0 * s, y + 11.0 * s, 4.0 * s, ACCENT, 255);
    fill_rrect(pm, x + 21.0 * s, y + 8.5 * s, w * 0.34, 5.0 * s, 2.5 * s, fg, 200);
    for i in 0..3 {
        let ry = y + (22.0 + i as f32 * 11.0) * s;
        fill_rrect(pm, x + 8.0 * s, ry, 7.0 * s, 7.0 * s, 2.0 * s, [0x7dacff, 0xb6a3ff, 0xf6809e][i], 230);
        fill_rrect(pm, x + 20.0 * s, ry + 1.5 * s, w * [0.5, 0.38, 0.44][i], 4.0 * s, 2.0 * s, fg, line * 3);
    }
}

/// Draws the window into a premultiplied BGRA buffer of lw x lh pixels (the window and the
/// room for its shadow). `bd` is the blurred screen behind it.
pub fn draw(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, bd: Option<&Pixmap>) {
    buf.fill(0);
    LEFT.with(|l| {
        let (left, page) = &mut *l.borrow_mut();
        if *page != v.page {
            left.clear();
            *page = v.page;
        }
        left.track(v.hover, v.hover_a);
    });
    let its = items(v, s);
    let page = v.current();
    // (the small pictures of the menu step are kept only while that step shows)
    if page != Page::Menu {
        preview::leave();
    }
    // Text is laid on afterwards: (text, x, y, font, colour, alpha), in design units.
    let mut labels: Vec<(String, f32, f32, Font, u32, u8)> = Vec::new();
    let mut big: Vec<(String, f32, f32, f32, u32)> = Vec::new();
    let th = |f: Font| text::measure("Ag", f, s).1 as f32 / s;
    let tw = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
    let bw = |t: &str, px: f32| text::measure_px(t, px * s).0 as f32 / s;
    let keys = panel::key_labels();
    let dx = v.slide;
    let cw = W - 2.0 * P;
    let t = v.time;
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        let o = M * s;
        let u = |x: f32| o + x * s;
        let bottom = u(H).round();
        glass::panel(&mut pm, bd, o, o, W * s, bottom - o, 16.0 * s, s, 132);

        hover_tile(&mut pm, u(W - 16.0 - 28.0), u(12.0), 28.0 * s, 28.0 * s, 7.0 * s, hot_in(v, Item::Close), true, true, s);
        draw_icon(&mut pm, Icon::Close, u(W - 16.0 - 14.0), u(26.0), crate::draw::CLOSE_GLYPH * s, crate::draw::close_ink(v.hover == Some(Item::Close)));

        let card = |pm: &mut PixmapMut, y: f32, h: f32| {
            let top = u(y).round();
            let height = u(y + h).round() - top;
            fill_rrect(pm, u(P + dx).round(), top, (cw * s).round(), height, 10.0 * s, layer(), la(13));
            stroke_rrect(pm, u(P + dx).round(), top, (cw * s).round(), height, 10.0 * s, 1.0, layer(), la(20));
        };
        let line = |pm: &mut PixmapMut, y: f32| fill_rect(pm, u(P + dx + 12.0), u(y).round(), (cw - 24.0) * s, 1.0, layer(), la(16));
        let switch = |pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, k: f32| {
            let (sw, sh) = (36.0, 20.0);
            let (sx, sy) = (x + w - 12.0 - sw, y + (h - sh) / 2.0);
            fill_rrect(pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, layer(), la(30));
            stroke_rrect(pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, 1.0, layer(), (la(36) as f32 * (1.0 - k)) as u8);
            fill_rrect(pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, ACCENT, (255.0 * k) as u8);
            let kx = mix(sx + 10.0, sx + sw - 10.0, k);
            fill_circle(pm, u(kx), u(sy + 10.0), mix(6.0, 6.5, k) * s, muted(), 255);
            fill_circle(pm, u(kx), u(sy + 10.0), mix(6.0, 6.5, k) * s, 0xffffff, (255.0 * k) as u8);
        };
        let button = |pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, hot: f32| {
            fill_rrect(pm, u(x), u(y), w * s, h * s, 7.0 * s, layer(), la(18));
            hover_tile(pm, u(x), u(y), w * s, h * s, 7.0 * s, hot, false, true, s);
            stroke_rrect(pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, layer(), la(22));
        };
        let accent = |pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, hot: f32| {
            hover_tile(pm, u(x), u(y), w * s, h * s, 8.0 * s, hot, false, true, s);
            fill_rrect(pm, u(x), u(y), w * s, h * s, 8.0 * s, ACCENT_FILL, 255);
            if hot > 0.0 {
                fill_rrect(pm, u(x), u(y), w * s, h * s, 8.0 * s, 0xffffff, (FILL_LIT as f32 * hot) as u8);
            }
        };
        let hot_of = |item: Item| hot_in(v, item);
        let rect_of = |item: Item| its.iter().find(|(i, _)| *i == item).map(|(_, r)| [r[0] + dx, r[1], r[2], r[3]]);

        // The step's title and line (the first and the last step are centred pictures).
        let head = match page {
            Page::Yours => Some(("Make it yours", "Three things worth setting. All of them are in Settings later.")),
            Page::Access => Some(("Permissions", "macOS asks before an app may see the screen. Grant them in System Settings.")),
            Page::Menu => Some(("How should the menu look?", "It shows once an area is chosen. You can change it later in Settings > Appearance.")),
            Page::Extras => Some(("Extras", "Optional. Skip, and they stay as they are.")),
            _ => None,
        };
        if let Some((title, sub)) = head {
            big.push((title.into(), P + dx + 2.0, 26.0, 22.0, ink()));
            labels.push((sub.into(), P + dx + 2.0, 60.0, Font::Body, muted(), 255));
        }

        match page {
            Page::Hello => {
                let size = 84.0;
                logo_in(&mut pm, u((W - size) / 2.0 + dx), u(36.0), size * s, ease_out(t / 0.9));
                let title = "Welcome to Skyshot";
                big.push((title.into(), (W - bw(title, 24.0)) / 2.0 + dx, 136.0, 24.0, ink()));
                let sub = "Screenshots and screen recording, one shortcut away.";
                labels.push((sub.into(), (W - tw(sub, Font::Body)) / 2.0 + dx, 172.0, Font::Body, muted(), 255));
                // The main shortcut as a large key, which rises into place.
                let k = ease_out((t - 0.45) / 0.3);
                let key = keys.first().cloned().unwrap_or_default();
                let kw = bw(&key, 18.0) + 36.0;
                let (kx, ky) = ((W - kw) / 2.0 + dx, 210.0 + (1.0 - k) * 8.0);
                let a = |x: u8| (x as f32 * k) as u8;
                fill_rrect(&mut pm, u(kx), u(ky + 3.0), kw * s, 44.0 * s, 10.0 * s, 0x000000, a(50));
                fill_rrect(&mut pm, u(kx), u(ky), kw * s, 44.0 * s, 10.0 * s, layer(), a(la(34)));
                stroke_rrect(&mut pm, u(kx), u(ky), kw * s, 44.0 * s, 10.0 * s, 1.0, layer(), a(la(60)));
                if k > 0.5 {
                    big.push((key, kx + 18.0, ky + 10.0, 18.0, ink()));
                }
                let hint = "Press it any time to choose an area of the screen";
                labels.push((hint.into(), (W - tw(hint, Font::Small)) / 2.0 + dx, 266.0, Font::Small, faint(), (255.0 * k) as u8));
                if let Some([x, y, w, h]) = rect_of(Item::Try) {
                    button(&mut pm, x, y, w, h, hot_of(Item::Try));
                    let lw_ = tw("Try it now", Font::Small) + 22.0;
                    draw_icon(&mut pm, Icon::Area, u(x + (w - lw_) / 2.0 + 8.0), u(y + h / 2.0), 16.0 * s, ACCENT);
                    labels.push(("Try it now".into(), x + (w - lw_) / 2.0 + 22.0, y + (h - th(Font::Small)) / 2.0, Font::Small, ink(), 255));
                }
            }
            Page::Yours => {
                card(&mut pm, 92.0, ROW);
                if let Some([x, y, w, h]) = rect_of(Item::P(PItem::Toggle(5))) {
                    let hot = hot_of(Item::P(PItem::Toggle(5)));
                    hover_tile(&mut pm, u(x + 4.0), u(y + ROW_PAD), (w - 8.0) * s, (h - 2.0 * ROW_PAD) * s, 7.0 * s, hot, false, false, s);
                    if crate::config::portable().is_some() {
                        // (a portable copy: off until it is switched on, and it says that this
                        // is kept on this PC, not in its folder)
                        labels.push((TOGGLES[5].into(), x + 12.0, y + TITLE_Y, Font::Body, soft(), 255));
                        labels.push((crate::ui::settings::THIS_PC.into(), x + 12.0, y + SUB_Y, Font::Small, muted(), 255));
                    } else {
                        labels.push((TOGGLES[5].into(), x + 12.0, y + (h - th(Font::Body)) / 2.0, Font::Body, soft(), 255));
                    }
                    switch(&mut pm, x, y, w, h, v.knobs[0]);
                }
                for i in 0..THEMES.len() {
                    let item = Item::P(PItem::Theme(i));
                    let Some([x, y, w, h]) = rect_of(item) else { continue };
                    let chosen = theme() as usize == i;
                    let hot = hot_of(item);
                    // (the chosen one is lifted)
                    let y = if chosen { y - 4.0 } else { y - 2.0 * hot };
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 10.0 * s, layer(), la(13) + (la(10) as f32 * hot) as u8);
                    if chosen {
                        stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 10.0 * s, (1.5 * s).max(1.0), ACCENT, 255);
                    } else {
                        stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 10.0 * s, 1.0, layer(), la(20));
                    }
                    theme_preview(&mut pm, u(x + 10.0), u(y + 10.0), (w - 20.0) * s, 58.0 * s, s, i);
                    labels.push((THEMES[i].into(), x + (w - tw(THEMES[i], Font::Small)) / 2.0, y + 76.0, Font::Small, if chosen { ink() } else { soft() }, 255));
                }
                card(&mut pm, 266.0, 50.0);
                draw_icon(&mut pm, Icon::Folder, u(P + dx + 26.0), u(266.0 + 25.0), 18.0 * s, muted());
                labels.push((panel::FOLDERS[0].0.into(), P + dx + 50.0, 266.0 + 8.0, Font::Body, soft(), 255));
                labels.push((fit(&panel::folder(0).to_string_lossy(), cw - 50.0 - 72.0 - 30.0, s), P + dx + 50.0, 266.0 + 27.0, Font::Small, muted(), 255));
                if let Some([x, y, w, h]) = rect_of(Item::P(PItem::Change(0))) {
                    button(&mut pm, x, y, w, h, hot_of(Item::P(PItem::Change(0))));
                    labels.push(("Change".into(), x + (w - tw("Change", Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, ink(), 255));
                }
            }
            Page::Access => {
                card(&mut pm, 92.0, ACCESS.len() as f32 * 62.0);
                for (i, (name, what, _)) in ACCESS.iter().enumerate() {
                    let y = 92.0 + i as f32 * 62.0;
                    if i > 0 {
                        line(&mut pm, y);
                    }
                    labels.push(((*name).into(), P + dx + 14.0, y + 12.0, Font::Body, soft(), 255));
                    labels.push(((*what).into(), P + dx + 14.0, y + 33.0, Font::Small, muted(), 255));
                    match v.access[i] {
                        Access::Granted => {
                            // (the green check pops: from 60 %, a little past, and back)
                            let k = mix(0.6, 1.0, spring(v.pop[i]));
                            let (cx, cy) = (P + dx + cw - 30.0, y + 31.0);
                            fill_circle(&mut pm, u(cx), u(cy), 11.0 * k * s, 0x34c759, 255);
                            draw_icon(&mut pm, Icon::Check, u(cx), u(cy), 14.0 * k * s, 0xffffff);
                        }
                        Access::Needs => {
                            if let Some([x, y, w, h]) = rect_of(Item::OpenAccess(i)) {
                                button(&mut pm, x, y, w, h, hot_of(Item::OpenAccess(i)));
                                let l = "Open System Settings";
                                labels.push((l.into(), x + (w - tw(l, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, ink(), 255));
                            }
                        }
                        Access::NeedsRestart => {
                            if let Some([x, y, w, h]) = rect_of(Item::Restart(i)) {
                                accent(&mut pm, x, y, w, h, hot_of(Item::Restart(i)));
                                labels.push(("Restart".into(), x + (w - tw("Restart", Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, 0xffffff, 255));
                                let l = "Granted: restart Skyshot";
                                labels.push((l.into(), x - 10.0 - tw(l, Font::Small), y + (h - th(Font::Small)) / 2.0, Font::Small, 0x34c759, 255));
                            }
                        }
                    }
                }
                if v.warn {
                    labels.push(("Skyshot cannot capture without Screen Recording. Press Next again to go on anyway.".into(), P + dx + 2.0, 92.0 + 3.0 * 62.0 + 12.0, Font::Small, 0xff9f0a, 255));
                }
            }
            Page::Menu => {
                let c = crate::config::get();
                let chosen = c.capture_menu.min(2);
                let over = match v.hover {
                    Some(Item::Menu(i)) => Some(i),
                    _ => None,
                };
                preview::sync(over, chosen, t, t >= STILL);
                // The three choices: a tile each, with the program's own toolbar or ring over
                // a made-up screen, and its name. The chosen one is lifted, as the themes are.
                for i in 0..MENUS.len() {
                    let item = Item::Menu(i as u8);
                    let Some([x, y, w, h]) = rect_of(item) else { continue };
                    let on = chosen as usize == i;
                    let hot = hot_of(item);
                    let y = if on { y - 4.0 } else { y - 2.0 * hot };
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 10.0 * s, layer(), la(13) + (la(10) as f32 * hot) as u8);
                    if on {
                        stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 10.0 * s, (1.5 * s).max(1.0), ACCENT, 255);
                    } else {
                        stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 10.0 * s, 1.0, layer(), la(20));
                    }
                    // (the picture lies on whole pixels: it is a picture, not a shape)
                    let (px, py) = (u(x + 10.0).round(), u(y + 10.0).round());
                    let (pw, ph) = (((w - 20.0) * s).round(), (PIC_H * s).round());
                    preview::show(&mut pm, i as u8, px as i32, py as i32, pw as i32, ph as i32, 7.0 * s, s);
                    stroke_rrect(&mut pm, px, py, pw, ph, 7.0 * s, 1.0, 0x808080, 90);
                    labels.push((MENUS[i].into(), x + (w - tw(MENUS[i], Font::Small)) / 2.0, y + 10.0 + PIC_H + 8.0, Font::Small, if on { ink() } else { soft() }, 255));
                }
                // Under them, what matters most for any of the three: the look, the far side,
                // the favourite. Rows as on Settings > Menu.
                card(&mut pm, CHIPS_Y, 2.0 * CHIP_ROW + FAV_ROW);
                for (k, (label, n, w)) in [("Look", LOOKS.len(), LOOK_CHIP), ("See-through", FOCUSES.len(), SEE_CHIP)].into_iter().enumerate() {
                    let y = CHIPS_Y + k as f32 * CHIP_ROW;
                    if k > 0 {
                        line(&mut pm, y);
                    }
                    labels.push((label.into(), P + dx + 12.0, y + (CHIP_ROW - th(Font::Body)) / 2.0, Font::Body, soft(), 255));
                    // (the track of the row's chips)
                    fill_rrect(&mut pm, u(P + dx + cw - 12.0 - n as f32 * w - 2.0), u(y + 4.0), (n as f32 * w + 4.0) * s, (CHIP_ROW - 8.0) * s, 8.0 * s, layer(), la(18));
                    for i in 0..n as u8 {
                        let (item, on, name) = if k == 0 { (Item::Look(i), c.menu_look.min(1) == i, LOOKS[i as usize]) } else { (Item::See(i), c.menu_focus.min(3) == i, FOCUSES[i as usize]) };
                        let Some([x, y, w, h]) = rect_of(item) else { continue };
                        if on {
                            fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, ACCENT_FILL, 255);
                        } else {
                            hover_tile(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, hot_of(item), false, true, s);
                        }
                        labels.push((name.into(), x + (w - tw(name, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if on { 0xffffff } else { soft() }, 255));
                    }
                }
                if let Some([x, y, w, h]) = rect_of(Item::Fav) {
                    line(&mut pm, y);
                    hover_tile(&mut pm, u(x + 4.0), u(y + ROW_PAD), (w - 8.0) * s, (h - 2.0 * ROW_PAD) * s, 7.0 * s, hot_of(Item::Fav), false, false, s);
                    let (title, sub) = MENU_SWITCHES[2];
                    labels.push((title.into(), x + 12.0, y + TITLE_Y, Font::Body, soft(), 255));
                    labels.push((sub.into(), x + 12.0, y + SUB_Y, Font::Small, muted(), 255));
                    switch(&mut pm, x, y, w, h, v.knobs[3]);
                }
            }
            Page::Extras => {
                // (a Store copy has no updates row: the Store keeps it up to date)
                let updates_row = if crate::ui::store_copy() { 0.0 } else { 48.0 };
                card(&mut pm, 92.0, 50.0 + updates_row + ROW);
                // More than one computer: two chips, the chosen one coloured.
                draw_icon(&mut pm, Icon::Monitor, u(P + dx + 24.0), u(92.0 + 25.0), 17.0 * s, muted());
                labels.push(("Use Skyshot on more than one computer?".into(), P + dx + 44.0, 92.0 + 8.0, Font::Body, soft(), 255));
                labels.push(("What you copy reaches your other computers".into(), P + dx + 44.0, 92.0 + 27.0, Font::Small, muted(), 255));
                for (b, label) in [(true, "Set up now"), (false, "Not now")] {
                    let Some([x, y, w, h]) = rect_of(Item::Devices(b)) else { continue };
                    let hot = hot_of(Item::Devices(b));
                    if v.devices == b {
                        fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, ACCENT_FILL, 255);
                    } else {
                        fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, layer(), la(14) + ((la(36) - la(14)) as f32 * hot) as u8);
                    }
                    labels.push((label.into(), x + (w - tw(label, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if v.devices == b { 0xffffff } else { soft() }, 255));
                }
                for (item, k, title, sub) in [
                    (Item::P(PItem::Toggle(UPDATES)), v.knobs[1], TOGGLES[UPDATES], "Asks GitHub for the newest version. Nothing about you is sent."),
                    (Item::Guides, v.knobs[2], "Guide lines and a magnifier while selecting", ""),
                ] {
                    let Some([x, y, w, h]) = rect_of(item) else { continue };
                    line(&mut pm, y);
                    let hot = hot_of(item);
                    hover_tile(&mut pm, u(x + 4.0), u(y + ROW_PAD), (w - 8.0) * s, (h - 2.0 * ROW_PAD) * s, 7.0 * s, hot, false, false, s);
                    if sub.is_empty() {
                        labels.push((title.into(), x + 12.0, y + (h - th(Font::Body)) / 2.0, Font::Body, soft(), 255));
                    } else {
                        labels.push((title.into(), x + 12.0, y + TITLE_Y, Font::Body, soft(), 255));
                        labels.push((sub.into(), x + 12.0, y + SUB_Y, Font::Small, muted(), 255));
                    }
                    switch(&mut pm, x, y, w, h, k);
                }
                // A small picture of the guide lines: they follow a pointer that wanders. They
                // fade with their switch.
                let (bx, by, bw_, bh) = (P + dx, 196.0 + updates_row, cw, 100.0);
                fill_rrect(&mut pm, u(bx), u(by), bw_ * s, bh * s, 10.0 * s, 0x000000, la(40));
                stroke_rrect(&mut pm, u(bx), u(by), bw_ * s, bh * s, 10.0 * s, 1.0, layer(), la(18));
                // (a few quiet shapes, as a page behind)
                for (i, (rx, rw)) in [(18.0, 150.0), (18.0, 220.0), (18.0, 110.0)].iter().enumerate() {
                    fill_rrect(&mut pm, u(bx + rx), u(by + 18.0 + i as f32 * 14.0), rw * s, 6.0 * s, 3.0 * s, layer(), la(22));
                }
                fill_rrect(&mut pm, u(bx + bw_ - 170.0), u(by + 16.0), 150.0 * s, 68.0 * s, 6.0 * s, layer(), la(14));
                let (px, py) = (bx + bw_ / 2.0 + (bw_ / 2.0 - 60.0) * (t * 0.55).sin(), by + bh / 2.0 + (bh / 2.0 - 24.0) * (t * 0.85 + 1.0).sin());
                let ga = (190.0 * v.knobs[2]) as u8;
                if ga > 0 {
                    let (dash, gap) = (5.0f32, 4.0f32);
                    let mut x = bx + 6.0;
                    while x < bx + bw_ - 6.0 {
                        fill_rect(&mut pm, u(x), u(py).round(), dash.min(bx + bw_ - 6.0 - x) * s, 1.0_f32.max(s.round()), 0xffffff, ga);
                        x += dash + gap;
                    }
                    let mut y = by + 6.0;
                    while y < by + bh - 6.0 {
                        fill_rect(&mut pm, u(px).round(), u(y), 1.0_f32.max(s.round()), dash.min(by + bh - 6.0 - y) * s, 0xffffff, ga);
                        y += dash + gap;
                    }
                }
                // (the pointer)
                let mut pb = PathBuilder::new();
                pb.move_to(u(px), u(py));
                pb.line_to(u(px), u(py + 13.0));
                pb.line_to(u(px + 3.6), u(py + 9.6));
                pb.line_to(u(px + 9.4), u(py + 9.4));
                pb.close();
                if let Some(p) = pb.finish() {
                    pm.fill_path(&p, &paint(0xffffff, 255), FillRule::Winding, Transform::identity(), None);
                    let mut st = tiny_skia::Stroke::default();
                    st.width = 1.0;
                    pm.stroke_path(&p, &paint(0x000000, 200), &st, Transform::identity(), None);
                }
            }
            Page::Ready => {
                // A piece of the taskbar (the menu bar on a Mac) with Skyshot's icon, which
                // pulses once every few seconds.
                let mac = cfg!(target_os = "macos");
                let (bx, by, bw_, bh) = ((W - 300.0) / 2.0 + dx, 22.0, 300.0, 44.0);
                fill_rrect(&mut pm, u(bx), u(by), bw_ * s, bh * s, 10.0 * s, 0x000000, la(60));
                stroke_rrect(&mut pm, u(bx), u(by), bw_ * s, bh * s, 10.0 * s, 1.0, layer(), la(22));
                for i in 0..4 {
                    fill_rrect(&mut pm, u(bx + 16.0 + i as f32 * 26.0), u(by + 14.0), 16.0 * s, 16.0 * s, 4.0 * s, layer(), la(26));
                }
                fill_rrect(&mut pm, u(bx + bw_ - 64.0), u(by + 14.0), 48.0 * s, 6.0 * s, 3.0 * s, layer(), la(30));
                fill_rrect(&mut pm, u(bx + bw_ - 52.0), u(by + 25.0), 36.0 * s, 5.0 * s, 2.5 * s, layer(), la(20));
                let (ix, iy) = (bx + bw_ - 96.0, by + bh / 2.0);
                let ph = (t % 3.0) / 1.1;
                if ph < 1.0 {
                    let k = ease_out(ph);
                    stroke_circle(&mut pm, u(ix), u(iy), (12.0 + 16.0 * k) * s, (1.5 * s).max(1.0), ACCENT, (220.0 * (1.0 - k)) as u8);
                }
                fill_circle(&mut pm, u(ix), u(iy), 14.0 * s, ACCENT, 46);
                draw_logo(&mut pm, u(ix - 10.0), u(iy - 10.0), 20.0 * s);
                let title = if mac { "Skyshot is in the menu bar" } else { "Skyshot is in the tray" };
                big.push((title.into(), (W - bw(title, 22.0)) / 2.0 + dx, 80.0, 22.0, ink()));
                let sub = if mac { "Click its icon for the panel and Settings." } else { "Right-click its icon for the panel and Settings." };
                labels.push((sub.into(), (W - tw(sub, Font::Body)) / 2.0 + dx, 111.0, Font::Body, muted(), 255));
                // (six rows: lower each than the panel's, so that they end well above the
                // buttons at the foot)
                let (top, row) = (136.0, 35.0);
                card(&mut pm, top, ACTS.len() as f32 * row);
                for (i, (name, what, icon, tint)) in ACTS.iter().enumerate() {
                    let y = top + i as f32 * row;
                    if i > 0 {
                        line(&mut pm, y);
                    }
                    let tint = tinted(*tint);
                    fill_rrect(&mut pm, u(P + dx + 12.0), u(y + 3.5), 28.0 * s, 28.0 * s, 7.0 * s, tint, 46);
                    draw_icon(&mut pm, *icon, u(P + dx + 26.0), u(y + 17.5), 16.0 * s, tint);
                    labels.push(((*name).into(), P + dx + 50.0, y + 1.0, Font::Body, soft(), 255));
                    labels.push(((*what).into(), P + dx + 50.0, y + 18.5, Font::Small, muted(), 255));
                    if let Some(k) = keys.get(i) {
                        let kw = tw(k, Font::Small) + 16.0;
                        let (x, ky) = (P + dx + cw - 12.0 - kw, y + 6.5);
                        fill_rrect(&mut pm, u(x), u(ky), kw * s, 22.0 * s, 6.0 * s, layer(), la(18));
                        stroke_rrect(&mut pm, u(x), u(ky), kw * s, 22.0 * s, 6.0 * s, 1.0, layer(), la(24));
                        labels.push((k.clone(), x + 8.0, ky + (22.0 - th(Font::Small)) / 2.0, Font::Small, ink(), 255));
                    }
                }
            }
        }

        // What the keyboard has reached: a ring round it (a lifted tile's ring is lifted too).
        if let Some((item, [x, y, w, h])) = its.iter().find(|(i, _)| v.focus == Some(*i)) {
            let lift = match item {
                Item::Menu(i) if crate::config::get().capture_menu.min(2) == *i => 4.0,
                Item::P(PItem::Theme(i)) if theme() as usize == *i => 4.0,
                _ => 0.0,
            };
            // (the footer's buttons do not slide with the step)
            let dx = if matches!(item, Item::Back | Item::Skip | Item::Next) { 0.0 } else { dx };
            stroke_rrect(&mut pm, u(*x + dx - 2.0), u(*y - lift - 2.0), (w + 4.0) * s, (h + 4.0) * s, 9.0 * s, (2.0 * s).max(1.0), ACCENT, 230);
        }

        // The footer: the step dots (the lit one is a pill that travels), Back, Skip, Next.
        let n = pages().len();
        let dot_x = |i: f32| P + 4.0 + i * 14.0;
        for i in 0..n {
            fill_circle(&mut pm, u(dot_x(i as f32)), u(FOOT_Y + BTN_H / 2.0), 3.0 * s, layer(), la(50));
        }
        // (on its way it stretches, and settles as a short pill)
        let frac = (v.dot - v.dot.round()).abs() * 2.0;
        let pw = 14.0 + 12.0 * frac;
        fill_rrect(&mut pm, u(dot_x(v.dot) - pw / 2.0), u(FOOT_Y + BTN_H / 2.0 - 3.0), pw * s, 6.0 * s, 3.0 * s, ACCENT, 255);
        for (item, [x, y, w, h]) in &its {
            let hot = hot_of(*item);
            let label = match item {
                Item::Next => {
                    accent(&mut pm, *x, *y, *w, *h, hot);
                    if v.last() { "Done" } else { "Next" }
                }
                Item::Skip => {
                    button(&mut pm, *x, *y, *w, *h, hot);
                    "Skip"
                }
                Item::Back => {
                    button(&mut pm, *x, *y, *w, *h, hot);
                    "Back"
                }
                _ => continue,
            };
            labels.push((label.into(), x + (w - tw(label, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if *item == Item::Next { 0xffffff } else { ink() }, 255));
        }
    }
    let o = M * s;
    for (t, x, y, font, rgb, a) in labels {
        if a > 0 {
            text::draw(buf, lw, lh, (o + x * s).round() as i32, (o + y * s).round() as i32, &t, font, rgb, a, s);
        }
    }
    for (t, x, y, px, rgb) in big {
        text::draw_px(buf, lw, lh, (o + x * s).round() as i32, (o + y * s).round() as i32, &t, px * s, rgb);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::overlay::radial;

    /// The welcome on its menu step, standing as at its end (nothing plays).
    fn menu_view() -> View {
        let mut v = View::new();
        v.page = pages().iter().position(|p| *p == Page::Menu).expect("the menu step");
        v.dot = v.page as f32;
        v.time = 100.0;
        v
    }

    fn rect(v: &View, s: f32, item: Item) -> [f32; 4] {
        items(v, s).into_iter().find(|(i, _)| *i == item).unwrap_or_else(|| panic!("{item:?} is on the step")).1
    }

    /// The pixel at a point given in design units, as (b, g, r, a).
    fn pixel(buf: &[u8], lw: i32, s: f32, x: f32, y: f32) -> [u8; 4] {
        let (px, py) = (((M + x) * s).round() as i32, ((M + y) * s).round() as i32);
        let i = ((py * lw + px) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }

    /// Moving off Next, Skip, Back or the ×, its highlight fades out over 120 ms rather than
    /// in one frame (D02), and the window asks for frames meanwhile; a new step starts clean.
    #[test]
    fn a_footer_button_the_pointer_leaves_fades_out() {
        crate::ui::anim::test_clock(Some(40_000_000));
        let s = 1.0;
        let (lw, lh) = (((W + 2.0 * M) * s) as i32, ((H + 2.0 * M) * s) as i32);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        let mut v = View::new();
        v.time = 100.0;
        v.hover = Some(Item::Next);
        draw(&mut buf, lw, lh, s, &v, None);
        v.hover = None;
        draw(&mut buf, lw, lh, s, &v, None);
        assert!((hot_in(&v, Item::Next) - 1.0).abs() < 1e-3);
        assert!(v.moving(), "frames while it fades");
        crate::ui::anim::test_clock(Some(40_060_000));
        assert!((hot_in(&v, Item::Next) - 0.5).abs() < 0.01);
        crate::ui::anim::test_clock(Some(40_130_000));
        assert_eq!(hot_in(&v, Item::Next), 0.0);
        // (Next taken: the step after it shows nothing of the button left lit)
        v.hover = Some(Item::Next);
        draw(&mut buf, lw, lh, s, &v, None);
        v.hover = None;
        v.page += 1;
        draw(&mut buf, lw, lh, s, &v, None);
        assert_eq!(hot_in(&v, Item::Next), 0.0);
        crate::ui::anim::test_clock(None);
    }

    const ACCENT_PX: [u8; 4] = [0xff, 0x90, 0x4a, 0xff];
    /// A filled chip under white words (`ACCENT_FILL`), as a pixel.
    const FILL_PX: [u8; 4] = [0xc9, 0x66, 0x24, 0xff];

    #[test]
    fn the_menu_step_comes_before_the_extras_and_can_be_skipped() {
        let p = pages();
        let at = |x: Page| p.iter().position(|q| *q == x);
        let menu = at(Page::Menu).expect("the menu step");
        assert!(at(Page::Yours).unwrap() < menu && menu < at(Page::Extras).unwrap());
        // (the Mac's permissions keep their place)
        if let Some(a) = at(Page::Access) {
            assert_eq!(a, 2);
        }
        let v = menu_view();
        let its = items(&v, 1.0);
        for want in [Item::Back, Item::Skip, Item::Next, Item::Close] {
            assert!(its.iter().any(|(i, _)| *i == want), "{want:?}");
        }
    }

    #[test]
    fn a_choice_is_saved_as_settings_saves_it_and_the_capture_uses_it() {
        let before = crate::config::get();
        assert!(pick(Item::Menu(2)));
        assert_eq!(crate::config::get().capture_menu, 2);
        assert_eq!(radial::chosen(), Some(radial::Kind::Two));
        assert!(pick(Item::Menu(1)));
        assert_eq!(radial::chosen(), Some(radial::Kind::One));
        assert!(pick(Item::Menu(0)));
        assert_eq!(radial::chosen(), None);
        assert!(pick(Item::Look(1)) && pick(Item::See(3)));
        let fav = crate::config::get().menu_fav;
        assert!(pick(Item::Fav));
        let c = crate::config::get();
        assert_eq!((c.menu_look, c.menu_focus, c.menu_fav), (1, 3, !fav));
        let l = radial::look();
        assert!(l.halo && l.focus == 3 && l.fav == !fav);
        // (the switch on the step follows it)
        assert_eq!(switches()[3], !fav);
        // (what is no choice of this step is not taken)
        assert!(!pick(Item::Next) && !pick(Item::Guides) && !pick(Item::Try));
        assert_eq!(crate::config::get().capture_menu, 0);
        crate::config::update(|c| (c.capture_menu, c.menu_look, c.menu_focus, c.menu_fav) = (before.capture_menu, before.menu_look, before.menu_focus, before.menu_fav));
    }

    #[test]
    fn tab_goes_through_the_choices_then_back_skip_and_next() {
        let mut v = menu_view();
        let all = focusable(&v, 1.0);
        assert_eq!(&all[..3], &[Item::Menu(0), Item::Menu(1), Item::Menu(2)]);
        assert_eq!(&all[3..5], &[Item::Look(0), Item::Look(1)]);
        assert_eq!(&all[5..9], &[Item::See(0), Item::See(1), Item::See(2), Item::See(3)]);
        assert_eq!(&all[9..], &[Item::Fav, Item::Back, Item::Skip, Item::Next]);
        assert!(!all.contains(&Item::Close));
        for want in &all {
            assert_eq!(key(&mut v, 1.0, Key::Tab), Press::Nothing);
            assert_eq!(v.focus, Some(*want));
        }
        // (round, and back the other way)
        key(&mut v, 1.0, Key::Tab);
        assert_eq!(v.focus, Some(Item::Menu(0)));
        key(&mut v, 1.0, Key::BackTab);
        assert_eq!(v.focus, Some(Item::Next));
        // Every other step has its parts and the footer too (the first has no Back or Skip).
        for page in 0..pages().len() {
            let mut v = View::new();
            v.page = page;
            let all = focusable(&v, 1.0);
            assert_eq!(all.last(), Some(&Item::Next), "step {page}");
            assert_eq!(all.contains(&Item::Back), page > 0, "step {page}");
            let mut seen = Vec::new();
            for _ in 0..all.len() {
                key(&mut v, 1.0, Key::Tab);
                seen.push(v.focus.unwrap());
            }
            assert_eq!(seen, all, "step {page}");
        }
    }

    #[test]
    fn the_keyboard_picks_a_choice() {
        let before = crate::config::get();
        crate::config::update(|c| (c.capture_menu, c.menu_look, c.menu_focus, c.menu_fav) = (0, 0, 1, false));
        // (as the window does with what a key asks)
        let press = |v: &mut View, k: Key| {
            let p = key(v, 1.0, k);
            if let Press::Do(item) = p {
                assert!(pick(item), "{item:?}");
            }
            p
        };
        let mut v = menu_view();
        // With nothing reached the arrows and Enter go through the steps, Space does nothing.
        assert_eq!(press(&mut v, Key::Right), Press::Step(1));
        assert_eq!(press(&mut v, Key::Left), Press::Step(-1));
        assert_eq!(press(&mut v, Key::Enter), Press::Step(1));
        assert_eq!(press(&mut v, Key::Space), Press::Nothing);
        assert_eq!(press(&mut v, Key::Esc), Press::Close);
        assert_eq!(crate::config::get().capture_menu, 0);
        // Tab reaches the first tile; the arrows take the one beside, and stop at the ends.
        press(&mut v, Key::Tab);
        assert_eq!(press(&mut v, Key::Right), Press::Do(Item::Menu(1)));
        assert_eq!(crate::config::get().capture_menu, 1);
        assert_eq!(press(&mut v, Key::Right), Press::Do(Item::Menu(2)));
        assert_eq!(press(&mut v, Key::Right), Press::Nothing);
        assert_eq!((v.focus, crate::config::get().capture_menu), (Some(Item::Menu(2)), 2));
        assert_eq!(press(&mut v, Key::Left), Press::Do(Item::Menu(1)));
        assert_eq!(crate::config::get().capture_menu, 1);
        // Space and Enter take the tile reached.
        press(&mut v, Key::BackTab);
        assert_eq!(press(&mut v, Key::Space), Press::Do(Item::Menu(0)));
        assert_eq!(crate::config::get().capture_menu, 0);
        press(&mut v, Key::Tab);
        press(&mut v, Key::Tab);
        assert_eq!(press(&mut v, Key::Enter), Press::Do(Item::Menu(2)));
        assert_eq!(radial::chosen(), Some(radial::Kind::Two));
        // On to the look, the far side and the switch.
        press(&mut v, Key::Tab);
        assert_eq!(v.focus, Some(Item::Look(0)));
        assert_eq!(press(&mut v, Key::Right), Press::Do(Item::Look(1)));
        assert_eq!(crate::config::get().menu_look, 1);
        press(&mut v, Key::Tab);
        assert_eq!(v.focus, Some(Item::See(0)));
        assert_eq!(press(&mut v, Key::Space), Press::Do(Item::See(0)));
        assert_eq!(crate::config::get().menu_focus, 0);
        for _ in 0..4 {
            press(&mut v, Key::Tab);
        }
        assert_eq!(v.focus, Some(Item::Fav));
        // (a switch is no row of choices: the arrows go through the steps there)
        assert_eq!(press(&mut v, Key::Right), Press::Step(1));
        assert_eq!(press(&mut v, Key::Space), Press::Do(Item::Fav));
        assert!(crate::config::get().menu_fav);
        // The footer: Back goes back, Skip and Next go on.
        press(&mut v, Key::Tab);
        assert_eq!(press(&mut v, Key::Enter), Press::Step(-1));
        press(&mut v, Key::Tab);
        assert_eq!(press(&mut v, Key::Space), Press::Step(1));
        press(&mut v, Key::Tab);
        assert_eq!(press(&mut v, Key::Enter), Press::Step(1));
        // A place left over from another step means nothing on this one.
        v.focus = Some(Item::Guides);
        assert_eq!(press(&mut v, Key::Enter), Press::Step(1));
        v.focus = Some(Item::P(PItem::Theme(0)));
        assert_eq!(press(&mut v, Key::Right), Press::Step(1));
        crate::config::update(|c| (c.capture_menu, c.menu_look, c.menu_focus, c.menu_fav) = (before.capture_menu, before.menu_look, before.menu_focus, before.menu_fav));
    }

    #[test]
    fn the_themes_are_a_row_of_choices_for_the_arrows_too() {
        let mut v = View::new();
        v.page = pages().iter().position(|p| *p == Page::Yours).unwrap();
        v.focus = Some(Item::P(PItem::Theme(0)));
        assert_eq!(key(&mut v, 1.0, Key::Right), Press::Do(Item::P(PItem::Theme(1))));
        assert_eq!(key(&mut v, 1.0, Key::Left), Press::Do(Item::P(PItem::Theme(0))));
        assert_eq!(key(&mut v, 1.0, Key::Left), Press::Nothing);
    }

    #[test]
    fn the_menu_step_lays_out_inside_the_window_at_every_scaling() {
        for s in [1.0f32, 1.25, 1.5, 1.75, 2.0, 3.0] {
            let v = menu_view();
            let its = items(&v, s);
            let cw = W - 2.0 * P;
            let tw = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
            // Three tiles side by side, as wide as the content, 12 apart, their names inside.
            let tiles: Vec<[f32; 4]> = (0..3).map(|i| rect(&v, s, Item::Menu(i))).collect();
            assert!((tiles[0][0] - P).abs() < 0.01 && (tiles[2][0] + tiles[2][2] - (P + cw)).abs() < 0.01);
            for i in 0..3 {
                assert_eq!((tiles[i][1], tiles[i][3]), (92.0, TILE_H));
                if i > 0 {
                    assert!((tiles[i][0] - tiles[i - 1][0] - tiles[i - 1][2] - 12.0).abs() < 0.01);
                }
                assert!(tw(MENUS[i], Font::Small) <= tiles[i][2] - 20.0, "{} at {s}", MENUS[i]);
            }
            // (a lifted tile stays clear of the line above it)
            assert!(92.0 - 4.0 >= 60.0 + text::measure("Ag", Font::Body, s).1 as f32 / s, "at {s}");
            // The card under them ends well above the footer's buttons.
            let foot = CHIPS_Y + 2.0 * CHIP_ROW + FAV_ROW;
            assert!(CHIPS_Y >= 92.0 + TILE_H + 8.0 && foot <= FOOT_Y - 16.0, "{foot}");
            // Each row of chips: inside its row, side by side, clear of the row's name.
            for (k, name, n) in [(0u8, "Look", LOOKS.len()), (1, "See-through", FOCUSES.len())] {
                let y = CHIPS_Y + k as f32 * CHIP_ROW;
                let chips: Vec<[f32; 4]> = (0..n as u8).map(|i| rect(&v, s, if k == 0 { Item::Look(i) } else { Item::See(i) })).collect();
                assert!(chips[0][0] >= P + 12.0 + tw(name, Font::Body) + 16.0, "{name} at {s}");
                assert!((chips[n - 1][0] + chips[n - 1][2] - (P + cw - 12.0)).abs() < 0.01);
                for (i, c) in chips.iter().enumerate() {
                    assert!(c[1] >= y + 4.0 && c[1] + c[3] <= y + CHIP_ROW - 4.0);
                    assert!((c[1] + c[3] / 2.0 - (y + CHIP_ROW / 2.0)).abs() < 0.01);
                    if i > 0 {
                        assert!((c[0] - chips[i - 1][0] - chips[i - 1][2]).abs() < 0.01);
                    }
                    let word = if k == 0 { LOOKS[i] } else { FOCUSES[i] };
                    assert!(tw(word, Font::Small) <= c[2] - 8.0, "{word} at {s}");
                }
            }
            // The switch's row, with its two lines clear of the switch.
            let fav = rect(&v, s, Item::Fav);
            assert_eq!((fav[0], fav[2], fav[1] + fav[3]), (P, cw, foot));
            assert!(tw(MENU_SWITCHES[2].1, Font::Small) <= cw - 12.0 - 36.0 - 12.0 - 12.0, "at {s}");
            // The title and the line under it fit across.
            assert!(tw("It shows once an area is chosen. You can change it later in Settings > Appearance.", Font::Body) <= cw - 2.0, "at {s}");
            // Nothing lies on anything else, and everything is in the window.
            for (i, (a, ra)) in its.iter().enumerate() {
                assert!(ra[0] >= 0.0 && ra[1] >= 0.0 && ra[0] + ra[2] <= W && ra[1] + ra[3] <= H, "{a:?}");
                for (b, rb) in &its[i + 1..] {
                    let apart = ra[0] + ra[2] <= rb[0] + 0.01 || rb[0] + rb[2] <= ra[0] + 0.01 || ra[1] + ra[3] <= rb[1] + 0.01 || rb[1] + rb[3] <= ra[1] + 0.01;
                    assert!(apart, "{a:?} on {b:?} at {s}");
                }
            }
        }
    }

    #[test]
    fn the_menu_step_is_drawn_in_every_theme() {
        let before = (theme(), crate::config::get());
        crate::config::update(|c| (c.capture_menu, c.menu_look, c.menu_focus, c.menu_fav) = (1, 0, 1, false));
        for th in 0..3u8 {
            for s in [1.0f32, 1.5] {
                set_theme(th);
                let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
                let mut buf = vec![0u8; (lw * lh * 4) as usize];
                let mut v = menu_view();
                v.knobs = knob_targets();
                draw(&mut buf, lw, lh, s, &v, None);
                if theme() != th {
                    // (another test changed the theme meanwhile: this round shows nothing)
                    continue;
                }
                // The three pictures are whole (nothing of the glass shows through them)...
                let tiles: Vec<[f32; 4]> = (0..3).map(|i| rect(&v, s, Item::Menu(i))).collect();
                let mut mids = Vec::new();
                for (i, t) in tiles.iter().enumerate() {
                    let lift = if i == 1 { 4.0 } else { 0.0 };
                    for (fx, fy) in [(0.5, 0.5), (0.1, 0.2), (0.9, 0.8)] {
                        let p = pixel(&buf, lw, s, t[0] + 10.0 + (t[2] - 20.0) * fx, t[1] - lift + 10.0 + PIC_H * fy);
                        assert_eq!(p[3], 255, "picture {i}, theme {th}, at {s}");
                    }
                    // (...and each is a picture of something: its pixels are not all one colour)
                    let row: Vec<[u8; 4]> = (0..40).map(|k| pixel(&buf, lw, s, t[0] + 12.0 + (t[2] - 24.0) * k as f32 / 39.0, t[1] - lift + 10.0 + PIC_H * 0.45)).collect();
                    assert!(row.iter().any(|p| *p != row[0]), "picture {i} is flat, theme {th}");
                    mids.push(row);
                }
                assert!(mids[0] != mids[1] && mids[1] != mids[2] && mids[0] != mids[2], "theme {th}");
                // The chosen tile is lifted and outlined in the accent; the others are not.
                let edge = |i: usize, lift: f32| pixel(&buf, lw, s, tiles[i][0] + tiles[i][2] / 2.0, tiles[i][1] - lift);
                assert_eq!(edge(1, 4.0), ACCENT_PX, "theme {th} at {s}");
                assert!(edge(0, 0.0) != ACCENT_PX && edge(2, 0.0) != ACCENT_PX);
                // The chosen chips are filled with the accent's darker fill (white words are
                // written on it), the others are not.
                let corner = |item: Item| {
                    let r = rect(&v, s, item);
                    pixel(&buf, lw, s, r[0] + 7.0, r[1] + r[3] / 2.0)
                };
                assert_eq!(corner(Item::Look(0)), FILL_PX, "theme {th} at {s}");
                assert_eq!(corner(Item::See(1)), FILL_PX, "theme {th} at {s}");
                for other in [Item::Look(1), Item::See(0), Item::See(2), Item::See(3)] {
                    assert!(corner(other) != FILL_PX && corner(other) != ACCENT_PX, "{other:?}, theme {th}");
                }
                // The keyboard's ring shows round what it has reached.
                let mut k = v.clone();
                k.focus = Some(Item::See(3));
                let mut ringed = vec![0u8; buf.len()];
                draw(&mut ringed, lw, lh, s, &k, None);
                let r = rect(&v, s, Item::See(3));
                let (ring, plain) = (pixel(&ringed, lw, s, r[0] + r[2] / 2.0, r[1] - 1.0), pixel(&buf, lw, s, r[0] + r[2] / 2.0, r[1] - 1.0));
                assert!(ring != plain && ring[0] > ring[2].saturating_add(60), "theme {th} at {s}: {ring:?} over {plain:?}");
            }
        }
        set_theme(before.0);
        crate::config::update(|c| (c.capture_menu, c.menu_look, c.menu_focus, c.menu_fav) = (before.1.capture_menu, before.1.menu_look, before.1.menu_focus, before.1.menu_fav));
        preview::leave();
    }

    /// The other steps draw as before, and going to one of them lets the pictures go.
    #[test]
    fn every_step_draws() {
        for page in 0..pages().len() {
            let mut v = View::new();
            v.page = page;
            v.time = 100.0;
            let (lw, lh) = ((W + 2.0 * M) as i32, (H + 2.0 * M) as i32);
            let mut buf = vec![0u8; (lw * lh * 4) as usize];
            draw(&mut buf, lw, lh, 1.0, &v, None);
            assert!(buf.chunks_exact(4).any(|p| p[3] == 255), "step {page}");
            assert!(!v.moving() || pages()[page] != Page::Menu, "a still menu step asks for no frames");
        }
    }
}
