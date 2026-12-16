//! The Settings window as a picture: tabs at the left (General, Capture, Presets, Appearance,
//! Shortcuts, Devices, About), the chosen tab's rows at the right. Presets has the three big
//! presets, each with a picture of its menu (the real menu, drawn small: ui/preview.rs).
//! Appearance has every option of the menu and its look, to set by hand: the kind of menu
//! first, and under it only what applies to that kind (`applies`), the rest opening with a
//! short slide when the kind changes (`Reveal`). While that tab is open a panel beside the
//! window shows the real menu with the options as they are set (ui/setlive.rs). Everything the
//! tray panel used to carry besides its actions lives here. The same on every system; the
//! window, the mouse and the keys are each system's own (src/win/settings.rs). What a click on
//! a row does is what the panel did: the rows are the panel's own items (`Item::P`).

use crate::draw::*;
use crate::glass;
use crate::text::{self, Font};
use crate::ui::anim::{mix, Glide};
use crate::ui::panel::{self, fit, fit_end, Item as PItem, THEMES, TOGGLES, UPDATES};
use tiny_skia::{FillRule, PathBuilder, Pixmap, PixmapMut, Transform};

// Design units (multiplied by the display scaling).
pub const W: f32 = 700.0;
/// The tallest the window is (its own window is this tall; a shorter tab leaves the rest
/// see-through, and the panel glides to each tab's own height: `tab_height`). The Appearance
/// tab with a ring chosen and something see-through needs all of it.
pub const H: f32 = 632.0;
/// Room around the window for its shadow.
pub const M: f32 = 24.0;
/// The part at the top by which the window is moved (the × excepted).
pub const HEAD: f32 = 52.0;
const P: f32 = 20.0;
/// The column of tabs.
const SIDE: f32 = 172.0;
const TOP: f32 = 64.0;
const ROW: f32 = 42.0;
/// How far a row's hover highlight stays from the row's top and bottom (design units).
pub(crate) const ROW_PAD: f32 = 2.0;
/// Where the two lines of a row with a title and a line under it begin, from the row's top:
/// both lie inside the hover highlight at every scale (`two_line_rows_fit_their_highlight`).
pub(crate) const TITLE_Y: f32 = 4.0;
pub(crate) const SUB_Y: f32 = 22.0;
const FOLD: f32 = 50.0;
const GAP: f32 = 12.0;

/// Whether this system's Settings window works the presets (a click on `Item::Preset` must
/// reach `pick_menu`, and the window must draw again for every frame while `animating()` says
/// so, for the pictures that play). Where it does not yet, there is no Presets tab.
pub const PRESETS_HERE: bool = cfg!(any(windows, target_os = "macos"));
const N_TABS: usize = if PRESETS_HERE { 7 } else { 6 };
pub const TABS: [(&str, Icon); N_TABS] = {
    let all = [("General", Icon::Gear), ("Capture", Icon::Area), ("Presets", Icon::Tiles), ("Appearance", Icon::Look), ("Shortcuts", Icon::Keys), ("Devices", Icon::Monitor), ("About", Icon::Info)];
    let mut out = [("", Icon::Gear); N_TABS];
    let (mut i, mut k) = (0, 0);
    while i < all.len() {
        if PRESETS_HERE || i != 2 {
            out[k] = all[i];
            k += 1;
        }
        i += 1;
    }
    out
};
/// The tab of the three presets (no tab is this one where there are no presets).
pub const PRESETS_TAB: usize = if PRESETS_HERE { 2 } else { usize::MAX };
/// The tab of how the menu and Skyshot look, every option to set by hand.
pub const LOOK_TAB: usize = if PRESETS_HERE { 3 } else { 2 };
pub const KEYS_TAB: usize = LOOK_TAB + 1;
pub const DEVICES_TAB: usize = LOOK_TAB + 2;
pub const ABOUT_TAB: usize = LOOK_TAB + 3;
/// A row of chips on the Appearance tab, and a row with a switch there.
const CROW: f32 = 40.0;
/// The card of presets: its head, and the three tiles under it, each a picture over its words.
const PRESET_HEAD: f32 = 34.0;
const PRESET_PIC: f32 = 96.0;
const PRESET_TILE: f32 = 8.0 + PRESET_PIC + 66.0;
const PRESET_CARD: f32 = PRESET_HEAD + PRESET_TILE + 12.0;
pub const PRESET_TITLE: &str = "Presets";
pub const PRESET_SUB: &str = "One click sets the menu and how it looks";
/// Under the presets: what choosing one sets again (so that nobody loses a size or a
/// countdown set by hand without having been told), and where each is set by hand.
pub const PRESET_FOOT: [&str; 2] = ["A preset sets the menu again: its look and size, what goes see-through, the favourite,", "most used first and the countdown. Your theme stays. Set each by hand on Appearance."];
/// Whether this system's Settings window gives frames while something of it moves (it must
/// draw again for every frame while `animating()` says so): the options of the Appearance tab
/// then slide open and shut. Where it does not yet, they are there or gone at once.
pub const PREVIEWS_MOVE: bool = cfg!(any(windows, target_os = "macos"));
/// The switch for the guide lines (after the panel's six).
pub const GUIDES: usize = 6;
/// The two switches of sharing, on the Devices tab while in a group.
pub const SHARE_CLIP: usize = 7;
pub const SHARE_PICTURES: usize = 8;
/// How many switches the window has (`View::knobs`, `switches()`).
/// Which of the switches "Keep the clipboard history" is.
pub const HISTORY_KEEP: usize = 9;
/// "Show pictures pinned from my other computers", on the Devices tab while in a group.
pub const SHARE_PINS: usize = 10;
/// The four switches of the menu on the Appearance tab (`MENU_SWITCHES`), after the rest.
pub const MENU_SW: usize = 11;
pub const SWITCHES: usize = 23;
/// "Computer sound" and "Microphone" for recordings, on the Capture tab.
pub const REC_SOUND_SW: usize = 21;
pub const REC_MIC_SW: usize = 22;
/// Whether this system records sound (Windows: win/audio.rs; the Mac: mac/audio.rs).
pub const REC_SOUND: bool = cfg!(any(windows, target_os = "macos"));
/// The two rows of sound in recordings: what they say.
pub const REC_SOUND_TEXT: [(&str, &str); 2] = [
    ("Computer sound in recordings", "What this computer plays: videos, calls, music. GIFs have no sound"),
    ("Microphone in recordings", "Your voice, from the default microphone"),
];
/// "Keep a clipboard history", on the General tab.
pub const HISTORY_ON: usize = 20;
/// "Shadow on clicked windows", on the Capture tab.
pub const WIN_SHADOW_SW: usize = 17;
/// What that switch says.
pub const WIN_SHADOW: (&str, &str) = ("Shadow on clicked windows", "A window you capture with a click gets rounded corners and a soft shadow");
/// "Sharper text recognition", on the Capture tab under the window's shadow (Windows only:
/// the Snipping Tool's engine).
pub const SHARPER: bool = cfg!(windows);
pub const SHARPER_SW: usize = 19;
/// What that switch says, and what it says instead while on with no such engine on this PC.
pub const SHARPER_TEXT: (&str, &str, &str) = ("Sharper text recognition", "Uses Snipping Tool's engine when it is on this PC", "Snipping Tool's engine was not found; using Windows' own");
/// "Sounds", on the General tab.
pub const SOUNDS_SW: usize = 18;
/// What that switch says (short enough to stand beside the switch at 200 %).
pub const SOUNDS: (&str, &str) = ("Sounds", "When a picture is taken, a countdown ticks and a recording starts or stops");
/// How many rows of switches the Capture tab's first card has before the desktop's entry:
/// guide lines and the panel's three, and the window's shadow where this system gives one.
pub const CAPTURE_ROWS: f32 = if crate::ui::overlay::backdrop::WIN_SHADOW { 5.0 } else { 4.0 } + if SHARPER { 1.0 } else { 0.0 };
/// "Graduated sizes", the last of them.
pub const GRAD_SW: usize = 16;
/// What that switch says.
pub const GRAD: (&str, &str) = ("Graduated sizes", "The commands are largest; tools and options a step smaller");
pub const LINKS: [(&str, &str); 4] = [
    ("GitHub page", "https://github.com/zoranmod/skyshot"),
    ("Release notes", "https://github.com/zoranmod/skyshot/releases"),
    ("Licence", "https://github.com/zoranmod/skyshot/blob/main/LICENSE"),
    ("Send feedback", "https://github.com/zoranmod/skyshot/discussions"),
];
/// Which of `LINKS` is "Send feedback": it has a row of its own on the About tab, over the
/// buttons at the foot, and says under its name where it leads.
pub const FEEDBACK: usize = 3;
pub const FEEDBACK_SUB: &str = "Ideas, questions and problems, on GitHub Discussions";
/// How high that row is.
const ABOUT_FEED: f32 = 44.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    Tab(usize),
    /// The × at the top right.
    Close,
    /// A row the panel used to have: a switch, a theme, a folder, a shortcut, Check now,
    /// Install, Uninstall.
    P(PItem),
    /// The "Guide lines" switch.
    Guides,
    /// "Reset to defaults" under the shortcuts.
    ResetKeys,
    /// Sub-tab selector under Shortcuts (0 Global, 1 Annotation).
    KeysSub(u8),
    /// An editable single-key annotation tool shortcut chip (`0..config::TOOL_SHORTCUTS`).
    ToolKey(usize),
    /// "Reset to defaults" under the annotation tool shortcuts.
    ResetToolKeys,
    /// Opens the Devices window.
    OpenDevices,
    /// One of `LINKS`.
    Link(usize),
    /// "Show welcome": the first-run welcome again.
    Welcome,
    /// "Share copied text" on the Devices tab.
    ShareClip,
    /// "Share copied screenshots" on the Devices tab.
    SharePictures,
    /// "Show pictures pinned from my other computers" on the Devices tab.
    SharePins,
    /// "Keep the clipboard history after a restart".
    HistoryOn,
    HistoryKeep,
    /// The slider for how many entries the clipboard history keeps (its track).
    HistoryMax,
    /// The slider for the size of the toolbar and the round menu (its track), 50 to 150 %.
    MenuSize,
    /// What shows after an area is chosen: 0 the toolbar, 1 the round menu with one ring, 2 with
    /// two (`MENUS`).
    Menu(u8),
    /// The look of the menu and the toolbar (`LOOKS`).
    Look(u8),
    /// How the far side goes see-through (`FOCUSES`).
    Focus(u8),
    /// How solid the far side stays (`FARS`).
    Far(u8),
    /// One of `MENU_SWITCHES`.
    MenuSw(u8),
    /// "Graduated sizes", with the menu's switches on the Appearance tab.
    Grad,
    /// How a delayed capture or recording counts down (`count::STYLES`), on the Appearance tab.
    Count(u8),
    /// One of `config::PRESETS`, on the Presets tab.
    Preset(u8),
    /// The whole row of an option of the Appearance tab, where the row is not itself a
    /// switch: pointing at it plays the option in the panel beside the window. A click on it
    /// does nothing.
    Row(Opt),
    /// "Skyshot" (capture an area) in the right-click menu of the desktop and of the background of
    /// folders (Windows, not the Store copy).
    DesktopMenu,
    /// "Shadow on clicked windows" on the Capture tab (`config.window_shadow`).
    WinShadow,
    /// Sound in recordings: 0 the computer's, 1 the microphone.
    RecSound(u8),
    /// "Sounds" on the General tab (`config.sounds`).
    Sounds,
    /// "Sharper text recognition" on the Capture tab (`config.sharper_ocr`).
    Sharper,
}

/// A switch of sound in recordings is clicked (0 the computer's, 1 the microphone).
pub fn toggle_rec_sound(i: u8) {
    crate::config::update(|c| {
        if i == 0 {
            c.rec_sound = !c.rec_sound;
        } else {
            c.rec_mic = !c.rec_mic;
        }
    });
}

/// The switch of the window's shadow is clicked.
pub fn toggle_win_shadow() {
    crate::config::update(|c| c.window_shadow = !c.window_shadow);
}

/// The switch of the sharper text recognition is clicked.
pub fn toggle_sharper() {
    let mut on = false;
    crate::config::update(|c| {
        c.sharper_ocr = !c.sharper_ocr;
        on = c.sharper_ocr;
    });
    #[cfg(windows)]
    crate::win::oneocr::want(on);
    #[cfg(not(windows))]
    let _ = on;
}

/// The switch of the sounds is clicked. Switched on, the sounds are made ready and the shutter
/// is heard at once: what will be heard.
pub fn toggle_sounds() {
    crate::config::update(|c| c.sounds = !c.sounds);
    if crate::config::get().sounds {
        crate::sound::warm();
        crate::sound::play(crate::sound::Sound::Shutter);
    }
}

/// Which of the panel's switches is "Start with Windows".
pub const AUTOSTART: usize = 5;
/// What a portable copy says under the two switches that are not kept in its folder: starting
/// with Windows and the right-click entries are entries in this PC's registry.
pub const THIS_PC: &str = "Writes to this PC, not to the Skyshot data folder";

/// What Settings > About says of a portable copy: that it is one, and where everything is
/// kept. None for any other copy.
pub fn portable_line() -> Option<String> {
    crate::config::portable().map(|d| format!("{PORTABLE_SAYS}{}", d.display()))
}
const PORTABLE_SAYS: &str = "Portable · settings in ";

/// Whether Settings offers the right-click entry of the desktop and folders (Windows, and not
/// from the Store: a Store copy's registry is its own, and Explorer would not see the entry).
pub fn offers_desktop_menu() -> bool {
    cfg!(windows) && !crate::ui::store_copy()
}

/// The switch of the desktop's right-click entry, after the Menu tab's.
pub const DESKTOP_SW: usize = 15;
/// What that switch says: its title, and under it where the entry shows up and, on Windows
/// 11, behind which step (the entry is in the old menu there, and nothing else says so).
pub const DESKTOP_TITLE: &str = "Show Skyshot in right-click menus";
pub const DESKTOP_SUB: [&str; 2] = ["Desktop and folder backgrounds", "Show more options on Windows 11"];

/// The second line of the desktop switch as it is written at scaling `s`: both halves on one
/// line when they fit beside the switch (12 units before it), else one under the other; and
/// the height the row takes for it.
/// How much each further line under the desktop entry's title adds to its row (and lies under
/// the line before).
const DESKTOP_LINE: f32 = 18.0;

pub fn desktop_lines(s: f32) -> (Vec<String>, f32) {
    let one = format!("{} · {}", DESKTOP_SUB[0], DESKTOP_SUB[1]);
    // (the row's own 12 at the left, the switch with 12 on both its sides at the right)
    let room = content().1 - 12.0 - (12.0 + 36.0 + 12.0);
    let mut lines: Vec<String> = if text::measure(&one, Font::Small, s).0 as f32 / s <= room { vec![one] } else { DESKTOP_SUB.iter().map(|l| l.to_string()).collect() };
    // (a portable copy: these entries are written to this PC, and the row says so first)
    if crate::config::portable().is_some() {
        lines.insert(0, THIS_PC.to_string());
    }
    let h = ROW + DESKTOP_LINE * (lines.len() - 1) as f32;
    (lines, h)
}

pub const LOOKS: [&str; 2] = ["Glass", "Halo"];
pub const FOCUSES: [&str; 4] = ["Off", "Spotlight", "Near only", "Lens"];
pub const FARS: [u8; 5] = [50, 60, 70, 80, 90];
/// The switches of the menu, each with the line under it. The last two are told apart there:
/// the favourite moves the menu so that one command is at the pointer, the order moves the
/// commands themselves.
pub const MENU_SWITCHES: [(&str, &str); 4] = [
    ("Names on the ring", "Small names beside the icons"),
    ("Shortcuts in the middle", "The key of what is pointed at"),
    ("Favourite under the pointer", FAV_SUBS[0]),
    ("Most used first", "Your most used commands move to the front, once a day"),
];
/// What the favourite's switch says under its name, for the toolbar and for the rings: what
/// each really does. The toolbar opens moved along itself, so that the most used command is
/// under the pointer. A ring opens round the pointer as ever, and its middle, where the
/// pointer is, runs the most used command at a click (the middle says "Click centre").
pub const FAV_SUBS: [&str; 2] = ["Opens with your most used command under the pointer", "Click the centre for your most used command"];
/// How many of `MENU_SWITCHES`, from the first, only the rings have: the toolbar wears no names
/// and has no middle. Everything else on the Appearance tab serves the toolbar too.
pub const RING_ONLY: usize = 2;
pub const SIZE: &str = "Menu size";

/// An option of the Appearance tab: a row there, and what the panel beside the window plays
/// when the row is pointed at or its value changes (ui/setlive.rs).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Opt {
    Menu,
    Theme,
    Look,
    Size,
    Count,
    See,
    Far,
    Fav,
    Order,
    Grad,
    Names,
    Keys,
}

impl Opt {
    #[cfg(test)]
    pub const ALL: [Opt; 12] = [Opt::Menu, Opt::Theme, Opt::Look, Opt::Size, Opt::Count, Opt::See, Opt::Far, Opt::Fav, Opt::Order, Opt::Grad, Opt::Names, Opt::Keys];
}

/// Whether an option does anything with the settings as they are: what is shown on the
/// Appearance tab under the kind of menu. Decided by what the code reads, not by habit:
/// the names on the ring and the shortcut in its middle are read only by the rings
/// (ui/radial.rs `look.labels`, `look.keys`); how solid the far side stays only while something
/// goes see-through (`look.far` is read where `look.focus` is not 0); the countdown only where
/// a capture can be delayed. Everything else the toolbar and both rings read alike: the look
/// (`look.halo`), see-through (`look.focus`), the favourite (`look.fav`), the order
/// (`look.order`), graduated sizes (`look.grad`: the rings' bands, the toolbar's row) and the
/// size (`look.size`). What does not apply is not shown; it keeps its value.
pub fn applies(o: Opt, c: &crate::config::Config) -> bool {
    match o {
        Opt::Names | Opt::Keys => c.capture_menu != 0,
        Opt::Far => c.menu_focus != 0,
        Opt::Count => crate::ui::overlay::DELAYS,
        _ => true,
    }
}

/// The choices for what shows after an area is chosen (`config.capture_menu`): the toolbar,
/// the ring that has the drawing tools in an inner band, the smaller ring that opens them from
/// "Mark up". (They were "One ring" and "Two rings", which said how they are built and not
/// what they are for.)
pub const MENUS: [&str; 3] = ["Toolbar", "Ring with tools", "Compact ring"];

/// A row of chips: its option, its label, and each chip's name and width (design units; as
/// wide as its own words need, so that the label keeps its room).
struct Chips {
    opt: Opt,
    label: &'static str,
    chips: Vec<(String, f32)>,
}

impl Chips {
    fn item(&self, i: usize) -> Item {
        match self.opt {
            Opt::Theme => Item::P(PItem::Theme(i)),
            Opt::Look => Item::Look(i as u8),
            Opt::Menu => Item::Menu(i as u8),
            Opt::See => Item::Focus(i as u8),
            Opt::Far => Item::Far(i as u8),
            _ => Item::Count(i as u8),
        }
    }

    /// How wide the track of its chips is.
    fn wide(&self) -> f32 {
        self.chips.iter().map(|c| c.1).sum()
    }
}

fn chips_of(opt: Opt) -> Chips {
    let named = |names: &[&str], w: &[f32]| names.iter().zip(w).map(|(n, w)| (n.to_string(), *w)).collect::<Vec<_>>();
    match opt {
        Opt::Theme => Chips { opt, label: "Theme", chips: named(&THEMES, &[60.0; 3]) },
        Opt::Look => Chips { opt, label: "Look", chips: named(&LOOKS, &[72.0; 2]) },
        Opt::Menu => Chips { opt, label: "Menu", chips: named(&MENUS, &[76.0, 112.0, 104.0]) },
        Opt::See => Chips { opt, label: "See-through", chips: named(&FOCUSES, &[44.0, 72.0, 74.0, 50.0]) },
        Opt::Far => Chips { opt, label: "Away from pointer", chips: FARS.iter().map(|f| (format!("{f} %"), 46.0)).collect() },
        _ => Chips { opt: Opt::Count, label: "Countdown", chips: named(&crate::ui::overlay::count::STYLES, &[68.0, 112.0, 72.0]) },
    }
}

/// The option a part of the window belongs to: pointing at the part plays it in the panel
/// beside the window.
pub fn opt_of(item: Item) -> Option<Opt> {
    Some(match item {
        Item::Row(o) => o,
        Item::P(PItem::Theme(_)) => Opt::Theme,
        Item::Look(_) => Opt::Look,
        Item::MenuSize => Opt::Size,
        Item::Menu(_) => Opt::Menu,
        Item::Focus(_) => Opt::See,
        Item::Far(_) => Opt::Far,
        Item::MenuSw(0) => Opt::Names,
        Item::MenuSw(1) => Opt::Keys,
        Item::MenuSw(2) => Opt::Fav,
        Item::MenuSw(_) => Opt::Order,
        Item::Grad => Opt::Grad,
        Item::Count(_) => Opt::Count,
        _ => return None,
    })
}

/// The options that open and shut on the Appearance tab, each gliding between gone (0) and
/// there (1): how solid the far side stays (under See-through), and what only the rings have.
struct Reveal {
    far: Glide,
    ring: Glide,
}

thread_local! {
    /// The window's glass, filled for the tallest the window is and kept by what it is
    /// filled from (the picture's size, the scaling, the theme, the screen behind).
    #[allow(clippy::type_complexity)]
    static GLASS: std::cell::RefCell<Vec<((i32, i32, u32, u8, u64), std::rc::Rc<Vec<u8>>)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// What was readied ahead of need (`warm`): the tabs whose lines of text are kept, by theme.
    static WARMED: std::cell::RefCell<std::collections::HashSet<(usize, u8, u32)>> = std::cell::RefCell::new(std::collections::HashSet::new());
    /// The window's ground for the height it has now (`ground`): (what it is filled from,
    /// the height, the picture).
    #[allow(clippy::type_complexity)]
    static GROUND: std::cell::RefCell<Option<((i32, i32, u32, u8, u64), u32, std::rc::Rc<Vec<u8>>)>> = const { std::cell::RefCell::new(None) };
    /// The picture a group of options on its way is drawn into before it is laid in (`draw`).
    static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The picture a strip of the window is drawn in before its rows are taken (`draw`).
    static SPARE: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The frame last drawn (`draw`).
    static LAST: std::cell::RefCell<Option<Last>> = const { std::cell::RefCell::new(None) };
    /// How many rows of the window the last `draw` drew again (all of them: its height).
    static DREW: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// Active sub-tab on `KEYS_TAB`: 0 = Global, 1 = Annotation.
    static KEYS_SUB: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    /// Which annotation tool shortcut chip (`0..config::TOOL_SHORTCUTS`) is currently waiting for a key.
    static CAPTURING_TOOL: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    /// `warm` has more to make.
    static WARM_LEFT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether frames that draw nothing make things ahead (`warm`): in the tests only those
    /// that ask for it (the many tests side by side made all of it each, and slowed the
    /// timings of the others).
    static WARM_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(cfg!(not(test))) };
    /// The rows it changed, from the first to the last.
    static DIRTY: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((0, 0)) };
    /// The lines of text drawn so far, each as how much of its pixels it covers (`lay_text`).
    #[allow(clippy::type_complexity)]
    static MASKS: std::cell::RefCell<std::collections::HashMap<(String, u8, u32, u32, u32), Mask>> = std::cell::RefCell::new(std::collections::HashMap::new());
    /// The height the ground was last drawn for without being kept (`play`).
    static SEEN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// Counts the frames of a preset's picture that plays.
    static TICK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static REVEAL: std::cell::RefCell<Option<Reveal>> = const { std::cell::RefCell::new(None) };
    /// For a test or a test render: this far open, whatever the settings.
    static REVEAL_FORCED: std::cell::Cell<Option<(f32, f32)>> = const { std::cell::Cell::new(None) };
    /// What the pointer last left, fading out as the new one fades in (D01), and the tab it
    /// was on (what is left on another tab is not drawn on this one).
    static LEFT: std::cell::RefCell<(crate::ui::anim::Leave<Item>, usize)> = const { std::cell::RefCell::new((crate::ui::anim::Leave::new(), 0)) };
    /// The height the panel glides to and from (D03).
    static HEIGHT: std::cell::Cell<Option<Glide>> = const { std::cell::Cell::new(None) };
}

/// How lit `item` is: the hover's own amount when the pointer is on it; while the pointer has
/// just left it, as much as it still has of its way out (`anim::HOVER_OUT`).
fn hot_of(v: &View, item: Item) -> f32 {
    if v.hover == Some(item) {
        v.hover_a
    } else {
        LEFT.with(|l| l.borrow().0.of(item))
    }
}

/// The height the panel is drawn at for this frame (D03): it glides to the tab's own height on
/// the clock, over `REVEAL_TIME` as the rows that open with it, from wherever it is (a tab
/// changed again on the way turns it round there). At once the first time, and with less
/// motion. While options of the Appearance tab open or shut it follows them as they go (they
/// glide on the same clock already). Sets `v.height`; true while it is still on its way.
pub fn glide_height(v: &mut View, s: f32) -> bool {
    let want = tab_height(v, s);
    let revealing = REVEAL.with(|r| r.borrow().as_ref().is_some_and(|r| r.far.busy() || r.ring.busy()));
    let anim = v.height > 0.0 && !crate::ui::anim::reduced() && !revealing;
    let mut g = HEIGHT.with(|h| h.get()).filter(|_| anim).unwrap_or_else(|| Glide::at(want));
    g.go(want, REVEAL_TIME, anim);
    v.height = g.val();
    HEIGHT.with(|h| h.set(Some(g)));
    g.busy()
}

/// How long such options take to open or shut (s).
const REVEAL_TIME: f32 = 0.2;

/// How far the two groups are open now, 0 to 1 each (far side, rings). They follow the
/// settings: at once when the window first shows them, where the window gives no frames and
/// with less motion asked for; else over `REVEAL_TIME`.
fn reveal() -> (f32, f32) {
    if let Some(f) = REVEAL_FORCED.with(|f| f.get()) {
        return f;
    }
    let c = crate::config::get();
    let (far, ring) = (applies(Opt::Far, &c) as u8 as f32, applies(Opt::Names, &c) as u8 as f32);
    let anim = PREVIEWS_MOVE && !cfg!(test) && !crate::ui::anim::reduced();
    REVEAL.with(|r| {
        let mut r = r.borrow_mut();
        let rv = r.get_or_insert_with(|| Reveal { far: Glide::at(far), ring: Glide::at(ring) });
        rv.far.go(far, REVEAL_TIME, anim);
        rv.ring.go(ring, REVEAL_TIME, anim);
        (rv.far.val(), rv.ring.val())
    })
}

/// For a test render (`SKYSHOT_SETTINGS_REVEAL`) and the tests: the two groups this far open.
pub fn reveal_force(at: Option<(f32, f32)>) {
    REVEAL_FORCED.with(|f| f.set(at));
}

/// True while something of the window itself moves by its own clock (options opening or
/// shutting, a preset's picture playing): the window draws again for every frame.
pub fn animating() -> bool {
    LEFT.with(|l| l.borrow().0.busy()) || REVEAL.with(|r| r.borrow().as_ref().map(|r| r.far.busy() || r.ring.busy()).unwrap_or(false)) || crate::ui::preview::presets_moving()
}

/// The settings window was closed: nothing plays, and nothing is remembered for the next one.
pub fn closed() {
    CAPTURING_TOOL.with(|c| c.set(None));
    REVEAL.with(|r| *r.borrow_mut() = None);
    LEFT.with(|l| l.borrow_mut().0.clear());
    HEIGHT.with(|h| h.set(None));
    GLASS.with(|g| *g.borrow_mut() = Vec::new());
    WARMED.with(|w| w.borrow_mut().clear());
    SCRATCH.with(|t| *t.borrow_mut() = Vec::new());
    GROUND.with(|g| *g.borrow_mut() = None);
    SPARE.with(|t| *t.borrow_mut() = Vec::new());
    LAST.with(|l| *l.borrow_mut() = None);
    MASKS.with(|m| *m.borrow_mut() = std::collections::HashMap::new());
    crate::ui::preview::presets_leave();
    crate::ui::setlive::reset();
}

/// The look a preset's picture is drawn with: what the preset sets, and of the rest (the
/// names on the ring, the shortcut in its middle) what its kind of menu has.
fn preset_look(p: &crate::config::Preset) -> crate::ui::overlay::radial::Look {
    let c = crate::config::get().menus[p.capture_menu.min(2) as usize];
    crate::ui::overlay::radial::Look {
        halo: p.menu_look == 1,
        focus: p.menu_focus.min(3),
        far: p.menu_far.clamp(30, 95) as f32 / 100.0,
        labels: c.menu_labels,
        keys: c.menu_keys,
        fav: p.menu_fav,
        order: p.menu_order,
        size: crate::ui::overlay::radial::size_of(p.menu_size),
        grad: p.menu_grad,
    }
}

/// The preset the settings are now (`config::preset_of`): None is "Custom". The size is the
/// one set, not the one a slider shows meanwhile.
pub fn preset_now() -> Option<usize> {
    crate::config::preset_of(&crate::config::get())
}

/// The number the slider shows while it is being dragged (0: it is not): the settings are
/// written once, when it is let go.
static SLIDING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How far the slider's knob stays from the ends of its track (design units).
const SLIDER_PAD: f32 = 9.0;
/// A row of the Shortcuts tab's list, and a row of the fixed keys under it.
const KEY_ROW: f32 = 36.0;
const FIXED_ROW: f32 = 21.0;
const KEYS_SUB_H: f32 = 28.0;
const KEYS_BODY: f32 = TOP + KEYS_SUB_H + 6.0;
const TOOL_KEY_ROW: f32 = 42.0;
const KEYS_SUBS: [&str; 2] = ["Global", "Annotation"];

/// Annotation tools shown in Settings > Shortcuts > Annotation (order matches `config::tool_shortcuts`).
pub const TOOL_SHORTCUT_ROWS: [(&str, Icon); crate::config::TOOL_SHORTCUTS] = [
    ("Arrow", Icon::Arrow),
    ("Line", Icon::Line),
    ("Rectangle", Icon::Rect),
    ("Ellipse", Icon::Ellipse),
    ("Pen", Icon::Pen),
    ("Highlighter", Icon::Marker),
    ("Text", Icon::Text),
    ("Step", Icon::Step),
    ("Blur / Pixelate", Icon::Blur),
    ("Spotlight", Icon::Spot),
    ("Eyedropper", Icon::Dropper),
    ("Select / Move", Icon::Move),
    ("Deselect tool", Icon::Close),
];

/// Active sub-tab on Shortcuts (`0` = Global, `1` = Annotation).
pub fn keys_sub() -> u8 {
    KEYS_SUB.with(|s| s.get())
}

/// Switches the Shortcuts sub-tab (`0` = Global, `1` = Annotation) and cancels tool key capture.
pub fn set_keys_sub(sub: u8) {
    CAPTURING_TOOL.with(|c| c.set(None));
    KEYS_SUB.with(|s| s.set(sub.min(1)));
}

/// Annotation tool shortcut index waiting for a key, if any.
pub fn capturing_tool() -> Option<usize> {
    CAPTURING_TOOL.with(|c| c.get())
}

/// Starts or toggles key capture for annotation tool shortcut `i`.
pub fn start_tool_capture(i: usize) {
    if i >= crate::config::TOOL_SHORTCUTS {
        return;
    }
    CAPTURING_TOOL.with(|c| {
        if c.get() == Some(i) {
            c.set(None);
        } else {
            c.set(Some(i));
        }
    });
}

/// Cancels any active annotation tool key capture.
pub fn end_tool_capture() {
    CAPTURING_TOOL.with(|c| c.set(None));
}

/// Saves a captured annotation tool key (`0` clears, `' '` or `A..=Z` binds) for the waiting slot.
pub fn set_captured_tool_key(key: u8) -> bool {
    let Some(i) = capturing_tool() else { return false };
    crate::config::set_tool_shortcut(i, key);
    CAPTURING_TOOL.with(|c| c.set(None));
    true
}

/// The About tab: how high its head and its three cards are, and where the cards begin.
const ABOUT_HEAD: f32 = 96.0;
const ABOUT_UP: f32 = 52.0;
const ABOUT_NET: f32 = 82.0;
const ABOUT_DONE: f32 = 100.0;

fn about_cards() -> [f32; 3] {
    let up = TOP + ABOUT_HEAD;
    let net = up + ABOUT_UP + GAP;
    [up, net, net + ABOUT_NET + GAP]
}

/// What was done with Skyshot on this computer, for the About tab's last card: a number and
/// what it counts, for each kind that was done at least once.
pub fn stats_tiles(st: &crate::config::Stats) -> Vec<(String, &'static str)> {
    let n = |v: u64| {
        let d = v.to_string();
        let mut out = String::new();
        for (i, c) in d.chars().enumerate() {
            if i > 0 && (d.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        out
    };
    [(st.shots, "screenshot", "screenshots"), (st.pages, "whole page", "whole pages"), (st.recordings, "recording", "recordings")].into_iter().filter(|(v, _, _)| *v > 0).map(|(v, one, many)| (n(v), if v == 1 { one } else { many })).collect()
}

/// The card of the keys that work in an open capture (Shortcuts tab), as [y, height].
fn fixed_keys() -> [f32; 2] {
    let n = panel::shortcut_acts().count() as f32;
    let rows = crate::ui::overlay::capture_keys().len().div_ceil(3) as f32;
    [KEYS_BODY + n * KEY_ROW + GAP + 28.0 + 22.0, rows * FIXED_ROW + 14.0]
}

/// The column of the `i`th of `n` keys of an open capture, in a card `cw` wide: how wide it is
/// and where it begins. Three across; a last row with fewer shares the width among those it
/// has, which are the longest names ("Copy at once", "Freeform area": they ended in "…"). A
/// last row that is full all the same gives its first, a short one (Undo), less than a third,
/// and the two long ones the rest.
fn fixed_col(i: usize, n: usize, cw: f32) -> (f32, f32) {
    let last = i / 3 == (n - 1) / 3;
    let in_row = if last { n - i / 3 * 3 } else { 3 };
    let w = cw - 24.0;
    if last && in_row == 3 {
        let (short, long) = (w * 0.24, w * 0.38);
        return if i % 3 == 0 { (short, 0.0) } else { (long, short + (i % 3 - 1) as f32 * long) };
    }
    let col = w / in_row as f32;
    (col, (i % 3) as f32 * col)
}

/// The number of entries the slider shows now.
pub fn history_max_shown() -> usize {
    match SLIDING.load(std::sync::atomic::Ordering::SeqCst) {
        0 => crate::history::max_items(),
        n => n,
    }
}

/// The number at `x` on the slider (design units, as the rectangles of `items`); `track` is
/// the rectangle of `Item::HistoryMax`. The track runs on a curve, 1 to `MOST_ITEMS` (1000):
/// the first half up to about 30, so that small numbers are as easy to set as large ones; the
/// number is rounded to a round one (to 5 from 20, to 10 from 50, to 25 from 200, to 50 from 500).
pub fn history_max_at(track: [f32; 4], x: f32) -> usize {
    let most = crate::history::MOST_ITEMS as f32;
    let t = ((x - track[0] - SLIDER_PAD) / (track[2] - 2.0 * SLIDER_PAD).max(1.0)).clamp(0.0, 1.0);
    let v = (t * most.ln()).exp();
    let step = match v {
        v if v < 20.0 => 1.0,
        v if v < 50.0 => 5.0,
        v if v < 200.0 => 10.0,
        v if v < 500.0 => 25.0,
        _ => 50.0,
    };
    ((v / step).round() * step).clamp(1.0, most) as usize
}

/// Where `n` lies along the history's slider, 0 to 1 (the curve of `history_max_at`).
pub fn history_max_along(n: usize) -> f32 {
    ((n.max(1) as f32).ln() / (crate::history::MOST_ITEMS as f32).ln()).clamp(0.0, 1.0)
}

/// The slider is pressed or dragged at `x`: it shows that number (nothing is written yet).
pub fn slide_history_max(v: &View, s: f32, x: f32) {
    let mut still = v.clone();
    still.slide = 0.0;
    if let Some((_, track)) = items(&still, s).into_iter().find(|(i, _)| *i == Item::HistoryMax) {
        SLIDING.store(history_max_at(track, x), std::sync::atomic::Ordering::SeqCst);
    }
}

/// The slider is let go: the number it shows is the setting now, and the history is cut to it.
pub fn commit_history_max() {
    let n = SLIDING.swap(0, std::sync::atomic::Ordering::SeqCst);
    if n != 0 && n != crate::history::max_items() {
        crate::config::update(|c| c.history_max = n);
        crate::history::settings_changed();
    }
}

/// The size of the toolbar and the round menu shown while its slider is dragged (0: it is
/// not), in per cent; written once, when it is let go.
static MENU_SLIDING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// (for the live preview's tests: the size a drag shows)
#[cfg(test)]
pub static MENU_SLIDING_FOR_TESTS: &std::sync::atomic::AtomicUsize = &MENU_SLIDING;
/// Which slider the button went down on: 0 none, 1 the history's, 2 the menu's size.
static HELD: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The smallest and largest size of the toolbar and the round menu, and the step between.
pub const MENU_SIZE_MIN: u16 = 50;
pub const MENU_SIZE_MAX: u16 = 150;
const MENU_SIZE_STEP: f32 = 5.0;

/// The size of the toolbar and the round menu the slider shows now, in per cent.
pub fn menu_size_shown() -> u16 {
    match MENU_SLIDING.load(std::sync::atomic::Ordering::SeqCst) {
        0 => crate::config::get().menu_size.clamp(MENU_SIZE_MIN, MENU_SIZE_MAX),
        n => n as u16,
    }
}

/// Whether the size's slider is held and dragged just now (the live preview follows it as it
/// is, and frames its menu anew once it is let go).
pub fn menu_size_held() -> bool {
    MENU_SLIDING.load(std::sync::atomic::Ordering::SeqCst) != 0
}

/// The size at `x` on its slider (design units); `track` is the rectangle of `Item::MenuSize`.
/// Steps of 5 %, so 100 is easy to find again.
pub fn menu_size_at(track: [f32; 4], x: f32) -> u16 {
    let t = ((x - track[0] - SLIDER_PAD) / (track[2] - 2.0 * SLIDER_PAD).max(1.0)).clamp(0.0, 1.0);
    let v = MENU_SIZE_MIN as f32 + t * (MENU_SIZE_MAX - MENU_SIZE_MIN) as f32;
    ((v / MENU_SIZE_STEP).round() * MENU_SIZE_STEP) as u16
}

/// Whether `i` is a slider: pressed, it follows the pointer until let go (`slide_start`).
pub fn is_slider(i: Item) -> bool {
    matches!(i, Item::HistoryMax | Item::MenuSize)
}

/// The button went down on the slider `i` at `x`: it shows the value there.
pub fn slide_start(i: Item, v: &View, s: f32, x: f32) {
    // The history's slider, pressed beside its knob: one step towards the press, and no more
    // while the button is held. Its knob is taken and dragged as any. (A press anywhere on the
    // track used to set that number at once, and letting go removed every entry over it: one
    // stray click could empty most of the history.)
    if i == Item::HistoryMax {
        let mut still = v.clone();
        still.slide = 0.0;
        if let Some((_, track)) = items(&still, s).into_iter().find(|(it, _)| *it == Item::HistoryMax) {
            let n = history_max_shown();
            let knob = track[0] + SLIDER_PAD + history_max_along(n) * (track[2] - 2.0 * SLIDER_PAD);
            if (x - knob).abs() > 12.0 {
                let dir = if x > knob { 1.0 } else { -1.0 };
                let mut at = knob;
                let mut next = n;
                while next == n && (track[0]..=track[0] + track[2]).contains(&at) {
                    at += dir * 0.5;
                    next = history_max_at(track, at);
                }
                SLIDING.store(next, std::sync::atomic::Ordering::SeqCst);
                HELD.store(0, std::sync::atomic::Ordering::SeqCst);
                return;
            }
        }
    }
    HELD.store(if i == Item::MenuSize { 2 } else { 1 }, std::sync::atomic::Ordering::SeqCst);
    slide(v, s, x);
}

/// The slider held follows the pointer to `x` (nothing is written yet).
pub fn slide(v: &View, s: f32, x: f32) {
    match HELD.load(std::sync::atomic::Ordering::SeqCst) {
        1 => slide_history_max(v, s, x),
        2 => {
            let mut still = v.clone();
            still.slide = 0.0;
            if let Some((_, track)) = items(&still, s).into_iter().find(|(i, _)| *i == Item::MenuSize) {
                MENU_SLIDING.store(menu_size_at(track, x) as usize, std::sync::atomic::Ordering::SeqCst);
            }
        }
        _ => {}
    }
}

/// A key on the slider `i` that Tab has reached: `step` -1 (Left) or 1 (Right) moves it one
/// step, -2 (Home) and 2 (End) to its ends. What it shows is the setting at once. True when
/// `i` is a slider.
pub fn slider_key(i: Item, step: i8) -> bool {
    match i {
        Item::MenuSize => {
            let now = crate::config::get().menu_size.clamp(MENU_SIZE_MIN, MENU_SIZE_MAX) as i32;
            let to = match step {
                -2 => MENU_SIZE_MIN as i32,
                2 => MENU_SIZE_MAX as i32,
                d => now + d as i32 * MENU_SIZE_STEP as i32,
            }
            .clamp(MENU_SIZE_MIN as i32, MENU_SIZE_MAX as i32) as u16;
            if to != now as u16 {
                crate::config::update(|c| c.menu_size = to);
            }
            true
        }
        Item::HistoryMax => {
            // (along its own curve, a step as a drag makes them: by 1, 5, 10, 25, 50)
            let (now, most) = (crate::history::max_items(), crate::history::MOST_ITEMS);
            let by = |n: usize| match n {
                n if n < 20 => 1,
                n if n < 50 => 5,
                n if n < 200 => 10,
                n if n < 500 => 25,
                _ => 50,
            };
            let to = match step {
                -2 => 1,
                2 => most,
                // (down by the step of the stretch below: from 50 to 45, as up from 45 to 50)
                d if d < 0 => now.saturating_sub(by(now.saturating_sub(1))).max(1),
                _ => (now + by(now)).min(most),
            };
            if to != now {
                crate::config::update(|c| c.history_max = to);
                crate::history::settings_changed();
            }
            true
        }
        _ => false,
    }
}

/// The slider is let go: what it shows is the setting now.
pub fn commit_slide() {
    HELD.store(0, std::sync::atomic::Ordering::SeqCst);
    commit_history_max();
    let n = MENU_SLIDING.swap(0, std::sync::atomic::Ordering::SeqCst) as u16;
    if n != 0 && n != crate::config::get().menu_size {
        crate::config::update(|c| c.menu_size = n);
    }
}

/// The settings window is closing: a drag of a slider that was under way ends as if the
/// button was let go (the number it showed must not stay on show without being the setting).
pub fn end_slide() {
    commit_slide();
}

/// The switch "Keep the clipboard history after a restart" is clicked.
/// "Keep a clipboard history" is clicked. Turned off, nothing new enters the history; what it
/// holds stays until it is cleared, and a note says so.
pub fn toggle_history_on() {
    crate::config::update(|c| c.history_on = !c.history_on);
    crate::history::settings_changed();
    #[cfg(not(test))]
    if !crate::config::get().history_on {
        crate::notify("Clipboard history is off", "Nothing new is kept. What it holds stays until you clear it in the history.");
    }
}

pub fn toggle_history_keep() {
    crate::config::update(|c| c.history_keep = !c.history_keep);
    crate::history::settings_changed();
}

/// What the window shows at this moment.
#[derive(Clone)]
pub struct View {
    pub tab: usize,
    pub hover: Option<Item>,
    /// How far the hover highlight has faded in, 0 to 1.
    pub hover_a: f32,
    /// Where each switch's knob is, 0 (off) to 1 (on): the panel's six, guide lines, then the
    /// two of sharing.
    pub knobs: [f32; SWITCHES],
    /// How far the tab's content is still shifted to the side (design units): it slides in.
    pub slide: f32,
    /// How high the panel is drawn at this moment (design units): it glides to the tab's own
    /// height when the tab changes. 0: the tab's own height at once.
    pub height: f32,
    /// What the keyboard has reached with Tab (Space or Enter then works it), if anything.
    pub focus: Option<Item>,
}

/// What Tab goes through on the tab shown, in order: every switch, choice, button and link
/// (not the tabs: Ctrl+Tab and the arrows go through those).
pub fn focusable(v: &View, s: f32) -> Vec<Item> {
    // (the two sliders too: Left, Right, Home and End move the one reached, `slider_key`)
    items(v, s).into_iter().map(|(i, _)| i).filter(|i| !matches!(i, Item::Tab(_) | Item::Close | Item::Row(_))).collect()
}

/// The next part for Tab (Shift+Tab: the one before), round the tab.
pub fn focus_step(v: &View, s: f32, back: bool) -> Option<Item> {
    let all = focusable(v, s);
    if all.is_empty() {
        return None;
    }
    let at = v.focus.and_then(|f| all.iter().position(|i| *i == f));
    let n = all.len();
    let k = match (at, back) {
        (None, false) => 0,
        (None, true) => n - 1,
        (Some(i), false) => (i + 1) % n,
        (Some(i), true) => (i + n - 1) % n,
    };
    Some(all[k])
}

/// The height a tab needs: down to its lowest card or part, with room under it, and never
/// less than the column of tabs with the version under it needs.
pub fn tab_height(v: &View, s: f32) -> f32 {
    let (cards, its) = build(v, s);
    let low = cards.iter().map(|c| c[0] + c[1]).chain(its.iter().map(|(_, r)| r[1] + r[3])).fold(0.0f32, f32::max);
    let least = TOP + TABS.len() as f32 * 40.0 + 74.0;
    (low + 26.0).max(least).min(H).round()
}

/// The least height the Appearance tab has with the kind of menu `menu` chosen (the options
/// that open and shut all shut): the live preview keeps its menu to what shows of it then.
pub fn look_height(menu: u8) -> f32 {
    let (cx, cw) = content();
    let (cards, _, _) = look_tab(cx, cw, 0.0, (menu != 0) as u8 as f32);
    let low = cards.iter().map(|c| c[0] + c[1]).fold(0.0f32, f32::max);
    (low + 26.0).max(TOP + TABS.len() as f32 * 40.0 + 74.0).min(H).round()
}

/// How high the panel is drawn now.
pub fn shown_height(v: &View, s: f32) -> f32 {
    if v.height > 0.0 {
        v.height.min(H)
    } else {
        tab_height(v, s)
    }
}

/// How the switches stand now: the panel's six, guide lines, then the two of sharing.
pub fn switches() -> [bool; SWITCHES] {
    let t = panel::toggles();
    let c = crate::config::get();
    // (the right-click entries: a portable copy goes by this PC, not by its settings)
    #[cfg(windows)]
    let desk = crate::desktop_menu_on();
    #[cfg(not(windows))]
    let desk = c.desktop_menu;
    [t[0], t[1], t[2], t[3], t[4], t[5], c.guides, c.share_clip, c.share_pictures, c.history_keep, c.share_pins, c.menu_labels, c.menu_keys, c.menu_fav, c.menu_order, desk, c.menu_grad, c.window_shadow, c.sounds, c.sharper_ocr, c.history_on, c.rec_sound, c.rec_mic]
}

/// A switch of the Menu tab is clicked.
pub fn toggle_menu_switch(i: u8) {
    crate::config::update(|c| match i {
        0 => c.menu_labels = !c.menu_labels,
        1 => c.menu_keys = !c.menu_keys,
        2 => c.menu_fav = !c.menu_fav,
        _ => c.menu_order = !c.menu_order,
    });
}

/// A chip of the Menu tab is clicked.
pub fn pick_menu(item: Item) {
    crate::config::update(|c| match item {
        // (each kind of menu brings back its own look, size, countdown and switches)
        Item::Menu(i) => c.choose_menu(i),
        Item::Look(i) => c.menu_look = i.min(1),
        Item::Focus(i) => c.menu_focus = i.min(3),
        Item::Far(i) => c.menu_far = FARS[(i as usize).min(FARS.len() - 1)],
        Item::Count(i) => c.countdown = i.min(2),
        Item::Grad => c.menu_grad = !c.menu_grad,
        // (a preset: everything it holds at once; the theme and the rest stay)
        Item::Preset(i) => crate::config::PRESETS[(i as usize).min(crate::config::PRESETS.len() - 1)].apply(c),
        _ => {}
    });
}

/// The content's left edge and width.
fn content() -> (f32, f32) {
    (SIDE + 16.0, W - SIDE - 16.0 - P)
}

/// A row of chips at `y`: its chips, from the right edge inward, then the row itself (after
/// them: a chip wins where it lies).
fn chip_row(it: &mut Vec<(Item, [f32; 4])>, opt: Opt, cx: f32, cw: f32, y: f32) {
    let row = chips_of(opt);
    let mut x = cx + cw - 12.0 - row.wide();
    for (i, (_, w)) in row.chips.iter().enumerate() {
        it.push((row.item(i), [x, y + (CROW - 26.0) / 2.0, *w, 26.0]));
        x += w;
    }
    it.push((Item::Row(opt), [cx, y, cw, CROW]));
}

/// A group of options of the Appearance tab that opens and shuts: which card it is in
/// (`build`'s cards, by place), where it begins, how high it is when open, and how far open
/// it is now.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Group {
    card: usize,
    top: f32,
    full: f32,
    open: f32,
}

/// The Appearance tab laid out with its two groups `far` and `ring` open that far (0 to 1):
/// the cards, every part (those of a group at the places they have when it is open), and the
/// groups. Everything that applies to every kind of menu stands above the two groups and
/// never moves.
fn look_tab(cx: f32, cw: f32, far: f32, ring: f32) -> (Vec<[f32; 2]>, Vec<(Item, [f32; 4])>, [Group; 2]) {
    let mut cards = Vec::new();
    let mut it: Vec<(Item, [f32; 4])> = Vec::new();
    // The kind of menu: the first choice.
    let mut y = TOP;
    cards.push([y, CROW]);
    chip_row(&mut it, Opt::Menu, cx, cw, y);
    y += CROW + GAP;
    // The theme of all of Skyshot, the menu's look and size, how a countdown looks.
    let delays = crate::ui::overlay::DELAYS;
    cards.push([y, if delays { 4.0 } else { 3.0 } * CROW]);
    chip_row(&mut it, Opt::Theme, cx, cw, y);
    chip_row(&mut it, Opt::Look, cx, cw, y + CROW);
    it.push((Item::MenuSize, [cx + cw - 12.0 - 190.0, y + 2.0 * CROW, 190.0, CROW]));
    it.push((Item::Row(Opt::Size), [cx, y + 2.0 * CROW, cw, CROW]));
    if delays {
        chip_row(&mut it, Opt::Count, cx, cw, y + 3.0 * CROW);
    }
    y += if delays { 4.0 } else { 3.0 } * CROW + GAP;
    // The switches every kind of menu has.
    cards.push([y, 3.0 * ROW]);
    it.push((Item::MenuSw(2), [cx, y, cw, ROW]));
    it.push((Item::MenuSw(3), [cx, y + ROW, cw, ROW]));
    it.push((Item::Grad, [cx, y + 2.0 * ROW, cw, ROW]));
    y += 3.0 * ROW + GAP;
    // What goes see-through, and under it, while something does, how solid it stays.
    let g_far = Group { card: cards.len(), top: y + CROW, full: CROW, open: far };
    cards.push([y, CROW + far * CROW]);
    chip_row(&mut it, Opt::See, cx, cw, y);
    chip_row(&mut it, Opt::Far, cx, cw, y + CROW);
    y += CROW + far * CROW + GAP * ring;
    // What only the rings have: their names, and the shortcut in the middle.
    let g_ring = Group { card: cards.len(), top: y, full: RING_ONLY as f32 * ROW, open: ring };
    cards.push([y, ring * RING_ONLY as f32 * ROW]);
    for i in 0..RING_ONLY {
        it.push((Item::MenuSw(i as u8), [cx, y + i as f32 * ROW, cw, ROW]));
    }
    (cards, it, [g_far, g_ring])
}

/// The group an option of the Appearance tab opens and shuts with (0 the far side's, 1 the
/// rings'), if it is in one.
fn group_of(item: Item) -> Option<usize> {
    match opt_of(item)? {
        Opt::Far => Some(0),
        Opt::Names | Opt::Keys => Some(1),
        _ => None,
    }
}

/// The cards (top, height) and the clickable parts of the chosen tab, in design units.
fn build(v: &View, s: f32) -> (Vec<[f32; 2]>, Vec<(Item, [f32; 4])>) {
    let (cx, cw) = content();
    let mut cards = Vec::new();
    let mut it: Vec<(Item, [f32; 4])> = Vec::new();
    let chip = |label: &str| text::measure(label, Font::Small, s).0 as f32 / s + 16.0;
    match v.tab {
        0 => {
            // Start with the system, the note, the sounds. (The theme is on the Appearance tab,
            // the updates on the About tab.)
            cards.push([TOP, 3.0 * ROW]);
            it.push((Item::P(PItem::Toggle(5)), [cx, TOP, cw, ROW]));
            it.push((Item::P(PItem::Toggle(1)), [cx, TOP + ROW, cw, ROW]));
            it.push((Item::Sounds, [cx, TOP + 2.0 * ROW, cw, ROW]));
            // The clipboard history: kept at all, kept after a restart, and how many entries.
            let y = TOP + 3.0 * ROW + GAP;
            cards.push([y, 3.0 * ROW]);
            it.push((Item::HistoryOn, [cx, y, cw, ROW]));
            it.push((Item::HistoryKeep, [cx, y + ROW, cw, ROW]));
            it.push((Item::HistoryMax, [cx + cw - 12.0 - 190.0, y + 2.0 * ROW, 190.0, ROW]));
        }
        1 => {
            // (with the desktop's right-click entry on offer, one row more)
            // (and that row grows when its second line needs two)
            let desk = if offers_desktop_menu() { desktop_lines(s).1 } else { 0.0 };
            cards.push([TOP, CAPTURE_ROWS * ROW + desk]);
            it.push((Item::Guides, [cx, TOP, cw, ROW]));
            for (k, i) in [0usize, 2, 3].into_iter().enumerate() {
                it.push((Item::P(PItem::Toggle(i)), [cx, TOP + (k + 1) as f32 * ROW, cw, ROW]));
            }
            if crate::ui::overlay::backdrop::WIN_SHADOW {
                it.push((Item::WinShadow, [cx, TOP + 4.0 * ROW, cw, ROW]));
            }
            if SHARPER {
                it.push((Item::Sharper, [cx, TOP + (CAPTURE_ROWS - 1.0) * ROW, cw, ROW]));
            }
            if offers_desktop_menu() {
                it.push((Item::DesktopMenu, [cx, TOP + CAPTURE_ROWS * ROW, cw, desk]));
            }
            let mut y = TOP + CAPTURE_ROWS * ROW + desk + GAP;
            // Sound in recordings: the computer's and the microphone's.
            if REC_SOUND {
                cards.push([y, 2.0 * ROW]);
                for i in 0..2u8 {
                    it.push((Item::RecSound(i), [cx, y + i as f32 * ROW, cw, ROW]));
                }
                y += 2.0 * ROW + GAP;
            }
            cards.push([y, 2.0 * FOLD]);
            for i in 0..2 {
                it.push((Item::P(PItem::Change(i)), [cx + cw - 12.0 - 72.0, y + i as f32 * FOLD + 12.0, 72.0, 26.0]));
                it.push((Item::P(PItem::Folder(i)), [cx, y + i as f32 * FOLD, cw, FOLD]));
            }
        }
        PRESETS_TAB => {
            // The three presets, side by side: each a picture of its menu over its words.
            cards.push([TOP, PRESET_CARD]);
            let n = crate::config::PRESETS.len();
            let tile = (cw - 24.0 - 8.0 * (n - 1) as f32) / n as f32;
            for i in 0..n {
                it.push((Item::Preset(i as u8), [cx + 12.0 + i as f32 * (tile + 8.0), TOP + PRESET_HEAD, tile, PRESET_TILE]));
            }
        }
        LOOK_TAB => {
            // (a group that is shut has no parts to point at or to click)
            let (far, ring) = reveal();
            let (c, parts, groups) = look_tab(cx, cw, far, ring);
            cards = c.into_iter().filter(|c| c[1] > 0.5).collect();
            it = parts.into_iter().filter(|(i, _)| group_of(*i).map(|g| groups[g].open > 0.5).unwrap_or(true)).collect();
        }
        KEYS_TAB => {
            it.push((Item::KeysSub(0), [cx + 2.0, TOP + 2.0, 102.0, KEYS_SUB_H - 4.0]));
            it.push((Item::KeysSub(1), [cx + 104.0, TOP + 2.0, 102.0, KEYS_SUB_H - 4.0]));
            if keys_sub() == 0 {
                let n = panel::shortcut_acts().count() as f32;
                cards.push([KEYS_BODY, n * KEY_ROW]);
                for (i, k) in panel::key_labels().iter().enumerate() {
                    let c = chip(k) + 4.0;
                    it.push((Item::P(PItem::Key(i)), [cx + cw - 12.0 - c, KEYS_BODY + i as f32 * KEY_ROW + (KEY_ROW - 24.0) / 2.0, c, 24.0]));
                }
                let c = chip("Reset to defaults") + 8.0;
                it.push((Item::ResetKeys, [cx + cw - c, KEYS_BODY + n * KEY_ROW + GAP, c, 28.0]));
                // (under them: the keys that work while a capture is open, which do not change)
                let [y, h] = fixed_keys();
                cards.push([y, h]);
            } else {
                let rows = crate::config::TOOL_SHORTCUTS.div_ceil(2) as f32;
                let col_w = cw / 2.0;
                cards.push([KEYS_BODY, rows * TOOL_KEY_ROW]);
                let tool_keys = crate::config::tool_shortcuts();
                let waiting = capturing_tool();
                for i in 0..crate::config::TOOL_SHORTCUTS {
                    let col = (i % 2) as f32;
                    let row = (i / 2) as f32;
                    let cell_x = cx + col * col_w;
                    let cell_y = KEYS_BODY + row * TOOL_KEY_ROW;
                    let lbl = if waiting == Some(i) { "Press key…".to_string() } else { crate::config::tool_shortcut_label(tool_keys[i]) };
                    let c = (chip(&lbl) + 4.0).max(40.0);
                    it.push((Item::ToolKey(i), [cell_x + col_w - 10.0 - c, cell_y + (TOOL_KEY_ROW - 24.0) / 2.0, c, 24.0]));
                }
                let c = chip("Reset to defaults") + 8.0;
                it.push((Item::ResetToolKeys, [cx + cw - c, KEYS_BODY + rows * TOOL_KEY_ROW + GAP, c, 28.0]));
            }
        }
        DEVICES_TAB => {
            let n = crate::sync::view();
            let rows = if n.in_group { (1 + n.peers.len()).min(5) } else { 2 };
            cards.push([TOP, rows as f32 * 38.0 + 8.0]);
            let mut y = TOP + rows as f32 * 38.0 + 8.0 + GAP;
            // (in a group: what is shared, three switches)
            if n.in_group {
                cards.push([y, 3.0 * 44.0]);
                it.push((Item::ShareClip, [cx, y, cw, 44.0]));
                it.push((Item::SharePictures, [cx, y + 44.0, cw, 44.0]));
                it.push((Item::SharePins, [cx, y + 88.0, cw, 44.0]));
                y += 3.0 * 44.0 + GAP;
            }
            it.push((Item::OpenDevices, [cx + cw - 132.0, y, 132.0, 32.0]));
        }
        _ => {
            // Updates (the switch, when it last looked, and looking now), what goes over the
            // network, what was done with Skyshot here; the buttons stand at the tab's foot.
            let [up, net, done] = about_cards();
            cards.push([up, ABOUT_UP]);
            if crate::ui::store_copy() {
                // (from the Store: no switch; the chip opens Skyshot's Store page. The Mac App
                // Store build has none until Skyshot has its App Store id)
                if cfg!(windows) {
                    let c = chip("Open Store") + 16.0;
                    it.push((Item::P(PItem::CheckNow), [cx + cw - 12.0 - c, up + (ABOUT_UP - 22.0) / 2.0, c, 22.0]));
                }
            } else {
                let c = chip("Check now").max(chip("Checking") + 16.0);
                it.push((Item::P(PItem::CheckNow), [cx + cw - 12.0 - 36.0 - 10.0 - c, up + (ABOUT_UP - 22.0) / 2.0, c, 22.0]));
                it.push((Item::P(PItem::Toggle(UPDATES)), [cx, up, cw, ABOUT_UP]));
            }
            cards.push([net, ABOUT_NET]);
            cards.push([done, ABOUT_DONE]);
            // The buttons at the tab's foot, in one row that is as wide as the cards above it:
            // what room is left over is shared out among them, so the last one ends where
            // the cards end.
            // (over them, "Send feedback" in a row of its own)
            let feed = done + ABOUT_DONE + GAP;
            cards.push([feed, ABOUT_FEED]);
            it.push((Item::Link(FEEDBACK), [cx, feed, cw, ABOUT_FEED]));
            let y = feed + ABOUT_FEED + 22.0;
            let mut row: Vec<(Item, f32)> = Vec::new();
            // (a portable copy is neither installed nor removed: it is a folder of the user's)
            #[cfg(windows)]
            if crate::config::portable().is_none() {
                let (item, label) = if crate::installed() { (PItem::Uninstall, "Uninstall") } else { (PItem::Install, "Install") };
                row.push((Item::P(item), chip(label) + 22.0));
            }
            for (i, (label, _)) in LINKS.iter().enumerate().filter(|(i, _)| *i != FEEDBACK) {
                row.push((Item::Link(i), chip(label)));
            }
            if crate::ui::welcome::HERE {
                row.push((Item::Welcome, chip("Show welcome")));
            }
            let gaps = 8.0 * row.len().saturating_sub(1) as f32;
            // (each as wide as its words need at least; should they ever not fit, each gives
            // up the same, so that the row still ends with the cards)
            let more = (cw - gaps - row.iter().map(|(_, w)| *w).sum::<f32>()) / row.len().max(1) as f32;
            let mut x = cx;
            for (item, w) in row {
                it.push((item, [x, y, w + more, 30.0]));
                x += w + more + 8.0;
            }
        }
    }
    (cards, it)
}

/// "1,240 screenshots · 12 whole pages · 37 recordings · since November 2026": only what was
/// done at least once; None before anything was.
pub fn stats_line(st: &crate::config::Stats) -> Option<String> {
    let n = |v: u64| {
        // (thousands apart, as English writes them)
        let d = v.to_string();
        let mut out = String::new();
        for (i, c) in d.chars().enumerate() {
            if i > 0 && (d.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        out
    };
    let mut parts = Vec::new();
    for (v, one, many) in [(st.shots, "screenshot", "screenshots"), (st.pages, "whole page", "whole pages"), (st.recordings, "recording", "recordings")] {
        if v > 0 {
            parts.push(format!("{} {}", n(v), if v == 1 { one } else { many }));
        }
    }
    if parts.is_empty() {
        return None;
    }
    if st.since > 0 {
        // The month and year of a day count since 1970 (the civil calendar, no time zones:
        // a month is all this says).
        let z = (st.since / 86_400) as i64 + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
        const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        parts.push(format!("since {} {}", MONTHS[(month - 1) as usize], year));
    }
    Some(parts.join(" · "))
}

/// Every clickable part as (item, [x, y, w, h]) in design units.
pub fn items(v: &View, s: f32) -> Vec<(Item, [f32; 4])> {
    let mut out = vec![(Item::Close, [W - P - 24.0, P - 6.0, 28.0, 28.0])];
    for i in 0..TABS.len() {
        out.push((Item::Tab(i), [12.0, TOP + i as f32 * 40.0, SIDE - 24.0, 36.0]));
    }
    out.extend(build(v, s).1);
    out
}

/// One thing the window's picture is made of, as it is drawn: a shape, an icon, a line of
/// text, with everything it is drawn from (in pixels). The picture is the list of them, drawn
/// in order (`record` makes the list, `play` draws it). Two frames are told apart by their
/// lists, so only the rows of the window where they differ are drawn again (`draw`).
#[derive(Clone, PartialEq)]
enum Op {
    /// The window's glass with its shadow, the darker column of tabs, and the logo: the
    /// ground everything else lies on, for a panel so high (design units).
    Ground(f32),
    RRect([f32; 5], u32, u8),
    Stroke([f32; 6], u32, u8),
    Rect([f32; 4], u32, u8),
    Circle([f32; 3], u32, u8),
    Tile([f32; 6], bool, bool),
    Icon(Icon, [f32; 4], u32),
    Logo([f32; 3]),
    Spinner([f32; 5], u32),
    /// A preset's picture (ui/preview.rs); `tick` differs from frame to frame while it plays.
    Preset(u8, crate::ui::overlay::radial::Look, [i32; 4], f32, u64),
    /// A line of text in a font of the interface (`FONTS`), or in a size of its own.
    Text(String, i32, i32, u8, u32),
    Big(String, i32, i32, f32, u32),
}

const FONTS: [Font; 4] = [Font::Body, Font::Strong, Font::Small, Font::Title];

/// An `Op` and the rows of the window it may touch (from, to).
#[derive(Clone, PartialEq)]
struct Laid {
    op: Op,
    y0: i32,
    y1: i32,
}

/// What `record` draws into: it takes the shapes as the drawing code names them (the
/// functions below stand for those of draw.rs) and keeps them as a list.
struct Rec {
    ops: Vec<Laid>,
    lh: i32,
    /// How high a line of each font is (pixels), measured once.
    line: [i32; 4],
}

impl Rec {
    fn new(lh: i32, s: f32) -> Rec {
        Rec { ops: Vec::with_capacity(256), lh, line: FONTS.map(|f| text::measure("Ag", f, s).1) }
    }

    /// `op`, which touches no row outside y0..y1 (a little room is added).
    fn push(&mut self, op: Op, y0: f32, y1: f32) {
        self.ops.push(Laid { op, y0: (y0.floor() as i32 - 2).clamp(0, self.lh), y1: (y1.ceil() as i32 + 2).clamp(0, self.lh) });
    }
}

fn fill_rrect(pm: &mut Rec, x: f32, y: f32, w: f32, h: f32, r: f32, rgb: u32, a: u8) {
    pm.push(Op::RRect([x, y, w, h, r], rgb, a), y, y + h);
}

fn stroke_rrect(pm: &mut Rec, x: f32, y: f32, w: f32, h: f32, r: f32, sw: f32, rgb: u32, a: u8) {
    pm.push(Op::Stroke([x, y, w, h, r, sw], rgb, a), y - sw, y + h + sw);
}

fn fill_rect(pm: &mut Rec, x: f32, y: f32, w: f32, h: f32, rgb: u32, a: u8) {
    pm.push(Op::Rect([x, y, w, h], rgb, a), y, y + h);
}

fn fill_circle(pm: &mut Rec, cx: f32, cy: f32, r: f32, rgb: u32, a: u8) {
    pm.push(Op::Circle([cx, cy, r], rgb, a), cy - r, cy + r);
}

#[allow(clippy::too_many_arguments)]
fn hover_tile(pm: &mut Rec, x: f32, y: f32, w: f32, h: f32, r: f32, on: f32, danger: bool, strong: bool, sc: f32) {
    // (as draw.rs has it: nothing where it does not show; its glow reaches a little outside)
    if on <= 0.01 || w <= 0.0 || h <= 0.0 {
        return;
    }
    pm.push(Op::Tile([x, y, w, h, r, on], danger, strong), y - 6.0 * sc, y + h + 6.0 * sc);
}

fn draw_icon(pm: &mut Rec, icon: Icon, cx: f32, cy: f32, size: f32, rgb: u32) {
    draw_icon_turned(pm, icon, cx, cy, size, rgb, 0.0);
}

fn draw_icon_turned(pm: &mut Rec, icon: Icon, cx: f32, cy: f32, size: f32, rgb: u32, deg: f32) {
    pm.push(Op::Icon(icon, [cx, cy, size, deg], rgb), cy - size, cy + size);
}

fn draw_logo(pm: &mut Rec, x: f32, y: f32, size: f32) {
    pm.push(Op::Logo([x, y, size]), y, y + size);
}

fn draw_spinner(pm: &mut Rec, cx: f32, cy: f32, r: f32, a0: f32, w: f32, rgb: u32) {
    pm.push(Op::Spinner([cx, cy, r, a0, w], rgb), cy - r - w, cy + r + w);
}

/// What a list is drawn for: the picture's size, the scaling, the blurred screen behind.
struct Ctx<'a> {
    lw: i32,
    lh: i32,
    s: f32,
    bd: Option<&'a Pixmap>,
}

/// A quick sum of the blurred screen behind the window, to tell one from another.
fn sum_of(bd: Option<&Pixmap>) -> u64 {
    bd.map(|b| b.data().iter().step_by(61).fold(b.data().len() as u64, |a, &x| a.wrapping_mul(31).wrapping_add(x as u64))).unwrap_or(0)
}

/// What the window's ground is filled from, besides its height.
fn ground_key(c: &Ctx) -> (i32, i32, u32, u8, u64) {
    (c.lw, c.lh, c.s.to_bits(), theme(), sum_of(c.bd))
}

/// The ground kept for a panel `hh` units high, if that is the one kept.
fn ground_kept(c: &Ctx, hh: f32) -> Option<std::rc::Rc<Vec<u8>>> {
    let key = ground_key(c);
    GROUND.with(|g| g.borrow().as_ref().filter(|(k, h, _)| *k == key && *h == hh.to_bits()).map(|(_, _, px)| px.clone()))
}

/// The window's glass, filled once for each theme (`h`: how high the panel is at most, in
/// pixels) and kept while the window is open: changing the theme then fills no glass (it was
/// 5 ms of the frame that showed it, at 200 %; `warm` fills the others ahead).
fn glass_of(c: &Ctx, h: f32) -> std::rc::Rc<Vec<u8>> {
    let key = ground_key(c);
    let o = M * c.s;
    GLASS.with(|g| {
        let mut g = g.borrow_mut();
        if let Some((_, px)) = g.iter().find(|(k, px)| *k == key && px.len() == (c.lw * c.lh * 4) as usize) {
            return px.clone();
        }
        let px = std::rc::Rc::new(glass::panel_glass(c.lw, c.lh, c.bd, o, o, W * c.s, h, 14.0 * c.s, c.s, 132));
        // (one for each theme: one for another place, size or backdrop is let go)
        g.retain(|(k, _)| (k.0, k.1, k.2, k.4) == (key.0, key.1, key.2, key.4) && k.3 != key.3);
        g.push((key, px.clone()));
        px
    })
}

/// Draws the ground of the window for a panel `hh` units high into `px`, a picture of the
/// window's size that holds nothing: its shadow and glass, the darker column of tabs that
/// follows its left corners, and the logo. The glass itself is filled once, for the tallest
/// the window is, and kept (`GLASS`).
fn ground_into(px: &mut [u8], c: &Ctx, hh: f32) {
    let (lw, lh, s) = (c.lw, c.lh, c.s);
    let o = M * s;
    let u = |x: f32| o + x * s;
    let bottom = u(hh).round();
    let kept = glass_of(c, (u(H).round() - o).max(bottom - o));
    let Some(mut pm) = PixmapMut::from_bytes(px, lw as u32, lh as u32) else { return };
    glass::panel_kept(&mut pm, &kept, o, o, W * s, bottom - o, 14.0 * s, s);
    // The column of tabs: a darker strip that follows the window's left corners.
    let (x0, y0, x1, y1, r) = (u(0.0) + 1.0, u(0.0) + 1.0, u(SIDE).round(), bottom - 1.0, 13.0 * s);
    let k = r * 0.5523;
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + r, y0);
    pb.line_to(x1, y0);
    pb.line_to(x1, y1);
    pb.line_to(x0 + r, y1);
    pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
    pb.line_to(x0, y0 + r);
    pb.cubic_to(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0);
    pb.close();
    if let Some(p) = pb.finish() {
        pm.fill_path(&p, &paint(0x000000, la(30)), FillRule::Winding, Transform::identity(), None);
    }
    crate::draw::fill_rect(&mut pm, u(SIDE).round(), u(0.0) + 1.0, 1.0, hh * s - 2.0, layer(), la(20));
    crate::draw::draw_logo(&mut pm, u(18.0), u(16.0), 30.0 * s);
}

/// The ground of the window for a panel `hh` units high, kept while the height stays: a
/// strip of the window that is drawn again begins as a copy of its rows.
fn ground(c: &Ctx, hh: f32) -> std::rc::Rc<Vec<u8>> {
    if let Some(px) = ground_kept(c, hh) {
        return px;
    }
    // (the picture of the height before is drawn over, where nobody else holds it)
    let mut px = GROUND.with(|g| g.borrow_mut().take()).and_then(|(_, _, px)| std::rc::Rc::try_unwrap(px).ok()).unwrap_or_default();
    px.clear();
    px.resize((c.lw * c.lh) as usize * 4, 0);
    ground_into(&mut px, c, hh);
    let px = std::rc::Rc::new(px);
    GROUND.with(|g| *g.borrow_mut() = Some((ground_key(c), hh.to_bits(), px.clone())));
    px
}

/// A line of text as it was drawn once: how much of each pixel of its box it covers.
struct Mask {
    w: i32,
    h: i32,
    a: Vec<u8>,
}

/// Lays a line of text into `buf` at (x, y): `big` is its height in pixels where it is not in
/// a font of the interface (`font`). The same pixels as `text::draw` leaves, which is asked
/// once for each line and colour: it draws through the system each time, and the window's
/// many lines were most of a frame. (Kept only where `text::draw` lays its ink on the way
/// this does: Windows. Elsewhere it is asked every time.)
#[allow(clippy::too_many_arguments)]
fn lay_text(buf: &mut [u8], lw: i32, lh: i32, x: i32, y: i32, t: &str, font: u8, big: Option<f32>, rgb: u32, s: f32) {
    let direct = |buf: &mut [u8]| match big {
        Some(px) => text::draw_px(buf, lw, lh, x, y, t, px, rgb),
        None => text::draw(buf, lw, lh, x, y, t, FONTS[font as usize], rgb, 255, s),
    };
    if !cfg!(windows) || t.is_empty() {
        return direct(buf);
    }
    let key = (t.to_string(), font, big.map(|p| p.to_bits()).unwrap_or(0), rgb, s.to_bits());
    if !ready_mask(&key, t, font, big, rgb, s) {
        return direct(buf);
    }
    MASKS.with(|m| {
        let m = m.borrow();
        let mask = &m[&key];
        let (r, g, b) = ((rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff);
        let (x0, x1) = ((-x).clamp(0, mask.w), (lw - x).clamp(0, mask.w));
        if x1 <= x0 {
            return;
        }
        for j in (-y).clamp(0, mask.h)..(lh - y).clamp(0, mask.h) {
            let row = &mask.a[(j * mask.w + x0) as usize..(j * mask.w + x1.max(x0)) as usize];
            let dst = &mut buf[(((y + j) * lw + x + x0) * 4) as usize..(((y + j) * lw + x + x1.max(x0)) * 4) as usize];
            for (d, a) in dst.chunks_exact_mut(4).zip(row) {
                let a = *a as u32;
                if a == 0 {
                    continue;
                }
                let inv = 255 - a;
                d[0] = ((b * a + d[0] as u32 * inv) / 255) as u8;
                d[1] = ((g * a + d[1] as u32 * inv) / 255) as u8;
                d[2] = ((r * a + d[2] as u32 * inv) / 255) as u8;
                d[3] = (a + d[3] as u32 * inv / 255).min(255) as u8;
            }
        }
    })
}

/// Makes the mask of a line of text (`lay_text`) when it is not kept yet. False for a line
/// that is not kept so (too long for one go: `text::draw` draws it in pieces).
fn ready_mask(key: &(String, u8, u32, u32, u32), t: &str, font: u8, big: Option<f32>, rgb: u32, s: f32) -> bool {
    MASKS.with(|m| {
        let mut m = m.borrow_mut();
        if m.contains_key(key) {
            return true;
        }
        let (w, h) = match big {
            Some(px) => text::measure_px(t, px),
            None => text::measure(t, FONTS[font as usize], s),
        };
        // (a line too long for one go is drawn in pieces by `text::draw`: left to it)
        if w <= 0 || h <= 0 || w > 1200 || h > 200 {
            return false;
        }
        // (drawn on nothing: what is left of each pixel's fourth number is how much of it the
        // ink covers)
        let mut px = vec![0u8; (w * h * 4) as usize];
        match big {
            Some(p) => text::draw_px(&mut px, w, h, 0, 0, t, p, rgb),
            None => text::draw(&mut px, w, h, 0, 0, t, FONTS[font as usize], rgb, 255, s),
        }
        if m.len() > 1500 {
            m.clear();
        }
        m.insert(key.clone(), Mask { w, h, a: px.chunks_exact(4).map(|p| p[3]).collect() });
        true
    })
}

/// Draws the list `ops` into `buf`: all of it, or with `rows` only what touches one of those
/// strips of rows (from, to). Then every row of `rows` holds what a drawing of the whole list
/// would leave there; other rows may hold anything (the caller draws into a spare picture and
/// takes the rows it asked for).
fn play(buf: &mut [u8], c: &Ctx, ops: &[Laid], rows: Option<&[(i32, i32)]>) {
    let (lw, lh, s) = (c.lw, c.lh, c.s);
    for l in ops {
        if rows.map(|r| !r.iter().any(|(a, b)| l.y1 > *a && l.y0 < *b)).unwrap_or(false) {
            continue;
        }
        match &l.op {
            Op::Ground(hh) => match rows {
                Some(rows) => {
                    let px = ground(c, *hh);
                    for (a, b) in rows {
                        let (a, b) = ((a * lw) as usize * 4, (b * lw) as usize * 4);
                        buf[a..b].copy_from_slice(&px[a..b]);
                    }
                }
                // (all of the window: from the one kept for this height, or, while the height
                // glides and each frame has another, drawn straight into the picture)
                // (a height asked for a second time running is kept: it has stopped gliding)
                None => match ground_kept(c, *hh).or_else(|| (SEEN.with(|h| h.replace(hh.to_bits())) == hh.to_bits()).then(|| ground(c, *hh))) {
                    Some(px) => buf.copy_from_slice(&px),
                    None => {
                        buf.fill(0);
                        ground_into(buf, c, *hh);
                    }
                },
            },
            Op::Text(t, x, y, font, rgb) => lay_text(buf, lw, lh, *x, *y, t, *font, None, *rgb, s),
            Op::Big(t, x, y, px, rgb) => lay_text(buf, lw, lh, *x, *y, t, 0, Some(*px), *rgb, s),
            op => {
                let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
                let pm = &mut pm;
                match *op {
                    Op::RRect([x, y, w, h, r], rgb, a) => crate::draw::fill_rrect(pm, x, y, w, h, r, rgb, a),
                    Op::Stroke([x, y, w, h, r, sw], rgb, a) => crate::draw::stroke_rrect(pm, x, y, w, h, r, sw, rgb, a),
                    Op::Rect([x, y, w, h], rgb, a) => crate::draw::fill_rect(pm, x, y, w, h, rgb, a),
                    Op::Circle([x, y, r], rgb, a) => crate::draw::fill_circle(pm, x, y, r, rgb, a),
                    Op::Tile([x, y, w, h, r, on], danger, strong) => crate::draw::hover_tile(pm, x, y, w, h, r, on, danger, strong, s),
                    Op::Icon(icon, [x, y, size, deg], rgb) => crate::draw::draw_icon_turned(pm, icon, x, y, size, rgb, deg),
                    Op::Logo([x, y, size]) => crate::draw::draw_logo(pm, x, y, size),
                    Op::Spinner([x, y, r, a0, w], rgb) => crate::draw::draw_spinner(pm, x, y, r, a0, w, rgb),
                    Op::Preset(which, look, [x, y, w, h], r, _) => crate::ui::preview::show_preset(pm, which, look, x, y, w, h, r, s),
                    _ => {}
                }
            }
        }
    }
}

/// A group of options of the Appearance tab on its way open or shut: its own list, drawn
/// apart and laid into the window's columns x0..x1 of the rows y0..y1, `k` of 256 of it.
struct Lay {
    ops: Vec<Laid>,
    at: [i32; 4],
    k: u32,
    rows: i32,
}

/// The frame last drawn: into which picture, for what, and from which lists.
struct Last {
    key: (i32, i32, u32, u8, u64, usize),
    ops: Vec<Laid>,
    /// The rows a group on its way was laid into.
    lays: Vec<(i32, i32)>,
    /// A sum over the picture as it was left (`sample`): were it changed by somebody else
    /// since (one picture faded into another, a new picture at the same place), all of it is
    /// drawn again.
    sum: u64,
}

/// A sum over some of the picture's bytes.
fn sample(buf: &[u8]) -> u64 {
    buf.iter().step_by(1021).fold(buf.len() as u64, |a, &x| a.wrapping_mul(0x100000001b3).wrapping_add(x as u64))
}

/// How far above the lower of two heights of the window (design units) its ground differs
/// between them in more than its side edges (`ground_rows`).
const GROUND_SAME: f32 = 32.0;

/// The rows (from, to) where the ground of the window differs between the heights `a` and
/// `b` (pixels): round the foot of either, with its shadow. Above them only the side edges
/// differ, by a shade (the hairlines along the sides are drawn so), in the columns
/// `ground_edges` gives; below them there is nothing in either.
fn ground_rows(a: f32, b: f32, s: f32) -> (i32, i32) {
    ((((M + a.min(b) - GROUND_SAME) * s).floor() as i32).max(0), ((M + a.max(b) + 64.0) * s).ceil() as i32)
}

/// The columns of the window's side edges (from, to), each a few pixels round its edge.
fn ground_edges(lw: i32, s: f32) -> [(i32, i32); 2] {
    let (l, r) = (M * s, (M + W) * s);
    [((l.floor() as i32 - 2).clamp(0, lw), (l.ceil() as i32 + 3).clamp(0, lw)), ((r.floor() as i32 - 3).clamp(0, lw), (r.ceil() as i32 + 2).clamp(0, lw))]
}

/// The rows where the picture of the list `new` differs from that of `old`, as (from, to):
/// every op that is in one and not in the other makes its rows differ. (Most frames change
/// an op or two: a knob on its way, a highlight fading in.) A ground for another height (the
/// window's height gliding) is the rows of its foot, and the rows above them to have their
/// side edges put right: `edges` (those rows, and the height).
fn differ(old: &[Laid], new: &[Laid], lh: i32, s: f32, out: &mut Vec<(i32, i32)>, edges: &mut Option<(i32, f32)>) {
    let (mut i, mut j) = (0, 0);
    let mut ground = |a: &Laid, b: &Laid| match (&a.op, &b.op) {
        (Op::Ground(x), Op::Ground(y)) => {
            let (from, to) = ground_rows(*x, *y, s);
            *edges = Some((from.min(lh), *y));
            Some((from.min(lh), to.min(lh)))
        }
        _ => None,
    };
    while i < old.len() && j < new.len() {
        if old[i] == new[j] {
            (i, j) = (i + 1, j + 1);
            continue;
        }
        if let Some(rows) = ground(&old[i], &new[j]) {
            out.push(rows);
            (i, j) = (i + 1, j + 1);
            continue;
        }
        // (one or a few more in one list than in the other: they are found again further on)
        const FAR: usize = 12;
        if let Some(n) = (1..=FAR).find(|n| j + n < new.len() && old[i] == new[j + n]) {
            out.extend(new[j..j + n].iter().map(|l| (l.y0, l.y1)));
            j += n;
        } else if let Some(n) = (1..=FAR).find(|n| i + n < old.len() && old[i + n] == new[j]) {
            out.extend(old[i..i + n].iter().map(|l| (l.y0, l.y1)));
            i += n;
        } else {
            out.push((old[i].y0, old[i].y1));
            out.push((new[j].y0, new[j].y1));
            (i, j) = (i + 1, j + 1);
        }
    }
    out.extend(old[i..].iter().chain(&new[j..]).map(|l| (l.y0, l.y1)));
}

/// Draws the window into a premultiplied BGRA buffer of lw x lh pixels (the window and the
/// room for its shadow). `bd` is the blurred screen behind it.
///
/// A buffer that still holds the frame before (the window's own, from frame to frame) is
/// drawn again only in the rows where this frame differs from that one: a knob gliding or a
/// highlight fading in is a strip of the window, not all of it (all of it at 200 % was 3 to
/// 8 ms a frame). What is left there is, pixel for pixel, what drawing all of it leaves.
pub fn draw(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, bd: Option<&Pixmap>) {
    let c = Ctx { lw, lh, s, bd };
    // (a preset's picture that played stops on another tab: else `animating` stays true there)
    if v.tab != PRESETS_TAB {
        crate::ui::preview::presets_rest();
    }
    LEFT.with(|l| {
        let (left, tab) = &mut *l.borrow_mut();
        if *tab != v.tab {
            left.clear();
            *tab = v.tab;
        }
        left.track(v.hover, v.hover_a);
    });
    let (cards, its) = build(v, s);
    let mut lays: Vec<Lay> = Vec::new();
    let ops = if v.tab != LOOK_TAB {
        record(lw, lh, s, v, &cards, &its, true)
    } else {
        // The Appearance tab: a group of options that is on its way open or shut is drawn
        // apart, as it is when open, and laid in as far as it has come: its card grows from
        // its top, what is in it shows down to the card's foot and fades in with it.
        let (cx, cw) = content();
        let (far, ring) = reveal();
        let (all_cards, parts, groups) = look_tab(cx, cw, far, ring);
        let on_way = |g: usize| groups[g].open > 0.001 && groups[g].open < 0.999;
        let plain: Vec<(Item, [f32; 4])> = parts.iter().copied().filter(|(i, _)| group_of(*i).map(|g| groups[g].open >= 0.999).unwrap_or(true)).collect();
        for (g, grp) in groups.iter().enumerate().filter(|(g, _)| on_way(*g)) {
            let mine: Vec<(Item, [f32; 4])> = parts.iter().copied().filter(|(i, _)| group_of(*i) == Some(g)).collect();
            let px = |d: f32| ((M + d) * s).round() as i32;
            let foot = all_cards[grp.card][0] + all_cards[grp.card][1];
            let (x0, x1) = (px(cx + v.slide).clamp(0, lw), px(cx + v.slide + cw).clamp(0, lw));
            let (y0, y1) = (px(grp.top).clamp(0, lh), px(foot.min(grp.top + grp.full)).clamp(0, lh));
            // (drawn without the window, in a card as high as the group is when open: the
            // lines between its rows fall where they will. Only as far down as it shows.)
            let mut whole = all_cards.clone();
            whole[grp.card][1] += (1.0 - grp.open) * grp.full;
            let rows = (y1 + 2).min(lh);
            lays.push(Lay { ops: record(lw, rows, s, v, &whole, &mine, false), at: [x0, y0, x1, y1], k: (crate::ui::anim::ease_out(grp.open) * 256.0) as u32, rows });
        }
        record(lw, lh, s, v, &cards, &plain, true)
    };
    // What differs from the frame this buffer holds, if it holds one.
    let key = (lw, lh, s.to_bits(), theme(), sum_of(bd), buf.as_ptr() as usize);
    let last = LAST.with(|l| l.borrow_mut().take()).filter(|l| l.key == key && l.sum == sample(buf));
    let mut rows: Vec<(i32, i32)> = Vec::new();
    let mut edges = None;
    let all = match &last {
        Some(l) => {
            differ(&l.ops, &ops, lh, s, &mut rows, &mut edges);
            rows.extend(l.lays.iter().copied().chain(lays.iter().map(|l| (l.at[1], l.at[3]))));
            rows.retain(|r| r.1 > r.0);
            rows.sort_unstable();
            // (rows that touch or nearly do are one strip)
            let mut strips: Vec<(i32, i32)> = Vec::new();
            for r in rows.drain(..) {
                match strips.last_mut() {
                    Some(b) if r.0 <= b.1 + 8 => b.1 = b.1.max(r.1),
                    _ => strips.push(r),
                }
            }
            rows = strips;
            // (most of the window: all of it at once is no more work)
            rows.iter().map(|r| r.1 - r.0).sum::<i32>() * 10 > lh * 7
        }
        None => true,
    };
    DREW.with(|d| d.set(if all { lh } else { rows.iter().map(|r| r.1 - r.0).sum() }));
    DIRTY.with(|d| d.set(if all { (0, lh) } else { (rows.first().map(|r| r.0).unwrap_or(0), rows.last().map(|r| r.1).unwrap_or(0)) }));
    if all {
        play(buf, &c, &ops, None);
    } else if !rows.is_empty() {
        // (each strip is drawn in a spare picture, by everything that touches it, and its
        // rows are taken from there: what is drawn for it may reach past it)
        let mut tmp = SPARE.with(|t| std::mem::take(&mut *t.borrow_mut()));
        tmp.resize(buf.len(), 0);
        play(&mut tmp, &c, &ops, Some(&rows));
        for (a, b) in rows.iter().copied() {
            let (i, j) = ((a * lw) as usize * 4, (b * lw) as usize * 4);
            buf[i..j].copy_from_slice(&tmp[i..j]);
        }
        SPARE.with(|t| *t.borrow_mut() = tmp);
        // (the height glided: above the ground's foot only its side edges differ, where
        // nothing else is drawn; they are taken from the ground for this height)
        if let Some((y1, hh)) = edges {
            let px = ground(&c, hh);
            for (x0, x1) in ground_edges(lw, s) {
                for y in 0..y1.min(lh) {
                    let (i, j) = (((y * lw + x0) * 4) as usize, ((y * lw + x1) * 4) as usize);
                    buf[i..j].copy_from_slice(&px[i..j]);
                }
            }
        }
    }
    for lay in &lays {
        let [x0, y0, x1, y1] = lay.at;
        let mut tmp = SCRATCH.with(|t| std::mem::take(&mut *t.borrow_mut()));
        tmp.clear();
        tmp.resize((lw * lay.rows) as usize * 4, 0);
        play(&mut tmp, &Ctx { lw, lh: lay.rows, s, bd: None }, &lay.ops, None);
        let k = lay.k;
        for y in y0..y1 {
            let row = (y * lw) as usize * 4;
            for (d, t) in buf[row + x0 as usize * 4..row + x1 as usize * 4].chunks_exact_mut(4).zip(tmp[row + x0 as usize * 4..row + x1 as usize * 4].chunks_exact(4)) {
                // (laid over what is there, `k` of it: both are premultiplied)
                let inv = 256 - ((t[3] as u32 * k) >> 8);
                for c in 0..4 {
                    d[c] = (((t[c] as u32 * k) >> 8) + ((d[c] as u32 * inv) >> 8)).min(255) as u8;
                }
            }
        }
        SCRATCH.with(|t| *t.borrow_mut() = tmp);
    }
    // (a frame that changed nothing, with nothing else moving, as when the window fades in:
    // something a later frame would wait for is made ahead, a piece a frame)
    let idle = !all && rows.is_empty() && lays.is_empty() && !crate::ui::setlive::animating() && WARM_ON.with(|w| w.get());
    WARM_LEFT.with(|w| w.set(if idle { warm(&c, v) } else { w.get() || last.is_none() }));
    let lays = lays.iter().map(|l| (l.at[1], l.at[3])).collect();
    LAST.with(|l| *l.borrow_mut() = Some(Last { key, ops, lays, sum: sample(buf) }));
}

/// Makes one thing ahead of need that a frame would otherwise make while it is waited for,
/// a piece (5 ms or less at 200 %) at a time: the pictures of the presets, the lines of text
/// of the other tabs, and for the other themes the window's glass and its lines of text (a
/// tab first shown, or a theme chosen, took 8 to 15 ms: the system draws each line of text
/// once, and the glass is filled for each theme). True while more is left.
fn warm(c: &Ctx, v: &View) -> bool {
    let s = c.s;
    // The presets' pictures.
    if PRESETS_HERE {
        let pv = View { tab: PRESETS_TAB, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None };
        let o = M * s;
        let u = |x: f32| o + x * s;
        for (item, [x, y, w, _]) in build(&pv, s).1 {
            if let Item::Preset(i) = item {
                let pre = crate::config::PRESETS[i as usize];
                let (px, py) = (u(x + 8.0).round() as i32, u(y + 8.0).round() as i32);
                let (pw, ph) = (u(x + w - 8.0).round() as i32 - px, u(y + 8.0 + PRESET_PIC).round() as i32 - py);
                if crate::ui::preview::warm_preset(pre.capture_menu.min(2), preset_look(&pre), pw, ph, s) {
                    return true;
                }
            }
        }
    }
    // The lines of text of every tab, this theme first, then the glass and the lines of the
    // other themes (each drawn as the theme is for that moment, and put back).
    let now = theme();
    for th in [now, (now + 1) % 3, (now + 2) % 3] {
        if th != now {
            set_theme(th);
            let glass_kept = GLASS.with(|g| g.borrow().iter().any(|(k, _)| *k == ground_key(c)));
            if !glass_kept {
                glass_of(c, ((M + H) * s).round() - M * s);
                set_theme(now);
                return true;
            }
        }
        let tabs = std::iter::once(v.tab).chain((0..TABS.len()).filter(|t| *t != v.tab));
        for tab in tabs {
            let todo = WARMED.with(|w| w.borrow_mut().insert((tab, th, s.to_bits())));
            if todo {
                let tv = View { tab, hover: None, slide: 0.0, focus: None, ..v.clone() };
                let tv = View { height: tab_height(&tv, s), ..tv };
                let (cards, its) = build(&tv, s);
                for l in record(c.lw, c.lh, s, &tv, &cards, &its, true) {
                    match &l.op {
                        Op::Text(t, _, _, font, rgb) => {
                            ready_mask(&(t.clone(), *font, 0, *rgb, s.to_bits()), t, *font, None, *rgb, s);
                        }
                        Op::Big(t, _, _, px, rgb) => {
                            ready_mask(&(t.clone(), 0, px.to_bits(), *rgb, s.to_bits()), t, 0, Some(*px), *rgb, s);
                        }
                        _ => {}
                    }
                }
                set_theme(now);
                return true;
            }
        }
    }
    set_theme(now);
    false
}

/// Whether `warm` has more to make: the window asks for a frame now and then until it has not.
pub fn warming() -> bool {
    WARM_LEFT.with(|w| w.get())
}

/// Readies the system's text on a thread of its own, as Skyshot starts: the first line drawn in
/// a run took 140 ms (Windows readies the font the first time it draws with it), and the first
/// frame of Settings, of the welcome or of a capture waited for it.
#[cfg(windows)]
pub fn warm_text() {
    let _ = std::thread::Builder::new().name("skyshot-text-warm".into()).spawn(|| {
        let mut b = vec![0u8; 64 * 40 * 4];
        for f in FONTS {
            text::draw(&mut b, 64, 40, 0, 0, "Sk", f, 0xffffff, 255, 1.0);
        }
    });
}

/// Whether the last `draw` changed anything in its buffer: when not, the window need not be
/// shown again.
pub fn drew() -> bool {
    DREW.with(|d| d.get()) > 0
}

/// The rows (from, to) the last `draw` changed in its buffer, when it changed any: only they
/// need to be shown again.
pub fn drew_rows() -> Option<(i32, i32)> {
    Some(DIRTY.with(|d| d.get())).filter(|r| r.1 > r.0 && drew())
}

/// The list of what the window is made of, with the parts `its` in the cards `cards`; without
/// `chrome`, only the parts themselves, for a see-through ground (a group of options that is
/// laid in afterwards).
#[allow(clippy::too_many_arguments)]
fn record(lw: i32, lh: i32, s: f32, v: &View, cards: &[[f32; 2]], its: &[(Item, [f32; 4])], chrome: bool) -> Vec<Laid> {
    let _ = lw;
    let (cards, its) = (cards.to_vec(), its.to_vec());
    let (cx, cw) = content();
    // Text is laid on afterwards: (text, x, y, font, colour), in design units.
    let mut labels: Vec<(String, f32, f32, Font, u32)> = Vec::new();
    let mut big: Vec<(String, f32, f32, f32, u32)> = Vec::new();
    let th = |f: Font| text::measure("Ag", f, s).1 as f32 / s;
    let tw = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
    let keys = panel::key_labels();
    let sync = crate::sync::view();
    // (the tab's content slides in from the side it is shifted to)
    let dx = v.slide;
    let mut pm = Rec::new(lh, s);
    {
        let o = M * s;
        let u = |x: f32| o + x * s;
        let hh = shown_height(v, s);
        if chrome {
        // (the glass, the column of tabs and the logo: `ground`)
        pm.push(Op::Ground(hh), 0.0, lh as f32);
        labels.push(("Skyshot".into(), 56.0, 16.0, Font::Title, ink()));
        labels.push(("Settings".into(), 56.0, 35.0, Font::Small, muted()));
        labels.push((concat!("Version ", env!("CARGO_PKG_VERSION")).into(), 22.0, hh - 30.0, Font::Small, quiet()));
        for (i, (name, icon)) in TABS.iter().enumerate() {
            let [x, y, w, h] = [12.0, TOP + i as f32 * 40.0, SIDE - 24.0, 36.0];
            let chosen = v.tab == i;
            if chosen {
                fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, ACCENT_FILL, 255);
            } else {
                hover_tile(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, hot_of(v, Item::Tab(i)), false, true, s);
            }
            draw_icon(&mut pm, *icon, u(x + 20.0), u(y + h / 2.0), 17.0 * s, if chosen { 0xffffff } else { muted() });
            labels.push(((*name).into(), x + 40.0, y + (h - th(Font::Body)) / 2.0, Font::Body, if chosen { 0xffffff } else { soft() }));
        }

        // The tab's title and the ×.
        big.push((TABS[v.tab.min(TABS.len() - 1)].0.into(), cx + dx, 20.0, 20.0, ink()));
        hover_tile(&mut pm, u(W - P - 24.0), u(P - 6.0), 28.0 * s, 28.0 * s, 7.0 * s, hot_of(v, Item::Close), true, true, s);
        draw_icon(&mut pm, Icon::Close, u(W - P - 10.0), u(P + 8.0), crate::draw::CLOSE_GLYPH * s, crate::draw::close_ink(v.hover == Some(Item::Close)));

        // Cards, and a hairline over every row but a card's first.
        for [y, h] in &cards {
            let top = u(*y).round();
            let height = u(y + h).round() - top;
            fill_rrect(&mut pm, u(cx + dx).round(), top, (cw * s).round(), height, 10.0 * s, layer(), la(13));
            stroke_rrect(&mut pm, u(cx + dx).round(), top, (cw * s).round(), height, 10.0 * s, 1.0, layer(), la(20));
        }
        }
        let line = |pm: &mut Rec, y: f32| {
            if !cards.iter().any(|c| (c[0] - y).abs() < 0.5) {
                fill_rect(pm, u(cx + dx + 12.0), u(y).round(), (cw - 24.0) * s, 1.0, layer(), la(16));
            }
        };
        // A switch at the right of a row, its knob wherever it has come to.
        let switch = |pm: &mut Rec, x: f32, y: f32, w: f32, h: f32, k: f32| {
            let (sw, sh) = (36.0, 20.0);
            let (sx, sy) = (x + w - 12.0 - sw, y + (h - sh) / 2.0);
            fill_rrect(pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, layer(), la(30));
            stroke_rrect(pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, 1.0, layer(), (la(36) as f32 * (1.0 - k)) as u8);
            fill_rrect(pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, ACCENT, (255.0 * k) as u8);
            let kx = mix(sx + 10.0, sx + sw - 10.0, k);
            fill_circle(pm, u(kx), u(sy + 10.0), mix(6.0, 6.5, k) * s, muted(), 255);
            fill_circle(pm, u(kx), u(sy + 10.0), mix(6.0, 6.5, k) * s, 0xffffff, (255.0 * k) as u8);
        };
        let button = |pm: &mut Rec, x: f32, y: f32, w: f32, h: f32, hot: f32| {
            fill_rrect(pm, u(x), u(y), w * s, h * s, 7.0 * s, layer(), la(18));
            stroke_rrect(pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, layer(), la(22));
            hover_tile(pm, u(x), u(y), w * s, h * s, 7.0 * s, hot, false, true, s);
        };

        if v.tab == PRESETS_TAB && chrome {
            // (the picture of the preset pointed at plays)
            crate::ui::preview::point_preset(match v.hover {
                Some(Item::Preset(i)) => Some(crate::config::PRESETS[i as usize % crate::config::PRESETS.len()].capture_menu.min(2)),
                _ => None,
            });
            // (the head of the presets: what they are, and "Custom" once anything they set
            // was changed by hand; under them, where that is done)
            labels.push((PRESET_TITLE.into(), cx + dx + 12.0, TOP + (PRESET_HEAD - th(Font::Body)) / 2.0 + 1.0, Font::Body, soft()));
            labels.push((PRESET_SUB.into(), cx + dx + 12.0 + tw(PRESET_TITLE, Font::Body) + 10.0, TOP + (PRESET_HEAD - th(Font::Small)) / 2.0 + 2.0, Font::Small, muted()));
            if preset_now().is_none() {
                let (pw_, ph_) = (tw("Custom", Font::Small) + 18.0, 20.0);
                let (px, py) = (cx + dx + cw - 12.0 - pw_, TOP + (PRESET_HEAD - ph_) / 2.0 + 2.0);
                fill_rrect(&mut pm, u(px), u(py), pw_ * s, ph_ * s, ph_ / 2.0 * s, ACCENT, 40);
                stroke_rrect(&mut pm, u(px), u(py), pw_ * s, ph_ * s, ph_ / 2.0 * s, 1.0, ACCENT, 130);
                labels.push(("Custom".into(), px + 9.0, py + (ph_ - th(Font::Small)) / 2.0, Font::Small, tool_ink()));
            }
            for (k, l) in PRESET_FOOT.iter().enumerate() {
                labels.push(((*l).into(), cx + dx + 2.0, TOP + PRESET_CARD + GAP + k as f32 * 17.0, Font::Small, faint()));
            }
        }
        if v.tab == KEYS_TAB && chrome {
            fill_rrect(&mut pm, u(cx + dx), u(TOP), 208.0 * s, KEYS_SUB_H * s, 8.0 * s, layer(), la(18));
            stroke_rrect(&mut pm, u(cx + dx), u(TOP), 208.0 * s, KEYS_SUB_H * s, 8.0 * s, 1.0, layer(), la(20));
            if keys_sub() == 0 {
                for (i, (title, sub, icon, tint)) in panel::shortcut_acts().enumerate() {
                    let y = KEYS_BODY + i as f32 * KEY_ROW;
                    line(&mut pm, y);
                    // (the pastels are for dark glass: on the light theme, the same hues darker)
                    let tint = tinted(*tint);
                    fill_rrect(&mut pm, u(cx + dx + 12.0), u(y + (KEY_ROW - 26.0) / 2.0), 26.0 * s, 26.0 * s, 6.0 * s, tint, 46);
                    draw_icon(&mut pm, *icon, u(cx + dx + 25.0), u(y + KEY_ROW / 2.0), 15.0 * s, tint);
                    labels.push(((*title).into(), cx + dx + 48.0, y + 2.0, Font::Body, soft()));
                    labels.push(((*sub).into(), cx + dx + 48.0, y + 19.0, Font::Small, muted()));
                }
                let y = KEYS_BODY + panel::shortcut_acts().count() as f32 * KEY_ROW + GAP;
                labels.push(("Click a shortcut, then press the new keys (Backspace clears it)".into(), cx + dx + 2.0, y + (28.0 - th(Font::Small)) / 2.0, Font::Small, faint()));
                // The keys of an open capture: what each does, then its keys, three across.
                let [fy, _] = fixed_keys();
                labels.push(("In a capture".into(), cx + dx + 2.0, fy - 16.0, Font::Small, faint()));
                let all = crate::ui::overlay::capture_keys();
                for (i, (name, k)) in all.iter().copied().enumerate() {
                    let (col, x) = fixed_col(i, all.len(), cw);
                    let (x, y) = (cx + dx + 12.0 + x, fy + 7.0 + (i / 3) as f32 * FIXED_ROW);
                    let k = crate::ui::keys(k);
                    let kw = tw(&k, Font::Small);
                    labels.push((crate::ui::panel::fit_end(name, col - kw - 22.0, Font::Small, s), x, y + (FIXED_ROW - th(Font::Small)) / 2.0, Font::Small, muted()));
                    labels.push((k, x + col - 14.0 - kw, y + (FIXED_ROW - th(Font::Small)) / 2.0, Font::Small, soft()));
                }
            } else {
                let rows = crate::config::TOOL_SHORTCUTS.div_ceil(2);
                let col_w = cw / 2.0;
                for r in 1..rows {
                    line(&mut pm, KEYS_BODY + r as f32 * TOOL_KEY_ROW);
                }
                fill_rect(&mut pm, u(cx + dx + col_w).round(), u(KEYS_BODY + 8.0), 1.0, (rows as f32 * TOOL_KEY_ROW - 16.0) * s, layer(), la(16));
                for (i, (name, icon)) in TOOL_SHORTCUT_ROWS.iter().enumerate() {
                    let cell_x = cx + dx + (i % 2) as f32 * col_w;
                    let cell_y = KEYS_BODY + (i / 2) as f32 * TOOL_KEY_ROW;
                    draw_icon(&mut pm, *icon, u(cell_x + 22.0), u(cell_y + TOOL_KEY_ROW / 2.0), 15.0 * s, muted());
                    labels.push(((*name).into(), cell_x + 38.0, cell_y + (TOOL_KEY_ROW - th(Font::Body)) / 2.0, Font::Body, soft()));
                }
                let y = KEYS_BODY + rows as f32 * TOOL_KEY_ROW + GAP;
                labels.push(("Click a tool, press A–Z, Space, or Backspace".into(), cx + dx + 2.0, y + (28.0 - th(Font::Small)) / 2.0, Font::Small, faint()));
            }
        }
        if v.tab == DEVICES_TAB && chrome {
            if sync.in_group {
                let mut rows: Vec<(String, &str, bool)> = vec![(sync.name.clone(), "This computer", true)];
                rows.extend(sync.peers.iter().map(|p| (p.name.clone(), if p.connected { "Connected" } else { "Not connected" }, p.connected)));
                for (n, (name, state, lit)) in rows.iter().take(5).enumerate() {
                    let y = TOP + 4.0 + n as f32 * 38.0;
                    if n > 0 {
                        line(&mut pm, y);
                    }
                    draw_icon(&mut pm, Icon::Monitor, u(cx + dx + 24.0), u(y + 19.0), 16.0 * s, muted());
                    labels.push((fit_end(name, cw - 190.0, Font::Body, s), cx + dx + 44.0, y + (38.0 - th(Font::Body)) / 2.0, Font::Body, soft()));
                    let sw = tw(state, Font::Small);
                    labels.push(((*state).into(), cx + dx + cw - 14.0 - sw, y + (38.0 - th(Font::Small)) / 2.0, Font::Small, muted()));
                    fill_circle(&mut pm, u(cx + dx + cw - 24.0 - sw), u(y + 19.0), 3.5 * s, if *lit { 0x34c759 } else { 0x8e8e93 }, 255);
                }
            } else {
                draw_icon(&mut pm, Icon::Monitor, u(cx + dx + 26.0), u(TOP + 42.0), 20.0 * s, muted());
                labels.push(("This computer is not in a group".into(), cx + dx + 52.0, TOP + 22.0, Font::Body, soft()));
                labels.push(("In a group, what you copy goes to your other computers".into(), cx + dx + 52.0, TOP + 43.0, Font::Small, muted()));
            }
        }
        if v.tab == ABOUT_TAB && chrome {
            draw_logo(&mut pm, u(cx + dx + 4.0), u(TOP + 4.0), 72.0 * s);
            big.push(("Skyshot".into(), cx + dx + 94.0, TOP + 12.0, 26.0, ink()));
            labels.push((concat!("Version ", env!("CARGO_PKG_VERSION"), " · free and open source (GPL-3.0)").into(), cx + dx + 94.0, TOP + 50.0, Font::Small, muted()));
            // (a portable copy says so, and where it keeps everything)
            // (a long path keeps its end, the folder's own name, and the words before it stay)
            if let Some(path) = portable_line().as_deref().and_then(|l| l.strip_prefix(PORTABLE_SAYS)) {
                let said = tw(PORTABLE_SAYS, Font::Small);
                labels.push((format!("{PORTABLE_SAYS}{}", fit(path, cw - 94.0 - 12.0 - said, s)), cx + dx + 94.0, TOP + 68.0, Font::Small, muted()));
            }
            let [up, net, done] = about_cards();
            if crate::ui::store_copy() {
                labels.push(("Updates".into(), cx + dx + 12.0, up + 6.0, Font::Body, soft()));
                let by = if cfg!(windows) { "The Microsoft Store keeps Skyshot up to date" } else { "Updated by the App Store" };
                labels.push((by.into(), cx + dx + 12.0, up + 25.0, Font::Small, muted()));
            }
            draw_icon(&mut pm, Icon::Info, u(cx + dx + 24.0), u(net + 22.0), 16.0 * s, muted());
            labels.push(("On the network".into(), cx + dx + 44.0, net + 10.0, Font::Body, soft()));
            let (l1, l2) = if crate::ui::store_copy() {
                ("Skyshot uses your local network only to find and pair", "your own computers. No account, no server.")
            } else {
                ("Skyshot asks GitHub for a newer version, and uses your local network", "to find and pair your own computers. No account, no server.")
            };
            labels.push((l1.into(), cx + dx + 44.0, net + 32.0, Font::Small, muted()));
            labels.push((l2.into(), cx + dx + 44.0, net + 50.0, Font::Small, muted()));
            // What was done with Skyshot on this computer: a number for each kind, side by
            // side, and since when; before anything was done, a line that says so.
            let st = crate::config::get().stats;
            let tiles = stats_tiles(&st);
            labels.push(("On this computer".into(), cx + dx + 14.0, done + 10.0, Font::Small, muted()));
            if let Some(since) = stats_line(&st).and_then(|l| l.rsplit(" · ").next().filter(|p| p.starts_with("since ")).map(|p| p.to_string())) {
                labels.push((since.clone(), cx + dx + cw - 14.0 - tw(&since, Font::Small), done + 10.0, Font::Small, faint()));
            }
            if tiles.is_empty() {
                labels.push(("What you capture is counted here.".into(), cx + dx + 14.0, done + 48.0, Font::Body, faint()));
            }
            let col = (cw - 28.0) / 3.0;
            for (i, (n, what)) in tiles.iter().enumerate() {
                let x = cx + dx + 14.0 + i as f32 * col;
                if i > 0 {
                    fill_rect(&mut pm, u(x - 8.0), u(done + 38.0), 1.0, 46.0 * s, layer(), la(18));
                }
                big.push((n.clone(), x, done + 34.0, 26.0, ink()));
                labels.push(((*what).into(), x, done + 70.0, Font::Small, muted()));
            }
        }

        // What the keyboard has reached: a ring round it.
        if let Some((_, [x, y, w, h])) = its.iter().find(|(i, _)| v.focus == Some(*i)) {
            stroke_rrect(&mut pm, u(*x + dx - 2.0), u(*y - 2.0), (w + 4.0) * s, (h + 4.0) * s, 9.0 * s, (2.0 * s).max(1.0), ACCENT, 230);
        }
        for (item, [x, y, w, h]) in &its {
            let (x, y, w, h) = (*x + dx, *y, *w, *h);
            let hot = hot_of(v, *item);
            let row_light = |pm: &mut Rec| {
                hover_tile(pm, u(x + 4.0), u(y + ROW_PAD), (w - 8.0) * s, (h - 2.0 * ROW_PAD) * s, 7.0 * s, hot, false, false, s);
            };
            match item {
                Item::P(PItem::Toggle(i)) => {
                    line(&mut pm, y);
                    row_light(&mut pm);
                    if *i == UPDATES {
                        labels.push((TOGGLES[*i].into(), x + 12.0, y + TITLE_Y, Font::Body, soft()));
                        let room = its.iter().find(|(it, _)| *it == Item::P(PItem::CheckNow)).map(|(_, r)| r[0] + dx - 8.0 - (x + 12.0)).unwrap_or(w);
                        labels.push((fit_end(&crate::update::status(), room, Font::Small, s), x + 12.0, y + SUB_Y, Font::Small, if crate::update::checking() { tool_ink() } else { muted() }));
                    } else if *i == AUTOSTART && crate::config::portable().is_some() {
                        // (a portable copy: the one thing here that is not kept in its folder)
                        labels.push((TOGGLES[*i].into(), x + 12.0, y + TITLE_Y, Font::Body, soft()));
                        labels.push((THIS_PC.into(), x + 12.0, y + SUB_Y, Font::Small, muted()));
                    } else {
                        labels.push((TOGGLES[*i].into(), x + 12.0, y + (h - th(Font::Body)) / 2.0, Font::Body, soft()));
                    }
                    switch(&mut pm, x, y, w, h, v.knobs[*i]);
                }
                Item::MenuSize => {
                    let n = menu_size_shown();
                    let num = format!("{n} %");
                    labels.push((num.clone(), x - 10.0 - tw(&num, Font::Body), y + (h - th(Font::Body)) / 2.0, Font::Body, ink()));
                    let (x0, x1, cy) = (x + SLIDER_PAD, x + w - SLIDER_PAD, y + h / 2.0);
                    let at = x0 + (x1 - x0) * (n - MENU_SIZE_MIN) as f32 / (MENU_SIZE_MAX - MENU_SIZE_MIN) as f32;
                    fill_rrect(&mut pm, u(x0), u(cy - 2.0), (x1 - x0) * s, 4.0 * s, 2.0 * s, layer(), la(40));
                    fill_rrect(&mut pm, u(x0), u(cy - 2.0), (at - x0).max(0.0) * s, 4.0 * s, 2.0 * s, ACCENT, 255);
                    // (a small mark where 100 % is, the size it was made at)
                    let mid = x0 + (x1 - x0) * (100 - MENU_SIZE_MIN) as f32 / (MENU_SIZE_MAX - MENU_SIZE_MIN) as f32;
                    fill_rect(&mut pm, u(mid) - 0.5 * s, u(cy + 6.0), 1.0 * s, 4.0 * s, layer(), la(70));
                    fill_circle(&mut pm, u(at), u(cy), (7.0 + 1.5 * hot) * s, 0xffffff, 255);
                }
                Item::HistoryOn => {
                    row_light(&mut pm);
                    labels.push(("Keep a clipboard history".into(), x + 12.0, y + (h - th(Font::Body)) / 2.0, Font::Body, soft()));
                    switch(&mut pm, x, y, w, h, v.knobs[HISTORY_ON]);
                }
                Item::HistoryKeep => {
                    line(&mut pm, y);
                    row_light(&mut pm);
                    labels.push(("Keep the clipboard history after a restart".into(), x + 12.0, y + (h - th(Font::Body)) / 2.0, Font::Body, soft()));
                    switch(&mut pm, x, y, w, h, v.knobs[HISTORY_KEEP]);
                }
                Item::HistoryMax => {
                    line(&mut pm, y);
                    let n = history_max_shown();
                    // (a number under what the history holds says, before it is let go, how
                    // many older entries it will remove)
                    let sliding = SLIDING.load(std::sync::atomic::Ordering::SeqCst) != 0;
                    let goes = if sliding && n < crate::history::max_items() {
                        let (texts, pictures) = crate::history::counts();
                        (texts + pictures).saturating_sub(n)
                    } else {
                        0
                    };
                    let (label, rgb) = if goes > 0 { (format!("Removes {goes} older"), RED) } else { ("Entries kept".to_string(), soft()) };
                    labels.push((label, cx + dx + 12.0, y + (h - th(Font::Body)) / 2.0, Font::Body, rgb));
                    // The number, then the track with its filled part and the knob.
                    let num = n.to_string();
                    labels.push((num.clone(), x - 10.0 - tw(&num, Font::Body), y + (h - th(Font::Body)) / 2.0, Font::Body, ink()));
                    let (x0, x1, cy) = (x + SLIDER_PAD, x + w - SLIDER_PAD, y + h / 2.0);
                    let at = x0 + (x1 - x0) * history_max_along(n);
                    fill_rrect(&mut pm, u(x0), u(cy - 2.0), (x1 - x0) * s, 4.0 * s, 2.0 * s, layer(), la(40));
                    fill_rrect(&mut pm, u(x0), u(cy - 2.0), (at - x0).max(0.0) * s, 4.0 * s, 2.0 * s, ACCENT, 255);
                    fill_circle(&mut pm, u(at), u(cy), (7.0 + 1.5 * hot) * s, 0xffffff, 255);
                }
                Item::ShareClip | Item::SharePictures | Item::SharePins => {
                    line(&mut pm, y);
                    row_light(&mut pm);
                    let (title, sub, k) = match item {
                        Item::ShareClip => ("Share copied text", "What you copy here can be pasted on the others", v.knobs[SHARE_CLIP]),
                        Item::SharePictures => ("Share copied screenshots", "Screenshots you copy go to the others too", v.knobs[SHARE_PICTURES]),
                        _ => ("Show pictures pinned from my other computers", "They can pin a picture on this screen", v.knobs[SHARE_PINS]),
                    };
                    labels.push((title.into(), x + 12.0, y + TITLE_Y, Font::Body, soft()));
                    labels.push((sub.into(), x + 12.0, y + SUB_Y, Font::Small, muted()));
                    switch(&mut pm, x, y, w, h, k);
                }
                Item::Guides => {
                    line(&mut pm, y);
                    row_light(&mut pm);
                    labels.push(("Guide lines and a magnifier while selecting".into(), x + 12.0, y + (h - th(Font::Body)) / 2.0, Font::Body, soft()));
                    switch(&mut pm, x, y, w, h, v.knobs[GUIDES]);
                }
                Item::RecSound(i) => {
                    line(&mut pm, y);
                    row_light(&mut pm);
                    let (title, sub) = REC_SOUND_TEXT[*i as usize];
                    labels.push((title.into(), x + 12.0, y + TITLE_Y, Font::Body, soft()));
                    labels.push((sub.into(), x + 12.0, y + SUB_Y, Font::Small, muted()));
                    switch(&mut pm, x, y, w, h, v.knobs[if *i == 0 { REC_SOUND_SW } else { REC_MIC_SW }]);
                }
                Item::WinShadow => {
                    line(&mut pm, y);
                    row_light(&mut pm);
                    labels.push((WIN_SHADOW.0.into(), x + 12.0, y + TITLE_Y, Font::Body, soft()));
                    labels.push((WIN_SHADOW.1.into(), x + 12.0, y + SUB_Y, Font::Small, muted()));
                    switch(&mut pm, x, y, w, h, v.knobs[WIN_SHADOW_SW]);
                }
                Item::Sharper => {
                    line(&mut pm, y);
                    row_light(&mut pm);
                    // (on, with no such engine here: it says so; not in the unit tests, whose
                    // frames must not depend on what this PC has)
                    #[cfg(all(windows, not(test)))]
                    let missing = v.knobs[SHARPER_SW] > 0.5 && !crate::win::oneocr::found();
                    #[cfg(any(not(windows), test))]
                    let missing = false;
                    labels.push((SHARPER_TEXT.0.into(), x + 12.0, y + TITLE_Y, Font::Body, soft()));
                    labels.push((if missing { SHARPER_TEXT.2 } else { SHARPER_TEXT.1 }.into(), x + 12.0, y + SUB_Y, Font::Small, muted()));
                    switch(&mut pm, x, y, w, h, v.knobs[SHARPER_SW]);
                }
                Item::Sounds => {
                    line(&mut pm, y);
                    row_light(&mut pm);
                    labels.push((SOUNDS.0.into(), x + 12.0, y + TITLE_Y, Font::Body, soft()));
                    labels.push((SOUNDS.1.into(), x + 12.0, y + SUB_Y, Font::Small, muted()));
                    switch(&mut pm, x, y, w, h, v.knobs[SOUNDS_SW]);
                }
                Item::DesktopMenu => {
                    line(&mut pm, y);
                    row_light(&mut pm);
                    labels.push((DESKTOP_TITLE.into(), x + 12.0, y + TITLE_Y, Font::Body, soft()));
                    for (k, l) in desktop_lines(s).0.into_iter().enumerate() {
                        labels.push((l, x + 12.0, y + SUB_Y + k as f32 * DESKTOP_LINE, Font::Small, muted()));
                    }
                    switch(&mut pm, x, y, w, h, v.knobs[DESKTOP_SW]);
                }
                Item::Grad => {
                    line(&mut pm, y);
                    row_light(&mut pm);
                    labels.push((GRAD.0.into(), x + 12.0, y + TITLE_Y, Font::Body, soft()));
                    labels.push((GRAD.1.into(), x + 12.0, y + SUB_Y, Font::Small, muted()));
                    switch(&mut pm, x, y, w, h, v.knobs[GRAD_SW]);
                }
                Item::Preset(i) => {
                    // A preset: a picture of its menu, the real one drawn small, over its name,
                    // what it is, and how it counts down. The one the settings are now is
                    // ringed in blue; the one pointed at plays its menu opening.
                    let pre = crate::config::PRESETS[*i as usize];
                    let chosen = preset_now() == Some(*i as usize);
                    if chosen {
                        fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 10.0 * s, ACCENT, 46);
                        stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 10.0 * s, 1.5 * s, ACCENT, 255);
                    } else {
                        fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 10.0 * s, layer(), la(18));
                        stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 10.0 * s, 1.0, layer(), la(22));
                        hover_tile(&mut pm, u(x), u(y), w * s, h * s, 10.0 * s, hot, false, true, s);
                    }
                    let (px, py) = (u(x + 8.0).round() as i32, u(y + 8.0).round() as i32);
                    let (pw_, ph_) = (u(x + w - 8.0).round() as i32 - px, u(y + 8.0 + PRESET_PIC).round() as i32 - py);
                    // (its picture differs from frame to frame while one of them plays)
                    let tick = if crate::ui::preview::presets_moving() { TICK.with(|t| t.replace(t.get() + 1)) + 1 } else { 0 };
                    pm.push(Op::Preset(pre.capture_menu.min(2), preset_look(&pre), [px, py, pw_, ph_], 7.0 * s, tick), py as f32, (py + ph_) as f32);
                    stroke_rrect(&mut pm, px as f32, py as f32, pw_ as f32, ph_ as f32, 7.0 * s, 1.0, layer(), la(30));
                    let ty = y + 8.0 + PRESET_PIC + 8.0;
                    labels.push((pre.name.into(), x + 10.0, ty, Font::Body, ink()));
                    labels.push((fit_end(pre.sub, w - 20.0, Font::Small, s), x + 10.0, ty + 19.0, Font::Small, muted()));
                    if crate::ui::overlay::DELAYS {
                        // (how it counts down, in the words of the Appearance tab's own chips)
                        draw_icon(&mut pm, Icon::Stopwatch, u(x + 16.0), u(ty + 44.0), 12.0 * s, crate::ui::overlay::VIDEO);
                        labels.push((fit_end(crate::ui::overlay::count::STYLES[pre.countdown.min(2) as usize], w - 36.0, Font::Small, s), x + 26.0, ty + 37.0, Font::Small, faint()));
                    }
                }
                Item::Row(o) => {
                    // (a row that is not a switch: its label, and the track of its chips)
                    line(&mut pm, y);
                    let label = if *o == Opt::Size { SIZE } else { chips_of(*o).label };
                    labels.push((label.into(), x + 12.0, y + (h - th(Font::Body)) / 2.0, Font::Body, soft()));
                    if *o != Opt::Size {
                        let wide = chips_of(*o).wide();
                        fill_rrect(&mut pm, u(x + w - 12.0 - wide - 2.0), u(y + (h - 26.0) / 2.0 - 2.0), (wide + 4.0) * s, 30.0 * s, 8.0 * s, layer(), la(18));
                    }
                }
                Item::Menu(_) | Item::Look(_) | Item::Focus(_) | Item::Far(_) | Item::Count(_) => {
                    let c = crate::config::get();
                    let (chosen, name) = match item {
                        Item::Count(i) => (c.countdown.min(2) == *i, crate::ui::overlay::count::STYLES[*i as usize].to_string()),
                        Item::Menu(i) => (c.capture_menu.min(2) == *i, MENUS[*i as usize].to_string()),
                        Item::Look(i) => (c.menu_look.min(1) == *i, LOOKS[*i as usize].to_string()),
                        Item::Focus(i) => (c.menu_focus.min(3) == *i, FOCUSES[*i as usize].to_string()),
                        Item::Far(i) => {
                            let v = FARS[*i as usize];
                            // (the stored value, or the nearest chip to it)
                            let near = FARS.iter().min_by_key(|f| (**f as i32 - c.menu_far as i32).abs()).copied() == Some(v);
                            (near, format!("{v} %"))
                        }
                        _ => (false, String::new()),
                    };
                    if chosen {
                        fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, ACCENT_FILL, 255);
                    } else {
                        hover_tile(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, hot, false, true, s);
                    }
                    labels.push((name.clone(), x + (w - tw(&name, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if chosen { 0xffffff } else { soft() }));
                }
                Item::MenuSw(i) => {
                    line(&mut pm, y);
                    row_light(&mut pm);
                    let (title, sub) = MENU_SWITCHES[*i as usize];
                    // (the favourite: what it does with the menu chosen)
                    let sub = if *i == 2 { FAV_SUBS[(crate::config::get().capture_menu != 0) as usize] } else { sub };
                    labels.push((title.into(), x + 12.0, y + TITLE_Y, Font::Body, soft()));
                    labels.push((sub.into(), x + 12.0, y + SUB_Y, Font::Small, muted()));
                    switch(&mut pm, x, y, w, h, v.knobs[MENU_SW + *i as usize]);
                }
                Item::P(PItem::Theme(i)) => {
                    let chosen = theme() as usize == *i;
                    if chosen {
                        fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, ACCENT_FILL, 255);
                    } else {
                        hover_tile(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, hot, false, true, s);
                    }
                    labels.push((THEMES[*i].into(), x + (w - tw(THEMES[*i], Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if chosen { 0xffffff } else { soft() }));
                }
                Item::P(PItem::CheckNow) => {
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, layer(), la(16) + ((la(36) - la(16)) as f32 * hot) as u8);
                    if crate::update::checking() {
                        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
                        draw_spinner(&mut pm, u(x + 14.0), u(y + h / 2.0), 5.0 * s, (t % 900) as f32 / 900.0 * std::f32::consts::TAU, (1.6 * s).max(1.0), ACCENT);
                        labels.push(("Checking".into(), x + 24.0, y + (h - th(Font::Small)) / 2.0, Font::Small, muted()));
                    } else {
                        let label = if crate::ui::store_copy() { "Open Store" } else { "Check now" };
                        labels.push((label.into(), x + (w - tw(label, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, ink()));
                    }
                }
                Item::P(PItem::Folder(i)) => {
                    line(&mut pm, y);
                    row_light(&mut pm);
                    let (title, icon) = panel::FOLDERS[*i];
                    draw_icon(&mut pm, icon, u(x + 26.0), u(y + h / 2.0), 18.0 * s, muted());
                    labels.push((title.into(), x + 50.0, y + 8.0, Font::Body, soft()));
                    labels.push((fit(&panel::folder(*i).to_string_lossy(), w - 50.0 - 72.0 - 30.0, s), x + 50.0, y + 27.0, Font::Small, muted()));
                }
                Item::P(PItem::Change(_)) => {
                    button(&mut pm, x, y, w, h, hot);
                    labels.push(("Change".into(), x + (w - tw("Change", Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, ink()));
                }
                Item::KeysSub(sub) => {
                    let chosen = keys_sub() == *sub;
                    if chosen {
                        fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, ACCENT_FILL, 255);
                    } else {
                        hover_tile(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, hot, false, true, s);
                    }
                    let name = KEYS_SUBS[(*sub as usize).min(1)];
                    labels.push((name.into(), x + (w - tw(name, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if chosen { 0xffffff } else { soft() }));
                }
                Item::ToolKey(i) => {
                    let waiting = capturing_tool() == Some(*i);
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, if waiting { ACCENT_FILL } else { layer() }, if waiting { 255 } else { la(18) + ((la(40) - la(18)) as f32 * hot) as u8 });
                    stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, 1.0, layer(), la(24));
                    let lbl = if waiting { "Press key…".to_string() } else { crate::config::tool_shortcut_label(crate::config::tool_shortcuts()[*i]) };
                    labels.push((lbl.clone(), x + (w - tw(&lbl, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if waiting { 0xffffff } else { ink() }));
                }
                Item::P(PItem::Key(i)) => {
                    let waiting = panel::capturing() == Some(*i);
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, if waiting { ACCENT_FILL } else { layer() }, if waiting { 255 } else { la(18) + ((la(40) - la(18)) as f32 * hot) as u8 });
                    stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 6.0 * s, 1.0, layer(), la(24));
                    let k = keys[*i].as_str();
                    // (a cleared one says "None", quieter)
                    let none = !waiting && k == panel::NO_KEY;
                    labels.push((k.into(), x + (w - tw(k, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if waiting { 0xffffff } else if none { muted() } else { ink() }));
                }
                Item::Link(i) if *i == FEEDBACK => {
                    // (a row as the switches' rows: what it is, where it leads, and the mark
                    // of a link that opens in the browser)
                    row_light(&mut pm);
                    draw_icon(&mut pm, Icon::Callout, u(x + 24.0), u(y + h / 2.0), 16.0 * s, muted());
                    labels.push((LINKS[FEEDBACK].0.into(), x + 44.0, y + TITLE_Y, Font::Body, soft()));
                    labels.push((FEEDBACK_SUB.into(), x + 44.0, y + SUB_Y, Font::Small, muted()));
                    draw_icon_turned(&mut pm, Icon::Arrow, u(x + w - 24.0), u(y + h / 2.0), 14.0 * s, if hot > 0.5 { ink() } else { muted() }, 0.0);
                }
                Item::ResetKeys | Item::ResetToolKeys | Item::Link(_) | Item::Welcome | Item::P(PItem::Install) | Item::P(PItem::Uninstall) => {
                    button(&mut pm, x, y, w, h, hot);
                    let label = match item {
                        Item::ResetKeys | Item::ResetToolKeys => "Reset to defaults",
                        Item::Link(i) => LINKS[*i].0,
                        Item::Welcome => "Show welcome",
                        Item::P(PItem::Install) => "Install",
                        _ => "Uninstall",
                    };
                    let icon = match item {
                        Item::P(PItem::Install) => Some(Icon::Install),
                        Item::P(PItem::Uninstall) => Some(Icon::Trash),
                        _ => None,
                    };
                    let lw_ = tw(label, Font::Small) + if icon.is_some() { 22.0 } else { 0.0 };
                    let tx = x + (w - lw_) / 2.0;
                    if let Some(ic) = icon {
                        draw_icon(&mut pm, ic, u(tx + 8.0), u(y + h / 2.0), 16.0 * s, muted());
                    }
                    labels.push((label.into(), tx + if icon.is_some() { 22.0 } else { 0.0 }, y + (h - th(Font::Small)) / 2.0, Font::Small, ink()));
                }
                Item::OpenDevices => {
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, hot, false, true, s);
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, ACCENT_FILL, 255);
                    if hot > 0.0 {
                        fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 0xffffff, (FILL_LIT as f32 * hot) as u8);
                    }
                    let t = if sync.in_group { "Manage devices" } else { "Set up devices" };
                    labels.push((t.into(), x + (w - tw(t, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, 0xffffff));
                }
                _ => {}
            }
        }
    }
    let o = M * s;
    for (t, x, y, font, rgb) in labels {
        let (y, f) = ((o + y * s).round() as i32, font as u8);
        pm.push(Op::Text(t, (o + x * s).round() as i32, y, f, rgb), y as f32 - 2.0, (y + pm.line[f as usize] + 2) as f32);
    }
    for (t, x, y, px, rgb) in big {
        let y = (o + y * s).round() as i32;
        pm.push(Op::Big(t, (o + x * s).round() as i32, y, px * s, rgb), y as f32 - px * s * 0.25, y as f32 + px * s * 1.75);
    }
    pm.ops
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(tab: usize) -> View {
        View { tab, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None }
    }

    /// The highlight the pointer leaves fades out over 120 ms as the next one fades in (D01);
    /// what was left on another tab is not drawn on this one; with less motion it goes at once.
    #[test]
    fn the_highlight_the_pointer_leaves_fades_out() {
        crate::ui::anim::test_clock(Some(20_000_000));
        let s = 1.0;
        let (lw, lh) = (((W + 2.0 * M) * s) as i32, ((H + 2.0 * M) * s) as i32);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        let on = View { hover: Some(Item::Close), hover_a: 1.0, ..view(0) };
        draw(&mut buf, lw, lh, s, &on, None);
        assert!(!animating());
        let off = View { hover: Some(Item::Tab(1)), hover_a: 0.0, ..view(0) };
        draw(&mut buf, lw, lh, s, &off, None);
        assert!((hot_of(&off, Item::Close) - 1.0).abs() < 1e-3, "the × is still lit as it is left");
        assert!(animating(), "frames while it fades");
        crate::ui::anim::test_clock(Some(20_060_000));
        assert!((hot_of(&off, Item::Close) - 0.5).abs() < 0.01);
        crate::ui::anim::test_clock(Some(20_130_000));
        assert_eq!(hot_of(&off, Item::Close), 0.0);
        assert!(!animating());
        // (another tab: nothing of the one before is left lit)
        draw(&mut buf, lw, lh, s, &on, None);
        draw(&mut buf, lw, lh, s, &view(1), None);
        assert_eq!(hot_of(&view(1), Item::Close), 0.0);
        // (less motion: gone at once)
        crate::ui::anim::test_reduced(Some(true));
        draw(&mut buf, lw, lh, s, &on, None);
        draw(&mut buf, lw, lh, s, &view(0), None);
        assert_eq!(hot_of(&view(0), Item::Close), 0.0);
        crate::ui::anim::test_reduced(None);
        crate::ui::anim::test_clock(None);
        closed();
    }

    /// The panel's height glides to the tab's own on the clock over 200 ms, whatever the
    /// frames (D03): at once the first time and with less motion; a tab changed back on the
    /// way turns it round where it is, without a jump.
    #[test]
    fn the_height_glides_on_the_clock_and_turns_round_where_it_is() {
        let s = 1.0;
        let (a, b) = (0..TABS.len()).flat_map(|i| (0..TABS.len()).map(move |j| (i, j))).find(|(i, j)| (tab_height(&view(*i), s) - tab_height(&view(*j), s)).abs() > 40.0).expect("two tabs of other heights");
        let (ha, hb) = (tab_height(&view(a), s), tab_height(&view(b), s));
        crate::ui::anim::test_clock(Some(30_000_000));
        let mut v = view(a);
        assert!(!glide_height(&mut v, s));
        assert_eq!(v.height, ha, "at once the first time");
        v.tab = b;
        assert!(glide_height(&mut v, s));
        assert_eq!(v.height, ha, "it starts where it was");
        crate::ui::anim::test_clock(Some(30_100_000));
        glide_height(&mut v, s);
        let mid = v.height;
        assert!((mid - ha) * (hb - ha) > 0.0 && (mid - hb).abs() > 0.5, "on its way at 100 ms: {mid} between {ha} and {hb}");
        // (back to the first tab: from where it is, the same moment)
        v.tab = a;
        assert!(glide_height(&mut v, s));
        assert!((v.height - mid).abs() < 0.01, "no jump when it turns round");
        crate::ui::anim::test_clock(Some(30_310_000));
        assert!(!glide_height(&mut v, s));
        assert_eq!(v.height, ha);
        // (less motion: at the tab's height at once)
        crate::ui::anim::test_reduced(Some(true));
        v.tab = b;
        assert!(!glide_height(&mut v, s));
        assert_eq!(v.height, hb);
        crate::ui::anim::test_reduced(None);
        crate::ui::anim::test_clock(None);
        closed();
    }

    /// Runs `f` with the settings as `set` makes them (one such test at a time), and puts
    /// them back.
    fn with(set: impl Fn(&mut crate::config::Config), f: impl FnOnce()) {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = crate::config::get();
        crate::config::update(|c| set(c));
        f();
        crate::config::update(|c| *c = before.clone());
    }

    fn has(tab: usize, item: Item) -> bool {
        build(&view(tab), 1.0).1.iter().any(|(i, _)| *i == item)
    }

    /// The tabs: Presets, then Appearance beside it, and no Menu tab any more. Each has an
    /// icon of its own.
    #[test]
    fn the_tabs_are_presets_and_appearance_and_there_is_no_menu_tab() {
        let names = TABS.map(|t| t.0);
        if PRESETS_HERE {
            assert_eq!(names[..], ["General", "Capture", "Presets", "Appearance", "Shortcuts", "Devices", "About"][..]);
            assert_eq!((PRESETS_TAB, LOOK_TAB), (2, 3));
        } else {
            assert_eq!(names[..], ["General", "Capture", "Appearance", "Shortcuts", "Devices", "About"]);
            assert!(PRESETS_TAB >= TABS.len());
        }
        assert!(!names.contains(&"Menu"));
        assert_eq!((TABS[LOOK_TAB].0, TABS[KEYS_TAB].0, TABS[DEVICES_TAB].0, TABS[ABOUT_TAB].0), ("Appearance", "Shortcuts", "Devices", "About"));
        assert!(TABS.iter().enumerate().all(|(i, a)| TABS.iter().skip(i + 1).all(|b| a.1 != b.1)), "no two tabs share an icon");
    }

    /// Nothing the Settings had before the tabs were rearranged is lost: every option of the
    /// old Appearance tab and of the old Capture tab is on the Capture tab or, with a ring
    /// chosen and something see-through, on the Appearance tab. (The countdown was on Capture.)
    // (the Mac App Store build has no Auto and no updater: tested for it below)
    #[cfg(not(feature = "appstore"))]
    #[test]
    fn no_option_of_the_old_settings_is_lost() {
        with(
            |c| (c.capture_menu, c.menu_focus) = (1, 1),
            || {
                let mut old_look: Vec<Item> = (0..3).map(|i| Item::P(PItem::Theme(i))).collect();
                old_look.extend((0..3).map(Item::Menu));
                old_look.extend((0..2).map(Item::Look));
                old_look.extend((0..4).map(Item::Focus));
                old_look.extend((0..5).map(Item::Far));
                old_look.push(Item::MenuSize);
                old_look.extend((0..4).map(Item::MenuSw));
                old_look.push(Item::Grad);
                if crate::ui::overlay::DELAYS {
                    old_look.extend((0..3).map(Item::Count));
                }
                for i in old_look {
                    assert!(has(LOOK_TAB, i), "{i:?} is gone from the Appearance tab");
                }
                let mut old_capture = vec![Item::Guides, Item::P(PItem::Toggle(0)), Item::P(PItem::Toggle(2)), Item::P(PItem::Toggle(3))];
                old_capture.extend((0..2).flat_map(|i| [Item::P(PItem::Folder(i)), Item::P(PItem::Change(i))]));
                if offers_desktop_menu() {
                    old_capture.push(Item::DesktopMenu);
                }
                if crate::ui::overlay::backdrop::WIN_SHADOW {
                    old_capture.push(Item::WinShadow);
                }
                if SHARPER {
                    old_capture.push(Item::Sharper);
                }
                for i in old_capture {
                    assert!(has(1, i), "{i:?} is gone from the Capture tab");
                }
                // (and the rest of the window: General, Shortcuts, About as they were)
                for i in [Item::P(PItem::Toggle(5)), Item::P(PItem::Toggle(1)), Item::Sounds, Item::HistoryKeep, Item::HistoryMax] {
                    assert!(has(0, i), "{i:?}");
                }
                assert!(has(KEYS_TAB, Item::ResetKeys) && has(KEYS_TAB, Item::P(PItem::Key(0))));
                assert!(has(ABOUT_TAB, Item::P(PItem::CheckNow)) && has(ABOUT_TAB, Item::Link(FEEDBACK)));
                // (each option on one tab only)
                for tab in (0..TABS.len()).filter(|t| *t != LOOK_TAB) {
                    assert!(!build(&view(tab), 1.0).1.iter().any(|(i, _)| opt_of(*i).is_some()), "tab {tab} has an option of the Appearance tab");
                }
            },
        );
    }

    /// The kind of menu is the first choice of the Appearance tab, and under it only what
    /// applies to the kind chosen is shown: the names on the ring and the shortcut in its
    /// middle for the rings alone; how solid the far side stays only while something goes
    /// see-through. What is not shown keeps its value. Nothing is dimmed.
    #[test]
    fn only_what_applies_to_the_kind_of_menu_is_shown() {
        // (what the code reads: see `applies`)
        let c = |menu: u8, focus: u8| crate::config::Config { capture_menu: menu, menu_focus: focus, ..crate::config::Config::default() };
        for o in Opt::ALL {
            let on = [applies(o, &c(0, 1)), applies(o, &c(1, 1)), applies(o, &c(2, 1))];
            match o {
                Opt::Names | Opt::Keys => assert_eq!(on, [false, true, true], "{o:?}"),
                Opt::Count => assert_eq!(on, [crate::ui::overlay::DELAYS; 3]),
                _ => assert_eq!(on, [true; 3], "{o:?} serves every kind of menu"),
            }
            assert_eq!(applies(o, &c(1, 0)), !matches!(o, Opt::Far) && on[1], "{o:?} with nothing see-through");
        }
        assert_eq!((MENU_SWITCHES[0].0, MENU_SWITCHES[1].0, RING_ONLY), ("Names on the ring", "Shortcuts in the middle", 2));
        for menu in 0..3u8 {
            for focus in [0u8, 2] {
                with(
                    |c| (c.capture_menu, c.menu_focus, c.menu_labels, c.menu_keys, c.menu_far) = (menu, focus, true, true, 60),
                    || {
                        let its = build(&view(LOOK_TAB), 1.0).1;
                        // (the kind of menu first, above everything)
                        let top = its.iter().map(|(_, r)| r[1]).fold(f32::MAX, f32::min);
                        assert!(its.iter().filter(|(i, _)| matches!(i, Item::Menu(_) | Item::Row(Opt::Menu))).all(|(_, r)| r[1] < top + CROW));
                        assert_eq!(its.iter().filter(|(i, _)| matches!(i, Item::Menu(_))).count(), 3);
                        for (i, _) in &its {
                            let o = opt_of(*i).expect("only options on this tab");
                            assert!(applies(o, &crate::config::get()), "menu {menu}, see-through {focus}: {i:?} is shown and does nothing");
                        }
                        for o in Opt::ALL {
                            assert_eq!(its.iter().any(|(i, _)| opt_of(*i) == Some(o)), applies(o, &crate::config::get()), "menu {menu}, see-through {focus}: {o:?}");
                        }
                        // (what is hidden keeps its value)
                        let c = crate::config::get();
                        assert!(c.menu_labels && c.menu_keys && c.menu_far == 60);
                    },
                );
            }
        }
    }

    /// What every kind of menu has stays where it is, whatever kind is chosen and whether
    /// anything goes see-through: only the two groups that open and shut lie under it.
    #[test]
    fn the_options_for_every_kind_stay_in_their_places() {
        let (cx, cw) = content();
        let place = |far: f32, ring: f32| look_tab(cx, cw, far, ring).1.into_iter().filter(|(i, _)| group_of(*i).is_none()).collect::<Vec<_>>();
        let all = place(1.0, 1.0);
        for (far, ring) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (0.4, 0.7)] {
            assert_eq!(place(far, ring), all, "at {far}, {ring}");
        }
        // (the groups lie under all of it, the far side's right under See-through)
        let (cards, parts, groups) = look_tab(cx, cw, 1.0, 1.0);
        let low = all.iter().filter(|(i, _)| !matches!(opt_of(*i), Some(Opt::See))).map(|(_, r)| r[1] + r[3]).fold(0.0f32, f32::max);
        let see = parts.iter().find(|(i, _)| *i == Item::Row(Opt::See)).unwrap().1;
        assert!(see[1] >= low && groups[0].top == see[1] + see[3] && groups[1].top > groups[0].top);
        assert_eq!((groups[0].full, groups[1].full), (CROW, 2.0 * ROW));
        // (the tab at its fullest is within the window, and nothing scrolls)
        let foot = cards.iter().map(|c| c[0] + c[1]).fold(0.0f32, f32::max);
        assert!(foot + 26.0 <= H, "{foot}");
        assert!((H - (foot + 26.0)).abs() < 12.0, "the window is as high as its tallest tab needs: {foot}");
    }

    /// A group opens with a short slide: its card grows from its top, its parts can be pointed
    /// at once it is half open, what lies under it moves down with it, and the height of the
    /// tab follows. Open and shut it is exactly the tab with and without it.
    #[test]
    fn a_group_of_options_slides_open_and_shut() {
        let (cx, cw) = content();
        let foot = |far: f32, ring: f32| look_tab(cx, cw, far, ring).0.iter().map(|c| c[0] + c[1]).fold(0.0f32, f32::max);
        let mut last = foot(0.0, 0.0);
        for k in 1..=10 {
            let f = foot(k as f32 / 10.0, k as f32 / 10.0);
            assert!(f > last, "it grows evenly");
            last = f;
        }
        assert_eq!(foot(1.0, 1.0) - foot(0.0, 0.0), CROW + GAP + 2.0 * ROW);
        with(
            |c| (c.capture_menu, c.menu_focus) = (1, 1),
            || {
                let s = 1.0;
                let (lw, lh) = (((W + 2.0 * M) * s) as i32, ((H + 2.0 * M) * s) as i32);
                let paint = |far: f32, ring: f32| {
                    reveal_force(Some((far, ring)));
                    let v = view(LOOK_TAB);
                    let (its, h) = (build(&v, s).1, tab_height(&v, s));
                    let mut buf = vec![0u8; (lw * lh * 4) as usize];
                    draw(&mut buf, lw, lh, s, &v, None);
                    reveal_force(None);
                    (buf, its, h)
                };
                // (other tests change the theme for a moment: what is seen is taken again then)
                let mut last = Ok(());
                for _ in 0..6 {
                    let th = theme();
                    last = (|| {
                        let (open, its_open, h_open) = paint(1.0, 1.0);
                        let (shut, its_shut, h_shut) = paint(0.0, 0.0);
                        let (half, its_half, h_half) = paint(0.6, 0.4);
                        if !(h_shut < h_half && h_half < h_open) {
                            return Err("the tab's height does not follow");
                        }
                        let n = |its: &[(Item, [f32; 4])], g: usize| its.iter().filter(|(i, _)| group_of(*i) == Some(g)).count();
                        if (n(&its_open, 0), n(&its_open, 1), n(&its_shut, 0), n(&its_shut, 1)) != (6, 2, 0, 0) {
                            return Err("a shut group has parts, or an open one lacks them");
                        }
                        if (n(&its_half, 0), n(&its_half, 1)) != (6, 0) {
                            return Err("a group can be pointed at before it is half open, or not after");
                        }
                        if half == open || half == shut {
                            return Err("half open looks as open or as shut");
                        }
                        // (as the settings make it: the same pictures)
                        let v = view(LOOK_TAB);
                        let mut plain = vec![0u8; (lw * lh * 4) as usize];
                        draw(&mut plain, lw, lh, s, &v, None);
                        if plain != open {
                            return Err("open by force differs from open by the settings");
                        }
                        Ok(())
                    })();
                    if last.is_ok() && theme() == th {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(30));
                }
                last.unwrap();
                // (and with the toolbar and nothing see-through: the tab without the groups)
                crate::config::update(|c| (c.capture_menu, c.menu_focus) = (0, 0));
                let v = view(LOOK_TAB);
                assert_eq!(tab_height(&v, 1.0), (foot(0.0, 0.0) + 26.0).max(TOP + TABS.len() as f32 * 40.0 + 74.0).round());
            },
        );
    }

    /// Every word of the Appearance tab has its room: the names in their chips, each label
    /// left of its chips or its slider, the switches' two lines left of the switch.
    #[test]
    fn the_words_of_the_appearance_tab_fit() {
        assert_eq!(MENUS, ["Toolbar", "Ring with tools", "Compact ring"]);
        assert_eq!(LOOKS, ["Glass", "Halo"]);
        assert_eq!((chips_of(Opt::Look).label, chips_of(Opt::Menu).label, chips_of(Opt::Count).label), ("Look", "Menu", "Countdown"));
        let (_, cw) = content();
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let wide = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
            for o in [Opt::Theme, Opt::Look, Opt::Menu, Opt::See, Opt::Far, Opt::Count] {
                let row = chips_of(o);
                for (name, chip) in &row.chips {
                    assert!(wide(name, Font::Small) <= chip - 8.0, "{name} in a chip of {chip} at {s}: {}", wide(name, Font::Small));
                }
                // (left of the chips' track, 8 units clear of it)
                let room = cw - 12.0 - row.wide() - 2.0 - 12.0 - 8.0;
                assert!(wide(row.label, Font::Body) <= room, "{} at {s}: {} in {room}", row.label, wide(row.label, Font::Body));
            }
            // (the size: left of its number and its slider)
            assert!(wide(SIZE, Font::Body) <= cw - 12.0 - 12.0 - 190.0 - 10.0 - wide("150 %", Font::Body) - 8.0);
            for (title, sub) in MENU_SWITCHES.iter().copied().chain([GRAD, ("", FAV_SUBS[1])]) {
                let room = cw - 12.0 - (12.0 + 36.0 + 12.0);
                assert!(wide(title, Font::Body) <= room && wide(sub, Font::Small) <= room, "{title}: {sub} at {s}");
            }
            // (two lines of a switch's row within its height)
            let line = |f: Font| text::measure("Ag", f, s).1 as f32 / s;
            assert!(22.0 + line(Font::Small) <= ROW - 2.0 && 4.0 + line(Font::Body) <= 22.0 + 1.0);
        }
    }

    /// The Presets tab: only the three big presets, side by side, each with the picture of
    /// its own menu over its name, what it is and how it counts down; nothing else to set.
    #[test]
    fn the_presets_tab_has_the_three_presets_and_their_pictures() {
        if !PRESETS_HERE {
            return;
        }
        let (cx, cw) = content();
        let (cards, its) = build(&view(PRESETS_TAB), 1.0);
        assert_eq!(its.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [Item::Preset(0), Item::Preset(1), Item::Preset(2)]);
        assert_eq!(cards.len(), 1);
        assert_eq!(crate::config::PRESETS.map(|p| (p.name, p.capture_menu)), [("Calm", 0), ("Premium", 1), ("Compact", 2)]);
        for (k, (_, r)) in its.iter().enumerate() {
            assert!(r[0] >= cx + 12.0 - 0.5 && r[0] + r[2] <= cx + cw - 12.0 + 0.5 && r[2] > 140.0 && r[3] >= 160.0, "a big tile: {r:?}");
            if k > 0 {
                assert!((r[0] - (its[k - 1].1[0] + its[k - 1].1[2]) - 8.0).abs() < 0.01 && r[1] == its[0].1[1]);
            }
            assert!(r[1] + r[3] <= cards[0][0] + cards[0][1]);
        }
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let wide = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
            let w = its[0].1[2];
            for p in crate::config::PRESETS {
                assert!(wide(p.name, Font::Body) <= w - 20.0 && wide(p.sub, Font::Small) <= w - 20.0, "{} at {s}", p.name);
                assert!(wide(crate::ui::overlay::count::STYLES[p.countdown as usize], Font::Small) <= w - 36.0, "{}'s countdown at {s}", p.name);
            }
            let head = 12.0 + wide(PRESET_TITLE, Font::Body) + 10.0 + wide(PRESET_SUB, Font::Small);
            assert!(head <= cw - 12.0 - (wide("Custom", Font::Small) + 18.0) - 8.0, "the head at {s}");
            assert!(PRESET_FOOT.iter().all(|l| wide(l, Font::Small) <= cw - 4.0), "the foot at {s}");
        }
        // (no option stands here: they are all on the Appearance tab)
        assert!(its.iter().all(|(i, _)| opt_of(*i).is_none()));
        assert!(!has(LOOK_TAB, Item::Preset(0)));
    }

    /// The presets' tiles: the one the settings are is ringed, and "Custom" shows once anything
    /// was changed by hand. A click sets all of it and never the theme.
    #[test]
    fn a_preset_click_sets_the_menu_and_custom_shows_after_a_change_by_hand() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = crate::config::get();
        // (the usual settings of the tests are no preset's)
        assert_eq!(preset_now(), None);
        for (i, p) in crate::config::PRESETS.iter().enumerate() {
            crate::config::update(|c| c.theme = 2);
            pick_menu(Item::Preset(i as u8));
            let c = crate::config::get();
            assert_eq!(preset_now(), Some(i));
            assert_eq!((c.capture_menu, c.menu_look, c.menu_focus, c.menu_size, c.menu_grad), (p.capture_menu, p.menu_look, p.menu_focus, p.menu_size, p.menu_grad));
            assert_eq!(c.theme, 2, "a preset changed the theme");
            // (changed by hand: Custom; changed back: the preset again)
            pick_menu(Item::Look(1 - p.menu_look));
            assert_eq!(preset_now(), None);
            pick_menu(Item::Look(p.menu_look));
            assert_eq!(preset_now(), Some(i));
            toggle_menu_switch(2);
            assert_eq!(preset_now(), None);
            toggle_menu_switch(2);
            // (the names and the shortcut in the middle are no part of a preset)
            toggle_menu_switch(0);
            toggle_menu_switch(1);
            assert_eq!(preset_now(), Some(i));
            toggle_menu_switch(0);
            toggle_menu_switch(1);
        }
        crate::config::update(|c| *c = before.clone());
    }

    /// Every option under the Menu row is the chosen kind's own, but the theme: a click on the
    /// Menu row brings that kind's back, a change touches only it, and a preset's picture shows
    /// the names and the shortcut its own kind has.
    #[test]
    fn the_menu_row_brings_back_each_kinds_own_options() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = crate::config::get();
        pick_menu(Item::Menu(1));
        pick_menu(Item::Look(1));
        pick_menu(Item::Count(2));
        pick_menu(Item::Grad);
        toggle_menu_switch(0);
        slider_key(Item::MenuSize, 2);
        pick_menu(Item::Menu(0));
        crate::config::update(|c| c.theme = 1);
        let c = crate::config::get();
        assert_eq!((c.menu_look, c.countdown, c.menu_grad, c.menu_labels, c.menu_size, c.theme), (0, 0, false, false, 100, 1), "the toolbar has its own");
        pick_menu(Item::Focus(0));
        toggle_menu_switch(2);
        pick_menu(Item::Menu(1));
        let c = crate::config::get();
        assert_eq!((c.menu_look, c.countdown, c.menu_grad, c.menu_labels, c.menu_size, c.theme), (1, 2, true, true, MENU_SIZE_MAX, 1));
        assert_eq!((c.menu_focus, c.menu_fav), (1, false), "the toolbar's change stayed the toolbar's");
        assert!(switches()[11] && switches()[16] && !switches()[13]);
        // (what applies is judged by the kind's own: nothing goes see-through on the toolbar)
        pick_menu(Item::Menu(0));
        assert!(!applies(Opt::Far, &crate::config::get()));
        assert!(applies(Opt::Far, &{ let mut c = crate::config::get(); c.choose_menu(1); c }));
        // (a preset's picture: the names on the ring its kind has)
        assert!(preset_look(&crate::config::PRESETS[1]).labels && !preset_look(&crate::config::PRESETS[2]).labels);
        crate::config::update(|c| *c = before.clone());
    }

    /// The Presets tab's picture: each tile shows its own menu (the three differ), the preset
    /// chosen is ringed, and "Custom" shows exactly while the settings are no preset's.
    #[test]
    fn the_presets_draw_their_menus_and_custom_shows_when_changed_by_hand() {
        if !PRESETS_HERE {
            return;
        }
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = 1.0;
        let (lw, lh) = (((W + 2.0 * M) * s) as i32, ((H + 2.0 * M) * s) as i32);
        let paint = |v: &View| {
            let mut buf = vec![0u8; (lw * lh * 4) as usize];
            draw(&mut buf, lw, lh, s, v, None);
            buf
        };
        let part = |buf: &[u8], r: [f32; 4]| -> Vec<u8> {
            let px = |d: f32| ((M + d) * s).round() as usize;
            (px(r[1])..px(r[1] + r[3])).flat_map(|y| buf[(y * lw as usize + px(r[0])) * 4..(y * lw as usize + px(r[0] + r[2])) * 4].to_vec()).collect()
        };
        let (cx, cw) = content();
        // (other tests change the theme for a moment: what is seen is taken again then)
        let mut last = Ok(());
        for _ in 0..6 {
            let th = theme();
            crate::ui::preview::presets_leave();
            last = (|| {
                let v = view(PRESETS_TAB);
                let its = build(&v, s).1;
                let tile = |i: u8| its.iter().find(|(it, _)| *it == Item::Preset(i)).unwrap().1;
                let pic = |i: u8| [tile(i)[0] + 10.0, tile(i)[1] + 10.0, tile(i)[2] - 20.0, PRESET_PIC - 4.0];
                let head = [cx + cw - 80.0, TOP + 4.0, 76.0, PRESET_HEAD - 6.0];
                let custom = paint(&v);
                // (each picture is a picture: not one flat colour, and not its neighbour's)
                for i in 0..3u8 {
                    let p = part(&custom, pic(i));
                    if p.chunks_exact(4).all(|q| q == &p[..4]) {
                        return Err("a preset has no picture");
                    }
                    if p == part(&custom, pic((i + 1) % 3)) {
                        return Err("two presets show the same menu");
                    }
                }
                let before = crate::config::get();
                pick_menu(Item::Preset(1));
                let chosen = paint(&v);
                crate::config::update(|c| *c = before.clone());
                if part(&custom, [tile(1)[0], tile(1)[1], tile(1)[2], 6.0]) == part(&chosen, [tile(1)[0], tile(1)[1], tile(1)[2], 6.0]) {
                    return Err("the preset chosen looks as the others");
                }
                if part(&custom, head) == part(&chosen, head) {
                    return Err("Custom shows with a preset chosen, or never");
                }
                Ok(())
            })();
            if last.is_ok() && theme() == th {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        crate::ui::preview::presets_leave();
        last.unwrap();
    }

    /// A preset's picture that plays stops once another tab is shown: it moves only while its
    /// tile is drawn, so it would stay "moving" for ever, and the window would ask for frames
    /// for it on a tab where it is not.
    #[test]
    fn a_preset_that_plays_stops_on_another_tab() {
        if !PRESETS_HERE {
            return;
        }
        let s = 1.0;
        let (lw, lh) = (((W + 2.0 * M) * s) as i32, ((H + 2.0 * M) * s) as i32);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        crate::ui::preview::presets_leave();
        let pointed = View { hover: Some(Item::Preset(1)), ..view(PRESETS_TAB) };
        draw(&mut buf, lw, lh, s, &pointed, None);
        assert!(crate::ui::preview::presets_moving() || crate::ui::anim::reduced(), "the preset pointed at plays");
        draw(&mut buf, lw, lh, s, &view(0), None);
        assert!(!crate::ui::preview::presets_moving(), "a preset still plays on General");
        crate::ui::preview::presets_leave();
    }

    /// The whole row of an option points at it: a chip wins where it lies, beside it the row;
    /// the rows are not something Tab stops at.
    #[test]
    fn the_whole_row_of_an_option_points_at_it() {
        with(
            |c| (c.capture_menu, c.menu_focus) = (2, 3),
            || {
                let (cx, cw) = content();
                let its = build(&view(LOOK_TAB), 1.0).1;
                let at = |x: f32, y: f32| its.iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| *i);
                for (item, r) in its.iter().filter(|(i, _)| matches!(i, Item::Look(_) | Item::Menu(_) | Item::Focus(_) | Item::Far(_) | Item::Count(_) | Item::P(PItem::Theme(_)) | Item::MenuSize)) {
                    assert_eq!(at(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), Some(*item));
                    assert_eq!(at(cx + 30.0, r[1] + r[3] / 2.0).and_then(opt_of), opt_of(*item));
                    assert!(matches!(at(cx + 30.0, r[1] + r[3] / 2.0), Some(Item::Row(_))));
                    assert!(r[0] >= cx + 150.0, "{item:?} reaches its label");
                }
                for (item, r) in its.iter().filter(|(i, _)| matches!(i, Item::Row(_) | Item::MenuSw(_) | Item::Grad)) {
                    assert_eq!((r[0], r[2]), (cx, cw), "{item:?}");
                }
                assert!(!focusable(&view(LOOK_TAB), 1.0).iter().any(|i| matches!(i, Item::Row(_))));
                // (every option has its row, and each is some option's)
                for o in Opt::ALL {
                    assert!(its.iter().any(|(i, _)| opt_of(*i) == Some(o)), "{o:?}");
                }
            },
        );
    }

    /// The keys of an open capture are named in full, the long ones of the last row too.
    #[test]
    fn the_keys_of_a_capture_are_named_in_full() {
        let (_, cw) = content();
        let all = crate::ui::overlay::capture_keys();
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            for (i, (name, k)) in all.iter().copied().enumerate() {
                let (col, x) = fixed_col(i, all.len(), cw);
                let kw = text::measure(&crate::ui::keys(k), Font::Small, s).0 as f32 / s;
                assert_eq!(fit_end(name, col - kw - 22.0, Font::Small, s), name, "at {s}");
                assert!(x + col <= cw - 24.0 + 0.01);
            }
        }
        // (three across; a last row of two shares the width between the two)
        assert_eq!(fixed_col(4, 14, 424.0), (400.0 / 3.0, 400.0 / 3.0));
        assert_eq!(fixed_col(13, 14, 424.0), (200.0, 200.0));
        assert_eq!(fixed_col(12, 13, 424.0), (400.0, 0.0));
        // (a last row of three: the short one first, the two long ones share the rest)
        assert_eq!((fixed_col(12, 15, 424.0), fixed_col(13, 15, 424.0), fixed_col(14, 15, 424.0)), ((96.0, 0.0), (152.0, 96.0), (152.0, 248.0)));
        assert_eq!(fixed_col(4, 15, 424.0), (400.0 / 3.0, 400.0 / 3.0));
    }

    /// A press on the history's track beside its knob moves it one step towards the press, not
    /// to the press: one stray click no longer removes most of the history.
    #[test]
    fn a_press_beside_the_knob_moves_it_one_step() {
        let v = View { tab: 0, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None };
        let track = items(&v, 1.0).into_iter().find(|(i, _)| *i == Item::HistoryMax).expect("the slider").1;
        let n = history_max_shown();
        let low = n.saturating_sub(1).max(1);
        slide_start(Item::HistoryMax, &v, 1.0, track[0] + 2.0);
        let shown = history_max_shown();
        SLIDING.store(0, std::sync::atomic::Ordering::SeqCst);
        assert!(shown < n && shown >= low.min(n - 1).saturating_sub(10), "{n} went to {shown}");
        // and further on the far left is not reached at once
        assert!(shown > 1, "{n} went to {shown}");
    }

    const TRACK: [f32; 4] = [400.0, 300.0, 190.0, 42.0];

    #[test]
    fn the_slider_runs_from_one_to_a_thousand() {
        assert_eq!(history_max_at(TRACK, TRACK[0]), 1);
        assert_eq!(history_max_at(TRACK, TRACK[0] - 500.0), 1);
        assert_eq!(history_max_at(TRACK, TRACK[0] + SLIDER_PAD), 1);
        assert_eq!(history_max_at(TRACK, TRACK[0] + TRACK[2] - SLIDER_PAD), 1000);
        assert_eq!(history_max_at(TRACK, TRACK[0] + TRACK[2] + 500.0), 1000);
        // (the knob stands where its number is: the usual 50 and 100 can be found again)
        for n in [1usize, 10, 50, 100, 250, 1000] {
            let x = TRACK[0] + SLIDER_PAD + history_max_along(n) * (TRACK[2] - 2.0 * SLIDER_PAD);
            assert_eq!(history_max_at(TRACK, x), n);
        }
    }

    #[test]
    fn the_numbers_rise_with_the_pointer_and_are_round() {
        let mut seen = std::collections::BTreeSet::new();
        let mut last = 0;
        let mut x = TRACK[0];
        while x <= TRACK[0] + TRACK[2] {
            let n = history_max_at(TRACK, x);
            assert!(n >= last && (1..=1000).contains(&n));
            let round = match n {
                n if n < 20 => 1,
                n if n < 50 => 5,
                n if n < 200 => 10,
                n if n < 500 => 25,
                _ => 50,
            };
            assert_eq!(n % round, 0, "{n}");
            last = n;
            seen.insert(n);
            x += 0.25;
        }
        // (every number from 1 to 20 can be set, and the round ones above)
        assert!((1..=20).all(|n| seen.contains(&n)));
        assert!([25, 50, 100, 200, 500, 1000].iter().all(|n| seen.contains(n)));
    }

    /// The switch of the right-click entry says where the entry shows and, on Windows 11,
    /// behind which step: under its title, on one line where that fits beside the switch, else
    /// on two, and then the row grows to hold them. Offered only where the entry can be made.
    #[test]
    fn the_right_click_switch_says_where_the_entry_is() {
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let wide = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
            let room = content().1 - 12.0 - 60.0;
            let (lines, h) = desktop_lines(s);
            assert!(wide(DESKTOP_TITLE, Font::Body) <= room);
            assert!(lines.iter().all(|l| wide(l, Font::Small) <= room), "a line runs under the switch at {s}");
            assert!((lines.len() == 1 && h == ROW) || (lines.len() == 2 && h == ROW + 18.0), "{lines:?} in {h}");
            assert!(lines.concat().contains("Desktop and folder backgrounds") && lines.concat().contains("Show more options on Windows 11"));
            // the row in the window is that high, and the card under it begins after it
            let v = View { tab: 1, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None };
            let (cards, its) = build(&v, s);
            // (the countdown's looks moved to the Menu tab)
            assert!(!its.iter().any(|(i, _)| matches!(i, Item::Count(_))));
            match its.iter().find(|(i, _)| *i == Item::DesktopMenu) {
                Some((_, r)) => {
                    assert!(offers_desktop_menu());
                    assert_eq!((r[1], r[3]), (TOP + CAPTURE_ROWS * ROW, h));
                    assert_eq!(cards[0], [TOP, CAPTURE_ROWS * ROW + h]);
                    assert_eq!(cards[1][0], TOP + CAPTURE_ROWS * ROW + h + GAP);
                }
                // (a Store copy, and a Mac: no such switch, and no room left for one)
                None => assert!(!offers_desktop_menu() && cards[0] == [TOP, CAPTURE_ROWS * ROW]),
            }
        }
    }

    /// "Sounds" is a switch of its own on the General tab, under the note, its words beside
    /// the switch at every scaling; off at first. Switched on, the shutter is heard at once;
    /// switched off, nothing.
    #[test]
    fn the_sounds_switch_is_on_the_general_tab_and_plays_the_shutter() {
        use crate::sound::{asked, Sound};
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert!(!crate::config::Config::default().sounds);
        let v = View { tab: 0, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None };
        let its = items(&v, 1.0);
        let at = |i: Item| its.iter().find(|(x, _)| *x == i).map(|(_, r)| *r);
        let (note, sounds, keep) = (at(Item::P(PItem::Toggle(1))).unwrap(), at(Item::Sounds).expect("the switch"), at(Item::HistoryKeep).unwrap());
        assert!(sounds[1] >= note[1] + note[3] - 0.5 && keep[1] >= sounds[1] + sounds[3] + GAP - 0.5, "{note:?} {sounds:?} {keep:?}");
        for tab in 1..TABS.len() {
            assert!(!items(&View { tab, ..v.clone() }, 1.0).iter().any(|(i, _)| *i == Item::Sounds), "tab {tab}");
        }
        // (both lines beside the switch, with 12 on both its sides)
        let room = content().1 - 12.0 - (12.0 + 36.0 + 12.0);
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            for (t, f) in [(SOUNDS.0, Font::Body), (SOUNDS.1, Font::Small)] {
                assert!(text::measure(t, f, s).0 as f32 / s <= room, "{t:?} at {s}");
            }
        }
        let before = crate::config::get().sounds;
        crate::config::update(|c| c.sounds = false);
        asked();
        toggle_sounds();
        assert!(crate::config::get().sounds && switches()[SOUNDS_SW]);
        assert_eq!(asked(), vec![Sound::Shutter]);
        toggle_sounds();
        assert!(!crate::config::get().sounds && !switches()[SOUNDS_SW]);
        assert!(asked().is_empty());
        crate::config::update(|c| c.sounds = before);
    }

    /// "Sharper text recognition" is a switch on the Capture tab (Windows only), under the
    /// window's shadow and over the right-click entry, its words (either line under the title)
    /// beside the switch at every scaling; off at first, and a click turns it on and off.
    #[test]
    fn the_sharper_text_switch_is_on_the_capture_tab() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert!(!crate::config::Config::default().sharper_ocr && !crate::config::fresh_config().sharper_ocr);
        // (a settings file from before it was there: off)
        assert!(!serde_json::from_str::<crate::config::Config>(r#"{"sounds":true}"#).unwrap().sharper_ocr);
        assert_eq!(SHARPER, cfg!(windows));
        let v = View { tab: 1, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None };
        let its = items(&v, 1.0);
        let at = |i: Item| its.iter().find(|(x, _)| *x == i).map(|(_, r)| *r);
        let Some(row) = at(Item::Sharper) else {
            assert!(!SHARPER);
            return;
        };
        assert_eq!(row[1], TOP + (CAPTURE_ROWS - 1.0) * ROW);
        if let Some(shadow) = at(Item::WinShadow) {
            assert!(row[1] >= shadow[1] + shadow[3] - 0.5);
        }
        if let Some(desk) = at(Item::DesktopMenu) {
            assert!(desk[1] >= row[1] + row[3] - 0.5);
        }
        for tab in (0..TABS.len()).filter(|t| *t != 1) {
            assert!(!items(&View { tab, ..v.clone() }, 1.0).iter().any(|(i, _)| *i == Item::Sharper), "tab {tab}");
        }
        let room = content().1 - 12.0 - (12.0 + 36.0 + 12.0);
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            for (t, f) in [(SHARPER_TEXT.0, Font::Body), (SHARPER_TEXT.1, Font::Small), (SHARPER_TEXT.2, Font::Small)] {
                assert!(text::measure(t, f, s).0 as f32 / s <= room, "{t:?} at {s}");
            }
        }
        let before = crate::config::get().sharper_ocr;
        crate::config::update(|c| c.sharper_ocr = false);
        toggle_sharper();
        assert!(crate::config::get().sharper_ocr && switches()[SHARPER_SW]);
        toggle_sharper();
        assert!(!crate::config::get().sharper_ocr && !switches()[SHARPER_SW]);
        crate::config::update(|c| c.sharper_ocr = before);
    }

    /// A row with a title and a line under it: both lines, with the tails of p and g and the
    /// commas, inside the row's hover highlight at every scale (the highlight cut through the
    /// line under "Sounds", 17 Dec 2026); the title clear of the line under it.
    #[test]
    fn two_line_rows_fit_their_highlight() {
        for s in [1.0f32, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
            let th = |f: Font| text::measure("Agp,", f, s).1 as f32 / s;
            assert!(TITLE_Y >= ROW_PAD, "{s}");
            assert!(SUB_Y + th(Font::Small) <= ROW - ROW_PAD, "scale {s}: the second line ends at {} in a highlight that ends at {}", SUB_Y + th(Font::Small), ROW - ROW_PAD);
            assert!(TITLE_Y + th(Font::Body) <= SUB_Y + 1.0, "scale {s}: the title runs into the line under it");
            // (the desktop entry's row grows a line at a time, and its last line still fits)
            for n in 1..=3 {
                let h = ROW + DESKTOP_LINE * (n - 1) as f32;
                assert!(SUB_Y + DESKTOP_LINE * (n - 1) as f32 + th(Font::Small) <= h - ROW_PAD, "scale {s}, {n} lines");
            }
        }
    }

    #[test]
    fn the_general_tab_has_the_history_rows() {
        let v = View { tab: 0, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None };
        let its = items(&v, 1.0);
        let keep = its.iter().find(|(i, _)| *i == Item::HistoryKeep).expect("the switch").1;
        let max = its.iter().find(|(i, _)| *i == Item::HistoryMax).expect("the slider").1;
        // (the slider is under the switch, inside the window)
        assert!(max[1] >= keep[1] + keep[3] - 0.5);
        assert!(max[1] + max[3] <= H - 8.0, "{max:?}");
        assert!(max[0] + max[2] <= W);
        // (and they are on no other tab)
        for tab in 1..TABS.len() {
            let v = View { tab, ..v.clone() };
            assert!(!items(&v, 1.0).iter().any(|(i, _)| matches!(i, Item::HistoryKeep | Item::HistoryMax)));
        }
    }

    #[test]
    fn a_portable_copy_says_so_and_offers_neither_to_install_nor_to_remove() {
        let about = || build(&View { tab: ABOUT_TAB, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None }, 1.0).1;
        let offers = |its: &[(Item, [f32; 4])]| its.iter().any(|(i, _)| matches!(i, Item::P(PItem::Install) | Item::P(PItem::Uninstall)));
        // (any other copy: no such line; on Windows one of the two buttons)
        assert_eq!(portable_line(), None);
        assert_eq!(offers(&about()), cfg!(windows));
        let plain = desktop_lines(1.0);
        assert!(!plain.0.iter().any(|l| l.contains("this PC")));
        let folder = std::path::PathBuf::from(r"E:\Tools\Skyshot\Skyshot data");
        crate::config::PORTABLE_MADE_UP.with(|p| *p.borrow_mut() = Some(folder));
        assert_eq!(portable_line().as_deref(), Some(r"Portable · settings in E:\Tools\Skyshot\Skyshot data"));
        // (neither button, in Settings or in the tray's panel; the other buttons still share
        // the row out to the cards' right edge)
        let its = about();
        assert!(!offers(&its));
        assert!(!panel::layout(1.0).0.iter().any(|(i, _)| matches!(i, PItem::Install | PItem::Uninstall)));
        let (cx, cw) = content();
        let last = its.iter().filter(|(i, _)| matches!(i, Item::Link(_) | Item::Welcome) && *i != Item::Link(FEEDBACK)).map(|(_, r)| r[0] + r[2]).fold(0.0f32, f32::max);
        assert!((last - (cx + cw)).abs() < 0.5, "{last} {}", cx + cw);
        // (the two switches that are not kept in its folder say that they write to this PC;
        // the row of the right-click entries is a line higher for it)
        assert!(THIS_PC.contains("this PC"));
        let (lines, h) = desktop_lines(1.0);
        assert_eq!((lines[0].as_str(), lines.len(), h), (THIS_PC, plain.0.len() + 1, plain.1 + 18.0));
        let room = content().1 - 12.0 - (12.0 + 36.0 + 12.0);
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            assert!(text::measure(THIS_PC, Font::Small, s).0 as f32 / s <= room);
            // (the line of the About tab fits beside the icon, the folder's own name kept)
            let said = format!("{PORTABLE_SAYS}{}", fit(r"E:\A long folder\Another long folder name\And a third\Tools\Skyshot\Skyshot data", cw - 94.0 - 12.0 - text::measure(PORTABLE_SAYS, Font::Small, s).0 as f32 / s, s));
            assert!(said.starts_with("Portable · settings in ") && said.ends_with(r"Skyshot data") && text::measure(&said, Font::Small, s).0 as f32 / s <= cw - 94.0 - 12.0 + 0.5, "{said}");
        }
        // (it draws, on every tab)
        for tab in 0..TABS.len() {
            let v = View { tab, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None };
            assert!(tab_height(&v, 1.0) <= H);
        }
        crate::config::PORTABLE_MADE_UP.with(|p| *p.borrow_mut() = None);
    }

    /// The Mac App Store build has no updater: About has no Updates switch and no Check now
    /// (nor a chip for the store page, until Skyshot has its App Store id), and says the App
    /// Store updates it.
    #[cfg(feature = "appstore")]
    #[test]
    fn the_store_build_has_no_updater_on_the_about_tab() {
        assert!(crate::ui::store_copy());
        let v = View { tab: ABOUT_TAB, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None };
        let (_, its) = build(&v, 1.0);
        assert!(!its.iter().any(|(i, _)| *i == Item::P(PItem::Toggle(UPDATES))), "no Updates switch");
        assert!(!its.iter().any(|(i, _)| *i == Item::P(PItem::CheckNow)), "no Check now");
    }

    // (the Mac App Store build has no updater: tested for it above)
    #[cfg(not(feature = "appstore"))]
    #[test]
    fn checking_for_updates_is_on_the_about_tab_and_everything_there_is_inside() {
        let v = View { tab: ABOUT_TAB, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None };
        let (cards, its) = build(&v, 1.0);
        let switch = its.iter().find(|(i, _)| *i == Item::P(PItem::Toggle(UPDATES))).expect("the switch").1;
        let now = its.iter().find(|(i, _)| *i == Item::P(PItem::CheckNow)).expect("Check now").1;
        // (the button lies in the switch's row, left of the switch itself)
        assert!(now[1] >= switch[1] && now[1] + now[3] <= switch[1] + switch[3]);
        assert!(now[0] + now[2] <= switch[0] + switch[2] - 12.0 - 36.0);
        // (three cards and the row of "Send feedback", one under the other, and the buttons
        // under the last, in the window)
        assert_eq!(cards.len(), 4);
        // (the row of buttons at the foot, Show welcome among them, is as wide as the cards:
        // it begins where they begin and ends where they end, with even gaps)
        let (cx, cw) = content();
        let mut row: Vec<[f32; 4]> = its.iter().filter(|(i, _)| matches!(i, Item::Link(_) | Item::Welcome | Item::P(PItem::Uninstall) | Item::P(PItem::Install)) && *i != Item::Link(FEEDBACK)).map(|(_, r)| *r).collect();
        row.sort_by(|a, b| a[0].total_cmp(&b[0]));
        assert!(its.iter().any(|(i, _)| *i == Item::Welcome) && row.len() >= 4);
        assert!((row[0][0] - cx).abs() < 0.5 && (row.last().unwrap()[0] + row.last().unwrap()[2] - (cx + cw)).abs() < 0.5, "{row:?}");
        assert!(row.windows(2).all(|w| (w[1][0] - w[0][0] - w[0][2] - 8.0).abs() < 0.5 && w[0][1] == w[1][1]));
        for w in cards.windows(2) {
            assert!(w[0][0] + w[0][1] <= w[1][0], "{cards:?}");
        }
        let foot = cards[2][0] + cards[2][1];
        for (item, r) in &its {
            assert!(r[1] >= TOP - 0.5 && r[1] + r[3] <= H - 8.0 && r[0] + r[2] <= W, "{r:?}");
            if matches!(item, Item::Link(_)) {
                assert!(r[1] >= foot, "a button lies on the last card: {r:?}");
            }
        }
        // (and it is on no other tab)
        for tab in 0..ABOUT_TAB {
            let v = View { tab, ..v.clone() };
            assert!(!items(&v, 1.0).iter().any(|(i, _)| matches!(i, Item::P(PItem::CheckNow) | Item::P(PItem::Toggle(UPDATES)))), "tab {tab}");
        }
    }

    /// "Send feedback" has a row of its own on the About tab, as wide as the cards, between
    /// the last card and the buttons, and leads to the project's discussions.
    #[test]
    fn send_feedback_has_its_own_row_and_opens_the_discussions() {
        assert_eq!(LINKS[FEEDBACK], ("Send feedback", "https://github.com/zoranmod/skyshot/discussions"));
        let v = View { tab: ABOUT_TAB, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None };
        let (cx, cw) = content();
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let (cards, its) = build(&v, s);
            let rows: Vec<[f32; 4]> = its.iter().filter(|(i, _)| *i == Item::Link(FEEDBACK)).map(|(_, r)| *r).collect();
            assert_eq!(rows.len(), 1);
            let r = rows[0];
            assert_eq!((r[0], r[2]), (cx, cw));
            assert!(cards.iter().any(|c| c[0] == r[1] && c[1] == r[3]), "the row has no card of its own");
            // (nothing else in its row: under the cards before it, over every button)
            let [_, _, done] = about_cards();
            assert!(r[1] >= done + ABOUT_DONE + GAP - 0.5);
            for (i, o) in its.iter().filter(|(i, _)| matches!(i, Item::Link(_) | Item::Welcome | Item::P(PItem::Install) | Item::P(PItem::Uninstall)) && *i != Item::Link(FEEDBACK)) {
                assert!(o[1] >= r[1] + r[3] + 8.0, "{i:?} lies on the feedback row");
            }
            // (its words fit beside the icon and the mark of a link)
            let wide = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
            assert!(wide(FEEDBACK_SUB, Font::Small) <= cw - 44.0 - 40.0 && wide(LINKS[FEEDBACK].0, Font::Body) <= cw - 44.0 - 40.0);
            // (Tab reaches it)
            assert!(focusable(&v, s).contains(&Item::Link(FEEDBACK)));
        }
    }

    #[test]
    fn every_tab_is_as_high_as_it_needs_and_nothing_lies_below_its_foot() {
        let mut heights = Vec::new();
        for tab in 0..TABS.len() {
            let v = View { tab, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None };
            let h = tab_height(&v, 1.0);
            assert!(h <= H, "tab {tab}: {h}");
            let (cards, its) = build(&v, 1.0);
            for c in &cards {
                assert!(c[0] + c[1] <= h - 8.0, "tab {tab}: a card below the foot: {c:?} in {h}");
            }
            for (item, r) in &its {
                let _ = item;
                assert!(r[1] + r[3] <= h - 8.0, "tab {tab}: a part below the foot: {r:?} in {h}");
            }
            heights.push(h);
        }
        // (General no longer stands half empty: it is clearly lower than the tallest)
        let most = heights.iter().copied().fold(0.0f32, f32::max);
        assert!(heights[0] < most - 120.0, "{heights:?}");
        // (a height being glided to is drawn as it is; none drawn taller than the window)
        let v = View { tab: 0, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 400.0, focus: None };
        assert_eq!(shown_height(&v, 1.0), 400.0);
        assert_eq!(shown_height(&View { height: 9_000.0, ..v.clone() }, 1.0), H);
    }

    #[test]
    fn what_was_done_is_told_in_numbers_only_for_what_was_done() {
        let st = crate::config::Stats { shots: 1240, pages: 0, recordings: 1, since: 0 };
        assert_eq!(stats_tiles(&st), vec![("1,240".to_string(), "screenshots"), ("1".to_string(), "recording")]);
        assert!(stats_tiles(&crate::config::Stats { shots: 0, pages: 0, recordings: 0, since: 5 }).is_empty());
    }

    #[test]
    fn the_shortcuts_tab_lists_every_shortcut_inside_the_window() {
        set_keys_sub(0);
        let v = View { tab: KEYS_TAB, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None };
        let its = items(&v, 1.0);
        let keys: Vec<[f32; 4]> = its.iter().filter(|(i, _)| matches!(i, Item::P(PItem::Key(_)))).map(|(_, r)| *r).collect();
        assert_eq!(keys.len(), crate::config::HOTKEYS);
        assert_eq!(panel::shortcut_acts().count(), crate::config::HOTKEYS);
        let reset = its.iter().find(|(i, _)| *i == Item::ResetKeys).expect("the reset button").1;
        for r in keys.iter().chain(std::iter::once(&reset)) {
            assert!(r[1] >= TOP - 0.5 && r[1] + r[3] <= H - 8.0, "{r:?}");
        }
        // (the reset button is under the last row)
        assert!(keys.iter().all(|r| r[1] + r[3] <= reset[1]));

        // Switch to Annotation sub-tab and verify all 13 tool shortcut chips fit inside the window.
        set_keys_sub(1);
        assert!(tab_height(&v, 1.0) <= H);
        let a_its = items(&v, 1.0);
        assert!(a_its.iter().any(|(i, _)| *i == Item::KeysSub(0)) && a_its.iter().any(|(i, _)| *i == Item::KeysSub(1)));
        let tool_keys: Vec<[f32; 4]> = a_its.iter().filter(|(i, _)| matches!(i, Item::ToolKey(_))).map(|(_, r)| *r).collect();
        assert_eq!(tool_keys.len(), crate::config::TOOL_SHORTCUTS);
        let a_reset = a_its.iter().find(|(i, _)| *i == Item::ResetToolKeys).expect("annotation reset button").1;
        for r in tool_keys.iter().chain(std::iter::once(&a_reset)) {
            assert!(r[1] >= TOP - 0.5 && r[1] + r[3] <= H - 8.0, "{r:?}");
        }
        assert!(tool_keys.iter().all(|r| r[1] + r[3] <= a_reset[1]));
        set_keys_sub(0);
    }

    /// Tab reaches the two sliders, and Left, Right, Home and End move the one reached: the
    /// menu's size by its steps of 5 between 50 and 150, the history's number along its curve.
    #[test]
    fn the_sliders_are_reached_by_tab_and_moved_by_the_keys() {
        with(
            |c| (c.menu_size, c.history_max) = (100, 50),
            || {
                assert!(focusable(&view(LOOK_TAB), 1.0).contains(&Item::MenuSize));
                assert!(focusable(&view(0), 1.0).contains(&Item::HistoryMax));
                assert!(is_slider(Item::MenuSize) && is_slider(Item::HistoryMax) && !is_slider(Item::Grad));
                let size = || crate::config::get().menu_size;
                for (step, want) in [(1i8, 105u16), (1, 110), (-1, 105), (-2, 50), (-1, 50), (2, 150), (1, 150), (-1, 145)] {
                    assert!(slider_key(Item::MenuSize, step));
                    assert_eq!(size(), want);
                }
                let kept = || crate::config::get().history_max;
                for (step, want) in [(1i8, 60usize), (-1, 50), (-1, 45), (2, crate::history::MOST_ITEMS), (1, crate::history::MOST_ITEMS), (-2, 1), (-1, 1), (1, 2)] {
                    assert!(slider_key(Item::HistoryMax, step));
                    assert_eq!(kept(), want);
                }
                assert!(!slider_key(Item::Grad, 1) && !slider_key(Item::Menu(1), 1));
                // (the one reached wears the ring of what the keys have reached: it is drawn)
                let s = 1.0;
                let (lw, lh) = (((W + 2.0 * M) * s) as i32, ((H + 2.0 * M) * s) as i32);
                let mut plain = vec![0u8; (lw * lh * 4) as usize];
                let mut focused = plain.clone();
                draw(&mut plain, lw, lh, s, &view(LOOK_TAB), None);
                draw(&mut focused, lw, lh, s, &View { focus: Some(Item::MenuSize), ..view(LOOK_TAB) }, None);
                assert!(plain != focused || theme() != theme());
            },
        );
    }

    /// A frame drawn over the frame before, in the window's own buffer, is pixel for pixel the
    /// frame drawn whole into an empty one: whatever changed between the two (what the pointer
    /// is on and how far its highlight has faded in, knobs on their way, what Tab has reached,
    /// the height gliding, the content sliding in, a slider dragged, options opening, a
    /// setting changed), and only the rows that changed are drawn again.
    #[test]
    fn a_frame_drawn_over_the_one_before_is_the_frame_drawn_whole() {
        // (the clock of this thread stands still: a highlight the pointer left fades by it, and
        // the two drawings compared must be of the same moment)
        crate::ui::anim::test_clock(Some(50_000_000));
        for s in [1.0f32, 2.0] {
            // (one test at a time changes the settings; `with` takes the same lock itself)
            let one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let (lw, lh) = (((W + 2.0 * M) * s) as i32, ((H + 2.0 * M) * s) as i32);
            let mut kept = vec![0u8; (lw * lh * 4) as usize];
            let mut fresh = vec![0u8; kept.len()];
            let mut small = 0;
            // (drawn over what `kept` holds, and whole into `fresh`, which must be the same)
            let mut same = |what: &str, v: &View, kept: &mut Vec<u8>| -> i32 {
                // (other tests change the theme for a moment, which is everybody's: a frame
                // drawn across such a moment is drawn again)
                for _ in 0..40 {
                    let th = theme();
                    draw(kept, lw, lh, s, v, None);
                    let drew = DREW.with(|d| d.get());
                    let last = LAST.with(|l| l.borrow_mut().take());
                    fresh.fill(0);
                    draw(&mut fresh, lw, lh, s, v, None);
                    let whole = DREW.with(|d| d.get());
                    LAST.with(|l| *l.borrow_mut() = last);
                    if theme() != th {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        continue;
                    }
                    assert_eq!(whole, lh, "an empty picture is drawn whole");
                    if let Some(i) = kept.iter().zip(fresh.iter()).position(|(a, b)| a != b) {
                        let j = kept.iter().zip(fresh.iter()).rposition(|(a, b)| a != b).unwrap_or(i);
                        panic!("{what}, at scale {s}: the pixel at {}, {} is not the one a whole drawing leaves ({} rows were drawn; the last that differs is in row {}; the window is {} high)", (i / 4) as i32 % lw, (i / 4) as i32 / lw, drew, (j / 4) as i32 / lw, v.height);
                    }
                    return drew;
                }
                panic!("the theme never stayed for a frame");
            };
            // (a step from one state to the next that must be a strip of the window, or
            // nothing: tried again when the theme was changed under it, which draws everything)
            type Same<'a> = &'a mut dyn FnMut(&str, &View, &mut Vec<u8>) -> i32;
            let step = |same: Same, what: &str, from: &dyn Fn() -> View, to: &dyn Fn() -> View, kept: &mut Vec<u8>, most: i32, least: i32| {
                let mut drew = 0;
                for _ in 0..10 {
                    let th = theme();
                    same(what, &from(), kept);
                    drew = same(what, &to(), kept);
                    if theme() == th && drew >= least && drew <= most {
                        return;
                    }
                }
                panic!("{what}, at scale {s}: {drew} rows of {lh} were drawn (between {least} and {most} are right)");
            };
            for tab in 0..TABS.len() {
                let base = View { height: tab_height(&view(tab), s), ..view(tab) };
                same("a tab", &base, &mut kept);
                // (nothing changed: nothing is drawn)
                step(&mut same, "the same again", &|| base.clone(), &|| base.clone(), &mut kept, 0, 0);
                let parts: Vec<Item> = items(&base, s).into_iter().map(|(i, _)| i).filter(|i| !matches!(i, Item::Preset(_))).collect();
                for item in &parts {
                    for a in [0.3, 1.0] {
                        let drew = same(&format!("{item:?} pointed at"), &View { hover: Some(*item), hover_a: a, ..base.clone() }, &mut kept);
                        if drew > 0 && drew * 4 < lh {
                            small += 1;
                        }
                    }
                }
                same("the pointer gone", &base, &mut kept);
                for k in [0.2, 0.7, 1.0] {
                    same("knobs on their way", &View { knobs: [k; SWITCHES], ..base.clone() }, &mut kept);
                }
                for f in focusable(&base, s) {
                    same(&format!("Tab at {f:?}"), &View { focus: Some(f), ..base.clone() }, &mut kept);
                }
                for d in [9.0, 4.0, 0.0] {
                    same("the content sliding in", &View { slide: d, ..base.clone() }, &mut kept);
                }
                for h in [base.height + 37.0, base.height + 12.5, base.height, (base.height - 61.0).max(300.0), base.height] {
                    same("the height gliding", &View { height: h.min(H), ..base.clone() }, &mut kept);
                }
            }
            // The sliders dragged, and what they show put back.
            for (tab, held) in [(0, &SLIDING), (LOOK_TAB, &MENU_SLIDING)] {
                let base = View { height: tab_height(&view(tab), s), ..view(tab) };
                same("before a slider is dragged", &base, &mut kept);
                for (was, n) in [(0usize, 60usize), (60, 135), (135, 100)] {
                    let at = |n: usize| {
                        held.store(n, std::sync::atomic::Ordering::SeqCst);
                        base.clone()
                    };
                    step(&mut same, "a slider dragged", &|| at(was), &|| at(n), &mut kept, lh / 4, 1);
                }
                held.store(0, std::sync::atomic::Ordering::SeqCst);
                same("the slider let go", &base, &mut kept);
            }
            // The Appearance tab: options chosen, and the groups of options opening and shutting.
            drop(one);
            with(
                |c| (c.capture_menu, c.menu_focus, c.menu_look) = (1, 1, 0),
                || {
                    reveal_force(Some((1.0, 1.0)));
                    let base = View { height: tab_height(&view(LOOK_TAB), s), ..view(LOOK_TAB) };
                    let look = |i: u8| {
                        crate::config::update(|c| c.menu_look = i);
                        base.clone()
                    };
                    step(&mut same, "another look chosen", &|| look(0), &|| look(1), &mut kept, lh / 4, 1);
                    crate::config::update(|c| (c.capture_menu, c.menu_focus, c.countdown) = (2, 3, 1));
                    same("three options changed", &base, &mut kept);
                    for (far, ring) in [(0.8, 1.0), (0.35, 0.6), (0.0, 0.2), (0.0, 0.0), (0.5, 0.5), (1.0, 1.0)] {
                        reveal_force(Some((far, ring)));
                        let v = View { height: tab_height(&view(LOOK_TAB), s), ..view(LOOK_TAB) };
                        same(&format!("the groups {far} and {ring} open"), &v, &mut kept);
                    }
                    reveal_force(None);
                },
            );
            // (the theme: everything is drawn again)
            let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let before = theme();
            for t in [1u8, 2, 0] {
                set_theme(t);
                assert_eq!(same("another theme", &view(1), &mut kept), lh);
            }
            set_theme(before);
            assert!(small > 40, "only {small} of the highlights were drawn as a strip of the window");
        }
        closed();
        crate::ui::anim::test_clock(None);
    }

    /// What frames at rest make ahead (the presets' pictures, the other tabs' text, the other
    /// themes' glass and text) is what a frame makes when it needs it: every tab in every
    /// theme, drawn from what was made ahead, is pixel for pixel the tab drawn with nothing
    /// kept; and the frames that made it drew nothing and left the theme as it was.
    #[test]
    fn what_is_made_ahead_is_what_a_frame_would_make() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = 1.5;
        let (lw, lh) = (((W + 2.0 * M) * s) as i32, ((H + 2.0 * M) * s) as i32);
        let mut bd = Pixmap::new((W * s) as u32, (H * s) as u32).unwrap();
        for (i, b) in bd.data_mut().iter_mut().enumerate() {
            *b = if i % 4 == 3 { 255 } else { ((i.wrapping_mul(2654435761) >> 11) % 230) as u8 };
        }
        let before = theme();
        closed();
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        let base = View { height: tab_height(&view(0), s), ..view(0) };
        draw(&mut buf, lw, lh, s, &base, Some(&bd));
        WARM_ON.with(|w| w.set(true));
        let mut n = 0;
        draw(&mut buf, lw, lh, s, &base, Some(&bd));
        // (other tests change the theme for a moment, which is everybody's: a frame drawn
        // across such a moment is not counted)
        while warming() && n < 400 {
            let th = theme();
            draw(&mut buf, lw, lh, s, &base, Some(&bd));
            let moved = theme() != th || LAST.with(|l| l.borrow().as_ref().map(|l| l.key.3 != th).unwrap_or(true));
            assert!(moved || !drew(), "a frame that made something ahead drew");
            n += 1;
        }
        WARM_ON.with(|w| w.set(false));
        assert!(!warming() && n >= 3 + TABS.len(), "only {n} pieces were made ahead");
        let mut fresh = vec![0u8; buf.len()];
        for th in [1u8, 2, 0] {
            set_theme(th);
            // (three tabs of each theme drawn fresh: the system's text is everybody's, and a
            // test that draws much of it slows the timings of others)
            for tab in [1, LOOK_TAB, ABOUT_TAB] {
                let v = View { height: tab_height(&view(tab), s), ..view(tab) };
                for k in 0..8 {
                    set_theme(th);
                    LAST.with(|l| l.borrow_mut().take());
                    draw(&mut buf, lw, lh, s, &v, Some(&bd));
                    let kept_glass = GLASS.with(|g| g.borrow().len());
                    let masks = MASKS.with(|m| std::mem::take(&mut *m.borrow_mut()));
                    GLASS.with(|g| g.borrow_mut().clear());
                    GROUND.with(|g| *g.borrow_mut() = None);
                    LAST.with(|l| l.borrow_mut().take());
                    fresh.fill(0);
                    draw(&mut fresh, lw, lh, s, &v, Some(&bd));
                    MASKS.with(|m| *m.borrow_mut() = masks);
                    for t in [0u8, 1, 2] {
                        set_theme(t);
                        glass_of(&Ctx { lw, lh, s, bd: Some(&bd) }, ((M + H) * s).round() - M * s);
                    }
                    set_theme(th);
                    if theme() != th || (buf != fresh && k < 7) {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        continue;
                    }
                    assert!(buf == fresh, "tab {tab} in theme {th}: what was made ahead draws otherwise");
                    assert!(kept_glass == 3, "the glass of every theme is kept ({kept_glass})");
                    break;
                }
            }
        }
        set_theme(before);
        closed();
    }

    /// The height gliding over a real backdrop (the glass then has its own colours, and the
    /// hairlines along the sides differ by a shade from one height to the next): each frame
    /// draws only the rows of the window's foot and its side edges, and is pixel for pixel the
    /// frame drawn whole.
    #[test]
    fn the_height_gliding_draws_the_foot_and_is_the_frame_drawn_whole() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for s in [1.0f32, 1.5, 2.0] {
            let (lw, lh) = (((W + 2.0 * M) * s) as i32, ((H + 2.0 * M) * s) as i32);
            let mut bd = Pixmap::new((W * s) as u32, (H * s) as u32).unwrap();
            for (i, b) in bd.data_mut().iter_mut().enumerate() {
                *b = if i % 4 == 3 { 255 } else { ((i.wrapping_mul(2654435761) >> 13) % 200) as u8 };
            }
            let mut kept = vec![0u8; (lw * lh * 4) as usize];
            let mut fresh = vec![0u8; kept.len()];
            for tab in [0, LOOK_TAB] {
                let base = View { height: tab_height(&view(tab), s), ..view(tab) };
                // (as the window's own frames glide it: down by 120, back up, and a little past)
                let mut heights = vec![base.height];
                for to in [base.height - 120.0, (base.height + 50.0).min(H), base.height] {
                    let mut h = *heights.last().unwrap();
                    for _ in 0..12 {
                        h += (to - h) * 0.13;
                        heights.push(h.clamp(200.0, H));
                    }
                }
                heights.extend([base.height - 0.4, base.height + 0.3, base.height]);
                let mut glided = 0;
                for (k, h) in heights.iter().enumerate() {
                    let v = View { height: h.min(H), ..base.clone() };
                    let th = theme();
                    draw(&mut kept, lw, lh, s, &v, Some(&bd));
                    let drew = DREW.with(|d| d.get());
                    let last = LAST.with(|l| l.borrow_mut().take());
                    fresh.fill(0);
                    draw(&mut fresh, lw, lh, s, &v, Some(&bd));
                    LAST.with(|l| *l.borrow_mut() = last);
                    if theme() != th {
                        continue;
                    }
                    if let Some(i) = kept.iter().zip(fresh.iter()).position(|(a, b)| a != b) {
                        panic!("tab {tab}, scale {s}, height {h}: the pixel at {}, {} is not the one a whole drawing leaves ({drew} rows drawn)", (i / 4) as i32 % lw, (i / 4) as i32 / lw);
                    }
                    if k > 0 && drew > 0 && drew * 3 < lh {
                        glided += 1;
                    }
                }
                assert!(glided > 20, "tab {tab}, scale {s}: only {glided} frames of the height gliding were a strip of the window");
            }
        }
        closed();
    }

    /// A line of text laid from what is kept of it is, pixel for pixel, the line `text::draw`
    /// draws: on glass and on nothing, in light and in dark ink, cut by the picture's edges.
    #[test]
    fn a_line_of_text_laid_from_what_is_kept_is_the_line_drawn() {
        let (w, h) = (300, 80);
        for s in [1.0f32, 1.5, 2.0] {
            for (t, font, big, rgb) in [("Whole page, By hand", 0u8, None, 0xf2f2f7u32), ("Settings", 2, None, 0x1c1c22), ("Version 2.5.0 · gjy", 3, None, 0x8e8e93), ("1,240", 0, Some(26.0 * s), 0xffffff)] {
                for (x, y) in [(20, 12), (-9, -5), (w - 40, h - 9)] {
                    for ground in [0u8, 90, 255] {
                        let mut a: Vec<u8> = (0..w * h * 4).map(|i| if ground == 90 { (i * 7 % 251) as u8 } else { ground }).collect();
                        let mut b = a.clone();
                        match big {
                            Some(px) => text::draw_px(&mut a, w, h, x, y, t, px, rgb),
                            None => text::draw(&mut a, w, h, x, y, t, FONTS[font as usize], rgb, 255, s),
                        }
                        // (twice: as it is first kept, and from what is kept)
                        let mut c = b.clone();
                        lay_text(&mut b, w, h, x, y, t, font, big, rgb, s);
                        lay_text(&mut c, w, h, x, y, t, font, big, rgb, s);
                        assert!(a == b && a == c, "{t:?} at {x}, {y}, scale {s}, on {ground}");
                    }
                }
            }
        }
    }

    /// How long the window takes to draw at 200 %: each tab whole, the frames of what moves in
    /// it (a highlight fading in under the pointer, knobs gliding, a slider dragged, the
    /// height gliding, the tab's content sliding in), and a frame of a group of options
    /// sliding open on the Appearance tab. For 120 frames a second each must be under 8.3 ms.
    /// (`cargo test --release settings_frame_time -- --ignored --nocapture`)
    #[test]
    #[ignore]
    fn settings_frame_time() {
        let s = 2.0;
        let (lw, lh) = (((W + 2.0 * M) * s) as i32, ((H + 2.0 * M) * s) as i32);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        let bd = Pixmap::new((W * s) as u32, (H * s) as u32);
        let frame = |buf: &mut [u8], v: &View, whole: bool| {
            if whole {
                LAST.with(|l| l.borrow_mut().take());
            }
            let t0 = std::time::Instant::now();
            draw(buf, lw, lh, s, v, bd.as_ref());
            t0.elapsed().as_secs_f64() * 1000.0
        };
        let said = |what: &str, mut t: Vec<f64>| {
            t.sort_by(|a, b| a.total_cmp(b));
            eprintln!("{what}: {} frames, median {:.2} ms, worst {:.2} ms", t.len(), t[t.len() / 2], t[t.len() - 1]);
        };
        // (the first frame ever also loads the fonts and fills the glass: told apart. The
        // system's text is readied as Skyshot starts: `warm_text`, here as there)
        #[cfg(windows)]
        warm_text();
        std::thread::sleep(std::time::Duration::from_millis(400));
        eprintln!("the first frame of all: {:.1} ms", frame(&mut buf, &view(0), true));
        for tab in 0..TABS.len() {
            let base = View { height: tab_height(&view(tab), s), ..view(tab) };
            let first = frame(&mut buf, &base, true);
            said(&format!("{}: whole (the first {first:.1} ms)", TABS[tab].0), (0..30).map(|_| frame(&mut buf, &base, true)).collect());
            // (the pointer goes over every part, each highlight fading in over ten frames)
            let mut t = Vec::new();
            for (item, _) in items(&base, s) {
                for k in 1..=10 {
                    t.push(frame(&mut buf, &View { hover: Some(item), hover_a: k as f32 / 10.0, ..base.clone() }, false));
                }
            }
            said(&format!("{}: a highlight fading in", TABS[tab].0), t);
            said(&format!("{}: every knob gliding", TABS[tab].0), (1..=20).map(|k| frame(&mut buf, &View { knobs: [k as f32 / 20.0; SWITCHES], ..base.clone() }, false)).collect());
            said(&format!("{}: the height gliding", TABS[tab].0), (1..=20).map(|k| frame(&mut buf, &View { height: (base.height - 60.0 + 3.0 * k as f32).min(H), ..base.clone() }, false)).collect());
            said(&format!("{}: the content sliding in", TABS[tab].0), (0..=20).map(|k| frame(&mut buf, &View { slide: 10.0 - k as f32 / 2.0, ..base.clone() }, false)).collect());
        }
        for (tab, held, name) in [(0, &SLIDING, "the history's slider dragged"), (LOOK_TAB, &MENU_SLIDING, "the size's slider dragged")] {
            let base = View { height: tab_height(&view(tab), s), ..view(tab) };
            frame(&mut buf, &base, true);
            let t = (0..40)
                .map(|k| {
                    held.store(50 + (k * 37) % 100, std::sync::atomic::Ordering::SeqCst);
                    frame(&mut buf, &base, false)
                })
                .collect();
            held.store(0, std::sync::atomic::Ordering::SeqCst);
            said(name, t);
        }
        with(
            |c| (c.capture_menu, c.menu_focus) = (1, 1),
            || {
                let mut t = Vec::new();
                for k in (1..40).chain((1..40).rev()) {
                    reveal_force(Some((k as f32 / 40.0, k as f32 / 40.0)));
                    let v = View { height: tab_height(&view(LOOK_TAB), s), ..view(LOOK_TAB) };
                    t.push(frame(&mut buf, &v, false));
                }
                reveal_force(None);
                said("Appearance, both groups sliding open and shut", t);
            },
        );
        closed();
    }

    /// The toolbar's icons side by side on dark and on light glass, at 16, 20 and 40 pixels,
    /// to compare by eye (`SKYSHOT_ICON_SHEET=file.png cargo test --release icon_sheet -- --ignored`).
    #[test]
    #[ignore]
    fn icon_sheet() {
        let Ok(path) = std::env::var("SKYSHOT_ICON_SHEET") else { return };
        let icons = [Icon::Copy, Icon::Save, Icon::Pin, Icon::Ocr, Icon::Scroll, Icon::Wheel, Icon::Backdrop, Icon::Margin, Icon::Stopwatch, Icon::Camera, Icon::Video, Icon::Print, Icon::Private, Icon::Pdf, Icon::Undo, Icon::Close];
        let (w, h) = (icons.len() as i32 * 64 + 24, 2 * 190);
        let mut px = vec![0u8; (w * h * 4) as usize];
        {
            let mut pm = PixmapMut::from_bytes(&mut px, w as u32, h as u32).unwrap();
            for (band, (ground, ink)) in [(0x1c1c22u32, 0xf2f2f7u32), (0xf4f4f8, 0x1c1c22)].into_iter().enumerate() {
                let y0 = band as f32 * 190.0;
                crate::draw::fill_rect(&mut pm, 0.0, y0, w as f32, 190.0, ground, 255);
                for (i, icon) in icons.into_iter().enumerate() {
                    let cx = 44.0 + i as f32 * 64.0;
                    crate::draw::draw_icon(&mut pm, icon, cx, y0 + 26.0, 16.0, ink);
                    crate::draw::draw_icon(&mut pm, icon, cx, y0 + 62.0, 20.0, ink);
                    crate::draw::draw_icon(&mut pm, icon, cx, y0 + 108.0, 40.0, ink);
                    crate::draw::draw_icon(&mut pm, icon, cx, y0 + 160.0, 32.0, ink);
                }
            }
        }
        let png = crate::output::encode_png_at(&crate::output::Image { w: w as u32, h: h as u32, px }, 100).unwrap();
        std::fs::write(path, png).unwrap();
    }

    /// Save and Whole page side by side, with Copy and By hand, on dark and on light glass, at
    /// 16, 20 and 24 units at 100 % and at 200 %
    /// (`SKYSHOT_ICON_PAIR=file.png cargo test --release icon_sheet -- --ignored`).
    #[test]
    #[ignore]
    fn icon_sheet_of_save_and_whole_page() {
        let Ok(path) = std::env::var("SKYSHOT_ICON_PAIR") else { return };
        let icons = [Icon::Save, Icon::Scroll, Icon::Copy, Icon::Wheel];
        let (w, h) = (2 * 300, 2 * 150);
        let mut px = vec![0u8; (w * h * 4) as usize];
        {
            let mut pm = PixmapMut::from_bytes(&mut px, w as u32, h as u32).unwrap();
            for (band, (ground, ink)) in [(0x1c1c22u32, 0xf2f2f7u32), (0xf4f4f8, 0x1c1c22)].into_iter().enumerate() {
                let y0 = band as f32 * 150.0;
                crate::draw::fill_rect(&mut pm, 0.0, y0, w as f32, 150.0, ground, 255);
                for (half, scale) in [1.0f32, 2.0].into_iter().enumerate() {
                    let mut y = y0 + 16.0;
                    for size in [16.0f32, 20.0, 24.0] {
                        y += size * scale / 2.0;
                        for (i, icon) in icons.into_iter().enumerate() {
                            crate::draw::draw_icon(&mut pm, icon, half as f32 * 300.0 + 40.0 + i as f32 * 64.0, y, size * scale, ink);
                        }
                        y += size * scale / 2.0 + 12.0;
                    }
                }
            }
        }
        let png = crate::output::encode_png_at(&crate::output::Image { w: w as u32, h: h as u32, px }, 100).unwrap();
        std::fs::write(path, png).unwrap();
    }

    /// Whole page is never read as Save: the two differ in their outline, not in a detail.
    /// Save is a square, full from side to side at every height; Whole page is a small page
    /// over two chevrons, so most of what Save covers it leaves empty, and its lower half is
    /// narrow where Save's is as wide as its upper half.
    #[test]
    fn whole_page_does_not_look_like_save() {
        // (what each covers at 16 and at 20 pixels: its pixels, and the box they fill)
        for size in [16usize, 20, 40] {
            let inked = |icon: Icon| {
                let n = size + 8;
                let mut px = vec![0u8; n * n * 4];
                let mut pm = PixmapMut::from_bytes(&mut px, n as u32, n as u32).unwrap();
                crate::draw::draw_icon(&mut pm, icon, n as f32 / 2.0, n as f32 / 2.0, size as f32, 0xffffff);
                (0..n * n).map(|i| px[i * 4 + 3] > 96).collect::<Vec<bool>>()
            };
            let n = size + 8;
            let (save, page) = (inked(Icon::Save), inked(Icon::Scroll));
            // (the outline: each row filled from its first inked pixel to its last)
            let outline = |m: &[bool]| {
                let mut o = vec![false; n * n];
                for y in 0..n {
                    let row = &m[y * n..(y + 1) * n];
                    if let (Some(a), Some(b)) = (row.iter().position(|v| *v), row.iter().rposition(|v| *v)) {
                        o[y * n + a..=y * n + b].fill(true);
                    }
                }
                o
            };
            let (so, po) = (outline(&save), outline(&page));
            let both = so.iter().zip(&po).filter(|(a, b)| **a && **b).count() as f32;
            let either = so.iter().zip(&po).filter(|(a, b)| **a || **b).count() as f32;
            assert!(both / either < 0.7, "at {size} pixels Whole page fills {} of the outline of Save", both / either);
            // (the lower third: Save is as wide as it is anywhere, Whole page comes to a point)
            let wide = |o: &[bool], y: usize| o[y * n..(y + 1) * n].iter().filter(|v| **v).count();
            let foot = 4 + size * 17 / 20;
            assert!(wide(&po, foot) * 2 < wide(&so, foot - size / 10).max(1), "at {size} pixels the foot of Whole page is as wide as Save's");
            // (and nothing of it is the stem of an arrow: no inked column runs through its middle below the page)
            let stem = (4 + size / 2..4 + size * 16 / 20).filter(|y| page[y * n + n / 2] && !page[y * n + n / 2 - size / 8] && !page[y * n + n / 2 + size / 8]).count();
            assert!(stem * 4 < size, "at {size} pixels Whole page has the stem of an arrow");
        }
    }

    /// How long a change of an option takes at 200 %, from the click to the first frame that
    /// shows it in both windows: the settings written to their file, the Settings window
    /// drawn, the live preview drawn; and the frames after it. A change must show within a
    /// frame or two (8.3 ms each at 120 a second), and no frame after it may stall.
    /// (`cargo test --release settings_change_time -- --ignored --nocapture`)
    #[test]
    #[ignore]
    fn settings_change_time() {
        use crate::ui::setlive;
        let s = 2.0f32;
        let (lw, lh) = (((W + 2.0 * M) * s) as i32, ((H + 2.0 * M) * s) as i32);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        let (sw, sh) = setlive::window(setlive::WIDE, H, s);
        let mut side = vec![0u8; (sw * sh * 4) as usize];
        let bd = Pixmap::new((W * s) as u32, (H * s) as u32);
        let sbd = Pixmap::new((setlive::WIDE * s) as u32, (H * s) as u32);
        let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
        type Click = (&'static str, fn());
        let clicks: [Click; 9] = [
            ("Menu: Compact ring", || pick_menu(Item::Menu(2))),
            ("Menu: Toolbar", || pick_menu(Item::Menu(0))),
            ("Menu: Ring with tools", || pick_menu(Item::Menu(1))),
            ("Look: Halo", || pick_menu(Item::Look(1))),
            ("See-through: Off", || pick_menu(Item::Focus(0))),
            ("See-through: Lens", || pick_menu(Item::Focus(3))),
            ("Graduated sizes", || pick_menu(Item::Grad)),
            ("Names on the ring", || toggle_menu_switch(0)),
            ("Size, a step by the keys", || {
                slider_key(Item::MenuSize, 1);
            }),
        ];
        // (each change is written by the settings' own thread, as in the program)
        crate::config::UPDATE_WAITS.with(|w| w.set(false));
        with(
            |c| (c.capture_menu, c.menu_focus, c.menu_look, c.menu_size) = (1, 1, 0, 100),
            || {
                setlive::reset();
                let mut v = View { knobs: switches().map(|on| on as u8 as f32), ..view(LOOK_TAB) };
                // (one frame of both windows as the window's own code has it: the knobs and
                // the height glide on, the Settings window is drawn, then the preview)
                let mut frame = |v: &mut View, buf: &mut [u8], side: &mut [u8], dt: f32| {
                    let t = std::time::Instant::now();
                    for (k, to) in v.knobs.iter_mut().zip(switches()) {
                        crate::ui::anim::approach(k, to as u8 as f32, dt, 0.14);
                    }
                    let want = tab_height(v, s);
                    v.height = if v.height <= 0.0 || (v.height - want).abs() <= 0.5 { want } else { v.height + (want - v.height) * (dt * 16.0).min(1.0) };
                    draw(buf, lw, lh, s, v, bd.as_ref());
                    let own = ms(t);
                    let t = std::time::Instant::now();
                    setlive::draw(side, sw, sh, s, true, setlive::WIDE, shown_height(v, s), sbd.as_ref());
                    (own, ms(t))
                };
                let (a, b) = frame(&mut v, &mut buf, &mut side, 0.008);
                eprintln!("the Appearance tab opened: the window {a:.1} ms, the preview {b:.1} ms");
                let settle = |v: &mut View, buf: &mut [u8], side: &mut [u8], frame: &mut dyn FnMut(&mut View, &mut [u8], &mut [u8], f32) -> (f64, f64)| {
                    let (mut worst, mut n) = ((0.0f64, 0.0f64), 0);
                    let t0 = std::time::Instant::now();
                    while (animating() || setlive::animating() || (v.height - tab_height(v, s)).abs() > 0.5 || v.knobs != switches().map(|on| on as u8 as f32)) && ms(t0) < 4000.0 {
                        let (a, b) = frame(v, buf, side, 0.008);
                        worst = (worst.0.max(a), worst.1.max(b));
                        n += 1;
                        std::thread::sleep(std::time::Duration::from_millis(4));
                    }
                    (worst, n)
                };
                settle(&mut v, &mut buf, &mut side, &mut frame);
                for (name, click) in clicks {
                    let t = std::time::Instant::now();
                    click();
                    let save = ms(t);
                    let (own, live) = frame(&mut v, &mut buf, &mut side, 0.008);
                    let first = ms(t);
                    let ((wa, wb), n) = settle(&mut v, &mut buf, &mut side, &mut frame);
                    eprintln!("{name}: the first frame after {first:.1} ms (settings written {save:.1}, window {own:.1}, preview {live:.1}); then {n} frames, worst window {wa:.1} ms, worst preview {wb:.1} ms");
                }
                // (the slider dragged: nothing is written until it is let go)
                let mut worst = (0.0f64, 0.0f64);
                for k in 0..60 {
                    MENU_SLIDING.store(50 + ((k * 5) % 105) as usize, std::sync::atomic::Ordering::SeqCst);
                    let (a, b) = frame(&mut v, &mut buf, &mut side, 0.008);
                    worst = (worst.0.max(a), worst.1.max(b));
                }
                MENU_SLIDING.store(0, std::sync::atomic::Ordering::SeqCst);
                eprintln!("the size's slider dragged, 60 steps: worst window {:.1} ms, worst preview {:.1} ms", worst.0, worst.1);
                // (the theme: both windows fill their glass anew, unless it was filled ahead
                // while they were at rest, as the window does: `warm`)
                WARM_ON.with(|w| w.set(true));
                draw(&mut buf, lw, lh, s, &v, bd.as_ref());
                while warming() {
                    draw(&mut buf, lw, lh, s, &v, bd.as_ref());
                }
                while setlive::warm(sw, sh, s, true, setlive::WIDE, sbd.as_ref()) {}
                WARM_ON.with(|w| w.set(false));
                let before = theme();
                for th in [1u8, 2, 0] {
                    let t = std::time::Instant::now();
                    set_theme(th);
                    let (own, live) = frame(&mut v, &mut buf, &mut side, 0.008);
                    eprintln!("theme {th}: the first frame after {:.1} ms (window {own:.1}, preview {live:.1})", ms(t));
                    settle(&mut v, &mut buf, &mut side, &mut frame);
                }
                set_theme(before);
                setlive::reset();
            },
        );
        closed();
    }

    #[test]
    fn there_is_a_knob_for_every_switch() {
        assert_eq!(switches().len(), SWITCHES);
        assert!(HISTORY_KEEP < SWITCHES && SHARE_PINS < SWITCHES && HISTORY_KEEP != SHARE_PINS);
    }

    #[test]
    fn tab_goes_through_the_appearance_tabs_choices_and_switches() {
        with(
            |c| (c.capture_menu, c.menu_focus) = (1, 1),
            || {
                let v = View { tab: LOOK_TAB, hover: None, hover_a: 1.0, knobs: [0.0; SWITCHES], slide: 0.0, height: 0.0, focus: None };
                let all = focusable(&v, 1.0);
                assert!(all.contains(&Item::Menu(2)) && all.contains(&Item::Focus(3)) && all.contains(&Item::Far(4)) && all.contains(&Item::MenuSw(3)) && all.contains(&Item::Grad));
                assert!(all.contains(&Item::Look(1)) && all.contains(&Item::P(PItem::Theme(2))) && all.contains(&Item::MenuSw(0)));
                // (the kind of menu first; and through the presets on their own tab)
                assert_eq!(all[0], Item::Menu(0));
                if PRESETS_HERE {
                    assert_eq!(focusable(&View { tab: PRESETS_TAB, ..v.clone() }, 1.0), [Item::Preset(0), Item::Preset(1), Item::Preset(2)]);
                }
                assert!(!all.iter().any(|i| matches!(i, Item::Tab(_))));
                // round, both ways
                let first = focus_step(&v, 1.0, false).unwrap();
                assert_eq!(first, all[0]);
                let last = focus_step(&v, 1.0, true).unwrap();
                assert_eq!(last, *all.last().unwrap());
                let v2 = View { focus: Some(last), ..v.clone() };
                assert_eq!(focus_step(&v2, 1.0, false), Some(all[0]));
            },
        );
    }

}

