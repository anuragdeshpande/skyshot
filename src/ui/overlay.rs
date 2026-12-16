//! The capture overlay, without its window: the selection, the marks, the glass toolbar, the
//! right-click menu, and the picture of all of it. The window that shows it and feeds it the
//! mouse and the keyboard is the platform's (win/overlay.rs, mac/overlay.rs).

use crate::draw::*;
use crate::glass;
use crate::output::Shot;
use crate::text::{self, Font};
use crate::ui::anim::{Glide, HOVER_IN, HOVER_OUT};
use tiny_skia::PixmapMut;


/// The colours on the toolbar itself. White and the rest are in the palette (`colors::PALETTE`,
/// which has these five among its twelve).
pub const COLORS: [u32; 5] = [0xff3b30, 0xffcc00, 0x34c759, 0x0a84ff, 0x111111];
/// The size setting (line thickness, text height) runs from 1 to 30.
pub const SIZE_MAX: f32 = 30.0;
pub const VIDEO: u32 = 0xff6b81;
pub use colors::{panel_spot, Keep, Pal, PalHit};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct R {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl R {
    pub fn norm(self) -> R {
        R { l: self.l.min(self.r), t: self.t.min(self.b), r: self.l.max(self.r), b: self.t.max(self.b) }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    pub fn has(&self, x: i32, y: i32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
}

/// The drawing tools on the toolbar. Each is a family: its variants are in the row that opens
/// beside the toolbar, and the one chosen last stays (also for the next capture).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    None,
    /// An arrow, a double arrow, a line.
    Arrow,
    /// A rectangle, an ellipse, a filled box, a triangle, a star, a check mark.
    Shape,
    /// A pen, a highlighter: drawn by hand.
    Pen,
    /// Text, or text in a bubble.
    Text,
    Step,
    /// Blur, or large squares.
    Hide,
    /// A spotlight, or a lens that enlarges.
    Focus,
}

impl Tool {
    pub const ALL: [Tool; 7] = [Tool::Arrow, Tool::Shape, Tool::Pen, Tool::Text, Tool::Step, Tool::Hide, Tool::Focus];

    /// Where the tool is among `ALL` (and in `Overlay::vars`).
    pub fn idx(self) -> usize {
        match self {
            Tool::None | Tool::Arrow => 0,
            Tool::Shape => 1,
            Tool::Pen => 2,
            Tool::Text => 3,
            Tool::Step => 4,
            Tool::Hide => 5,
            Tool::Focus => 6,
        }
    }

    /// How many variants it has.
    pub fn count(self) -> u8 {
        match self {
            Tool::None => 0,
            Tool::Arrow => 3,
            Tool::Shape => 6,
            Tool::Text => 3,
            Tool::Step => 1,
            Tool::Hide => 3,
            _ => 2,
        }
    }

    /// Its name, for the tests.
    pub fn name(self) -> &'static str {
        ["arrow", "shape", "pen", "text", "step", "hide", "focus"][self.idx()]
    }

    /// The icon and the tooltip of a variant.
    pub fn var(self, v: u8) -> (Icon, &'static str) {
        match (self, v) {
            (Tool::Arrow, 1) => (Icon::Double, "Two-way"),
            (Tool::Arrow, 2) => (Icon::Line, "Line (L)"),
            (Tool::Arrow, _) | (Tool::None, _) => (Icon::Arrow, "Arrow (A)"),
            (Tool::Shape, 1) => (Icon::Ellipse, "Ellipse (O)"),
            (Tool::Shape, 2) => (Icon::Filled, "Filled box"),
            (Tool::Shape, 3) => (Icon::Triangle, "Triangle"),
            (Tool::Shape, 4) => (Icon::Star, "Star"),
            (Tool::Shape, 5) => (Icon::Check, "Check mark"),
            (Tool::Shape, _) => (Icon::Rect, "Rectangle (R)"),
            (Tool::Pen, 1) => (Icon::Marker, "Highlighter (M)"),
            (Tool::Pen, _) => (Icon::Pen, "Pen (P)"),
            (Tool::Text, 1) => (Icon::Callout, "Callout (T): click, then type"),
            (Tool::Text, 2) => (Icon::Label, "Text label (T): click, then type"),
            (Tool::Text, _) => (Icon::Text, "Text (T): click, then type"),
            (Tool::Step, _) => (Icon::Step, "Step (N): click to place 1, 2, 3..."),
            (Tool::Hide, 1) => (Icon::Pixel, "Pixelate an area (B)"),
            (Tool::Hide, 2) => (Icon::Lasso, "Blur a shape you draw (B)"),
            (Tool::Hide, _) => (Icon::Blur, "Blur an area (B)"),
            (Tool::Focus, 1) => (Icon::Lens, "Magnifier: drag over a detail to show it larger"),
            (Tool::Focus, _) => (Icon::Spot, "Spotlight (H): dims everything else"),
        }
    }

    /// Index into `config::tool_shortcuts()` for this tool variant, if bindable.
    pub fn shortcut_slot(self, v: u8) -> Option<usize> {
        Some(match (self, v) {
            (Tool::Arrow, 0) => 0,
            (Tool::Arrow, 2) => 1,
            (Tool::Shape, 0) => 2,
            (Tool::Shape, 1) => 3,
            (Tool::Pen, 0) => 4,
            (Tool::Pen, 1) => 5,
            (Tool::Text, _) => 6,
            (Tool::Step, _) => 7,
            (Tool::Hide, _) => 8,
            (Tool::Focus, 0) => 9,
            _ => return None,
        })
    }

    /// Configured single-key shortcut label for this tool variant.
    pub fn shortcut(self, v: u8) -> Option<String> {
        let idx = self.shortcut_slot(v)?;
        let key = crate::config::tool_shortcuts()[idx];
        (key != 0).then(|| crate::config::tool_shortcut_label(key))
    }

    /// What of its row applies to what it draws: 1 the colours, 2 the size (for hiding: how
    /// strongly), 3 both.
    pub fn style(self) -> u8 {
        match self {
            Tool::None | Tool::Focus => 0,
            Tool::Hide => 2,
            _ => 3,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Btn {
    /// A drawing tool (a family; it shows the variant chosen last).
    Tool(Tool),
    /// A variant of the tool in use, in the row beside the toolbar.
    Var(u8),
    /// Captures a whole page by scrolling it.
    Scroll,
    Color(usize),
    /// The size slider.
    Slider,
    Undo,
    Copy,
    Save,
    /// Prints the selection (each system's own print window: ui/print.rs).
    Print,
    /// Finds private details in the selection and lays a blur over each (ui/private.rs).
    Private,
    /// Saves as a PDF instead of a PNG.
    Pdf,
    /// Reads the text in the selection and copies it.
    Ocr,
    /// Keeps the selection on the screen, above the windows.
    Pin,
    Record,
    Gif,
    /// Delay capture: it opens its seconds and never captures by itself. With Record and GIF
    /// it is one of the three in red, which always stand side by side in this order.
    Delay,
    /// The first of a red command's choices: it starts now (under Delay capture, the same area
    /// is taken again at once).
    Now,
    /// The command starts after this many seconds of countdown (ui/count.rs).
    Secs(u8),
    /// The first of Whole page's two choices: the page is scrolled for the user, as a plain
    /// click on Whole page does.
    Auto,
    /// The second: the user scrolls the page, and what passes is joined (ui/hand.rs).
    ByHand,
    /// Backdrop: puts the picture on a ground of its own, with rounded corners and a shadow
    /// (ui/backdrop.rs). A click puts it on with the choice used last, or takes it off again;
    /// pointed at, it opens its choices.
    Backdrop,
    /// One of Backdrop's grounds (`backdrop::NAMES`).
    Back(u8),
    /// The margin of the backdrop: each click takes the next of small, medium and large.
    BackPad,
    /// After Record's seconds: the computer's sound (0) and the microphone (1) in the recording,
    /// each turned on or off by a click (the same as the switches in Settings > Capture). They
    /// light blue, never red: they start nothing.
    Sound(u8),
    /// Opens the palette with more colours.
    Palette,
    /// On a screen too small for the whole toolbar: opens the list of the commands that have
    /// no button of their own there (`Overlay::overflow`).
    More,
    Close,
}

/// The one name of each command, wherever it is named: the toolbar's tips begin with it, the
/// round menu's middle, the list under "More", the menus, the tray panel, Settings and the
/// welcome say it as it is here (they said "Select text to copy" here and "Copy text" there,
/// "Scrolling capture" and "Whole page"). A test goes through every surface
/// (`one_name_for_each_command`).
pub mod names {
    pub const COPY: &str = "Copy";
    pub const SAVE: &str = "Save";
    pub const PRINT: &str = "Print";
    pub const UNDO: &str = "Undo";
    pub const CLOSE: &str = "Close";
    pub const PRIVATE: &str = "Hide private";
    pub const OCR: &str = "Copy text";
    pub const PIN: &str = "Pin";
    pub const SCROLL: &str = "Whole page";
    pub const RECORD: &str = "Record video";
    pub const GIF: &str = "Record GIF";
    pub const DELAY: &str = "Delay capture";
    pub const BACKDROP: &str = "Backdrop";
    pub const FULL: &str = "Full screen";
    pub const SHAPES: &str = "Shapes";
    pub const STEP: &str = "Step";
}

/// The tooltip of "Now" under Delay capture, and under Record and GIF.
pub const NOW_RETAKE: &str = "Capture now";
pub const NOW_START: &str = "Start now";

/// The least a button of the toolbar or of its row measures to press, in the screen's own
/// units, whatever the menu's size (`Overlay::cell_of`).
pub const CELL_MIN: f32 = 24.0;

impl Btn {
    /// The command's one name (`names`), for those that have a button.
    #[cfg(test)]
    pub fn name(&self) -> &'static str {
        match self {
            Btn::Copy => names::COPY,
            Btn::Save => names::SAVE,
            Btn::Print => names::PRINT,
            Btn::Undo => names::UNDO,
            Btn::Close => names::CLOSE,
            Btn::Private => names::PRIVATE,
            Btn::Ocr => names::OCR,
            Btn::Pin => names::PIN,
            Btn::Scroll => names::SCROLL,
            Btn::Record => names::RECORD,
            Btn::Gif => names::GIF,
            Btn::Delay => names::DELAY,
            Btn::Backdrop => names::BACKDROP,
            _ => "",
        }
    }

    /// The tooltip (a tool's and a variant's come from `Overlay::tip`).
    pub fn tip(&self) -> &'static str {
        match self {
            Btn::Tool(_) | Btn::Var(_) => "",
            Btn::Scroll => "Whole page: captured by scrolling (Ctrl+L)",
            Btn::Color(_) => "Colour",
            Btn::Slider => "Size (drag, or use the mouse wheel)",
            Btn::Undo => "Undo (Ctrl+Z)",
            Btn::Copy => "Copy (Ctrl+C)",
            Btn::Save => "Save (Ctrl+S)",
            Btn::Print => "Print (Ctrl+P)",
            Btn::Private => "Hide private details: e-mails, phone and card numbers, IBANs (Ctrl+H)",
            Btn::Pdf => PDF_TIP,
            Btn::Ocr => "Copy text: select it in the area (Ctrl+T)",
            Btn::Pin => "Pin: stays above the windows (Ctrl+F)",
            Btn::Record => "Record video (Ctrl+R)",
            Btn::Gif => "Record GIF (Ctrl+G)",
            Btn::Delay => "Delay capture: takes the area again after 3, 5 or 10 s (Ctrl+D)",
            Btn::Now => "Now",
            Btn::Secs(3) => "In 3 seconds",
            Btn::Secs(5) => "In 5 seconds",
            Btn::Secs(_) => "In 10 seconds",
            Btn::Auto => "Scroll automatically",
            Btn::ByHand => "Scroll by hand",
            Btn::Backdrop => "Backdrop: a background, rounded corners and a shadow (Ctrl+B)",
            Btn::Back(k) => backdrop::NAMES[(*k).min(backdrop::KINDS - 1) as usize],
            Btn::BackPad => "Margin: small, medium or large",
            Btn::Sound(0) => "Computer sound in the recording: click to turn it on or off",
            Btn::Sound(_) => "Microphone in the recording: click to turn it on or off",
            Btn::Palette => "More colours",
            Btn::More => "More commands",
            Btn::Close => "Close (Esc)",
        }
    }
}

/// The part of the picture a mark is drawn in, with `pad` around it.
fn around(m: &Mark, pad: f32) -> R {
    let (mut l, mut t, mut r, mut b) = m.bbox();
    // (a lens also marks the place it shows)
    if let Mark::Lens { sx, sy, .. } = m {
        let rad = lens_circle(l, t, r, b).2 / LENS_ZOOM;
        (l, t, r, b) = (l.min(sx - rad), t.min(sy - rad), r.max(sx + rad), b.max(sy + rad));
    }
    R { l: (l - pad).floor() as i32, t: (t - pad).floor() as i32, r: (r + pad).ceil() as i32, b: (b + pad).ceil() as i32 }
}

/// The row beside the toolbar: the variants of the tool in use, the colours and the size.
#[derive(Clone)]
pub struct Row {
    pub rect: R,
    pub items: Vec<(Btn, R)>,
    pub seps: Vec<i32>,
    pub vertical: bool,
    /// How far it has opened, 0 to 1.
    pub open: f32,
}

/// How long a mark takes to settle after it was drawn, a removed one to fade, and the menu
/// to open, in seconds.
const POP: f32 = 0.24;
const FADE: f32 = 0.16;
const MENU_IN: f32 = 0.2;
/// A menu put away with nothing taken (a click beside it, Esc, the capture cancelled) fades as
/// it stood over this, as the palette does (`colors::GONE`).
const MENU_OUT: f32 = 0.12;
/// How many removed marks fade at once (more removed within `FADE` drop the oldest's fading).
const DYING_MAX: usize = 4;
/// How long a cancelled capture takes to leave the screen (`Overlay::leave`), in seconds:
/// shorter than its coming.
pub const LEAVE: f32 = 0.28;
/// Leaving, the toolbar goes back through this much of its coming (s of it): its buttons
/// first, then the glass draws back to where it grew from.
const BAR_BACK: f32 = 0.4;

/// Draws with `f`, then lets only `alpha` of it show: what was in `r` before comes back by
/// the rest. For things that fade in or out.
fn ghost(pm: &mut PixmapMut, r: R, alpha: f32, f: impl FnOnce(&mut PixmapMut)) {
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let (l, t, rr, b) = (r.l.clamp(0, w), r.t.clamp(0, h), r.r.clamp(0, w), r.b.clamp(0, h));
    if alpha >= 0.995 || rr <= l || b <= t {
        f(pm);
        return;
    }
    let row = ((rr - l) * 4) as usize;
    let mut old = Vec::with_capacity(row * (b - t) as usize);
    for y in t..b {
        let a = ((y * w + l) * 4) as usize;
        old.extend_from_slice(&pm.data_mut()[a..a + row]);
    }
    f(pm);
    let k = (alpha.clamp(0.0, 1.0) * 256.0) as u32;
    let data = pm.data_mut();
    for (j, y) in (t..b).enumerate() {
        let a = ((y * w + l) * 4) as usize;
        for (d, o) in data[a..a + row].iter_mut().zip(&old[j * row..(j + 1) * row]) {
            *d = ((*d as u32 * k + *o as u32 * (256 - k)) >> 8) as u8;
        }
    }
}

/// The right-click menu of the overlay.
#[derive(Clone, Copy, PartialEq)]
pub enum Mi {
    Copy,
    Save,
    Print,
    Private,
    Pdf,
    Ocr,
    Pin,
    Record,
    Gif,
    Scroll,
    Full,
    Clear,
    Cancel,
    /// The edge of a freeform area (`config.cut_edge`): each pick takes the next one.
    Edge,
    /// Backdrop on, with the choice used last, or off again.
    Backdrop,
    /// Delay capture, in the list under "More" only: its seconds open at "More".
    Delay,
}

/// Whether this system reads text from the selection and pins it above the windows (both do:
/// src/win/ocr.rs and pin.rs, src/mac/ocr.rs and pin.rs).
pub const EXTRAS: bool = true;

/// Whether this system can count down to a capture or a recording (ui/count.rs): it must make
/// the screen live under the overlay, show the countdown in a window of its own that is left
/// out of what is captured, and take the area again. Where it cannot yet, Delay capture and
/// the seconds of Record and GIF are not shown at all.
pub const DELAYS: bool = cfg!(any(windows, target_os = "macos"));

/// Whether this system can take a whole page while the user scrolls it (ui/hand.rs): it must
/// keep photographing the area without scrolling it, show the small control in a window that
/// is left out of what is captured and never takes the keyboard, and see the click, Enter and
/// Esc that end it. Where it cannot yet, Whole page has no choices and scrolls by itself.
pub const BY_HAND: bool = cfg!(any(windows, target_os = "macos"));
/// Whole page scrolled for the user (Auto). Not in the Mac App Store build: scrolling for the
/// user needs Accessibility, which a sandboxed app cannot have; there Whole page is By hand
/// only, and the menu offers no Auto it cannot do.
pub const AUTO_PAGE: bool = !cfg!(feature = "appstore");

pub use backdrop::BACKDROPS;

/// Delay capture, Record and GIF: the three in red, which no ordering moves.
pub fn trio(b: Btn) -> bool {
    matches!(b, Btn::Delay | Btn::Record | Btn::Gif)
}

/// Whether a command opens choices when it is pointed at: the seconds of the three in red,
/// and how Whole page is scrolled.
pub fn chipped(b: Btn) -> bool {
    (DELAYS && trio(b)) || (BY_HAND && AUTO_PAGE && b == Btn::Scroll) || (BACKDROPS && b == Btn::Backdrop)
}

/// The choices of such a command, in their order: the first is what a plain click does (but
/// under Delay capture, which never captures by itself).
pub fn chips(cmd: Btn) -> Vec<Btn> {
    if cmd == Btn::Scroll {
        vec![Btn::Auto, Btn::ByHand]
    } else if cmd == Btn::Backdrop {
        // (every ground, then the margin)
        (0..backdrop::KINDS).map(Btn::Back).chain([Btn::BackPad]).collect()
    } else {
        let mut v: Vec<Btn> = std::iter::once(Btn::Now).chain(count::SECS.iter().map(|s| Btn::Secs(*s))).collect();
        // (Record's sound after its seconds: a GIF has none, and Delay capture takes a picture)
        if cmd == Btn::Record && crate::ui::settings::REC_SOUND {
            v.extend([Btn::Sound(0), Btn::Sound(1)]);
        }
        v
    }
}

/// Whether a sound of the recording is on (`Btn::Sound`): 0 the computer's, 1 the microphone.
pub fn sound_on(i: u8) -> bool {
    let c = crate::config::get();
    if i == 0 {
        c.rec_sound
    } else {
        c.rec_mic
    }
}

/// The least the words and icons of a choice are drawn at, of their own size at the screen's
/// scaling, however small the menu is set and whatever graduated sizes take off: what is
/// pressed has its own least size (`CELL_MIN`), and what is read needs one too.
pub const CHIP_LEAST: f32 = 0.74;

/// Whether `b` is one of those choices.
pub fn chip(b: Btn) -> bool {
    matches!(b, Btn::Now | Btn::Secs(_) | Btn::Auto | Btn::ByHand | Btn::Back(_) | Btn::BackPad | Btn::Sound(_))
}

/// How wide a choice is on the ring, in units along its arc.
pub fn chip_units(b: Btn) -> f32 {
    match b {
        Btn::Auto | Btn::ByHand => 50.0,
        Btn::Back(_) => 25.0,
        Btn::BackPad => 58.0,
        Btn::Sound(_) => 32.0,
        _ => 36.0,
    }
}

/// The face of a chip of the command `cmd`, the same on the toolbar's row and on the rings: its
/// icon, the word beside or under it (none: the icon stands alone, and the tooltip or the
/// ring's middle names it) and how large the icon is beside a word, in units. "Now" and Auto
/// are what a plain click on the command does, so they wear its own icon and no word; "By
/// hand" is a hand, and no word either.
pub fn chip_face(b: Btn, cmd: Option<Btn>) -> (Icon, String, f32) {
    match b {
        Btn::Secs(n) => (Icon::Stopwatch, format!("{n} s"), 13.0),
        Btn::Now => (
            match cmd {
                Some(Btn::Record) => Icon::Video,
                Some(Btn::Gif) => Icon::Gif,
                _ => Icon::Camera,
            },
            String::new(),
            20.0,
        ),
        // (a hand and no word, as Auto: its name shows under the pointer)
        Btn::ByHand => (Icon::Wheel, String::new(), 20.0),
        // (the margin in use, or the one that would be: `backdrop::Choice::last`)
        Btn::BackPad => (Icon::Margin, backdrop::PADS[backdrop::Choice::last().pad as usize].to_string(), 15.0),
        // (on: the speaker with its waves, the microphone; off: struck through)
        Btn::Sound(i) => (
            match (i, sound_on(i)) {
                (0, true) => Icon::Speaker,
                (0, false) => Icon::SpeakerOff,
                (_, true) => Icon::Mic,
                _ => Icon::MicOff,
            },
            String::new(),
            18.0,
        ),
        _ => (Icon::Scroll, String::new(), 20.0),
    }
}

/// Whether this system prints (see ui/print.rs): then Ctrl+P prints and a PDF is saved with
/// Shift held too.
const PRINTS: bool = crate::ui::print::PRINTS;
const PDF_TIP: &str = if PRINTS { "Save as PDF (Ctrl+Shift+P)" } else { "Save as PDF (Ctrl+P)" };

/// The keys that work while a capture is open, as (what it does, the keys): what Settings >
/// Shortcuts lists under the shortcuts that can be changed. These are fixed. (Written with
/// Ctrl; `ui::keys` turns them into the Mac's.)
pub fn capture_keys() -> Vec<(&'static str, &'static str)> {
    let mut v = vec![("Copy", "Ctrl+C"), ("Save", "Ctrl+S")];
    if PRINTS {
        v.push(("Print", "Ctrl+P"));
        v.push(("PDF", "Ctrl+Shift+P"));
    } else {
        v.push(("PDF", "Ctrl+P"));
    }
    if crate::ui::private::FINDS {
        v.push(("Hide private", "Ctrl+H"));
    }
    v.extend([(names::OCR, "Ctrl+T"), (names::PIN, "Ctrl+F"), (names::SCROLL, "Ctrl+L")]);
    if DELAYS {
        v.push((names::DELAY, "Ctrl+D"));
    }
    if BACKDROPS {
        v.push((names::BACKDROP, "Ctrl+B"));
    }
    v.extend([(names::RECORD, "Ctrl+R"), (names::GIF, "Ctrl+G"), (names::FULL, "Ctrl+A"), (names::UNDO, "Ctrl+Z"), ("Copy at once", "Ctrl+drag"), ("Freeform area", "Alt+drag")]);
    // (the colour under the pointer, while the magnifier shows it: before an area is chosen)
    v.push(COPY_COLOUR);
    v
}

/// Copy colour: what it is called and its key, wherever either is written (Settings >
/// Shortcuts lists it with the keys of a capture; the magnifier offers it).
pub const COPY_COLOUR: (&str, &str) = ("Copy colour", "C (with the magnifier)");

pub const MENU: [(Mi, &str, &str); 14] = [
    (Mi::Copy, "Copy", "Ctrl+C"),
    (Mi::Save, "Save", "Ctrl+S"),
    (Mi::Print, "Print", if PRINTS { "Ctrl+P" } else { "" }),
    (Mi::Pdf, "Save as PDF", if PRINTS { "Ctrl+Shift+P" } else { "Ctrl+P" }),
    (Mi::Private, "Hide private details", "Ctrl+H"),
    (Mi::Ocr, names::OCR, "Ctrl+T"),
    (Mi::Pin, names::PIN, "Ctrl+F"),
    (Mi::Edge, "Freeform edge", ""),
    (Mi::Scroll, names::SCROLL, "Ctrl+L"),
    (Mi::Record, names::RECORD, "Ctrl+R"),
    (Mi::Gif, names::GIF, "Ctrl+G"),
    (Mi::Full, "Select full screen", "Ctrl+A"),
    (Mi::Clear, "Clear selection", ""),
    (Mi::Cancel, "Cancel", "Esc"),
];

/// The rows of Backdrop and Delay capture in the list under "More", where their buttons have
/// no room. They have no row in the right-click menu: that stays as high as fits a small
/// screen at 200 %, and both have their buttons and their keys.
pub const MENU_MORE: [(Mi, &str, &str); 2] = [(Mi::Backdrop, names::BACKDROP, "Ctrl+B"), (Mi::Delay, names::DELAY, "Ctrl+D")];

/// The menu's row for a command of the toolbar (those that can go under "More").
fn mi_of(b: Btn) -> Option<Mi> {
    Some(match b {
        Btn::Print => Mi::Print,
        Btn::Pdf => Mi::Pdf,
        Btn::Ocr => Mi::Ocr,
        Btn::Pin => Mi::Pin,
        Btn::Backdrop => Mi::Backdrop,
        Btn::Scroll => Mi::Scroll,
        Btn::Delay => Mi::Delay,
        Btn::Record => Mi::Record,
        Btn::Gif => Mi::Gif,
        _ => return None,
    })
}

/// The icon beside a menu item.
fn mi_icon(m: Mi) -> Icon {
    match m {
        Mi::Copy => Icon::Copy,
        Mi::Save => Icon::Save,
        Mi::Print => Icon::Print,
        Mi::Private => Icon::Private,
        Mi::Pdf => Icon::Pdf,
        Mi::Ocr => Icon::Ocr,
        Mi::Pin => Icon::Pin,
        Mi::Scroll => Icon::Scroll,
        Mi::Record => Icon::Video,
        Mi::Gif => Icon::Gif,
        Mi::Full => Icon::Monitor,
        Mi::Clear => Icon::Trash,
        Mi::Cancel => Icon::Close,
        Mi::Edge => Icon::Lasso,
        Mi::Backdrop => Icon::Backdrop,
        Mi::Delay => Icon::Stopwatch,
    }
}

/// A side of the selection the toolbar can stick to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Below,
    Above,
    Left,
    Right,
}

impl Side {
    fn from_saved(n: u8) -> Option<Side> {
        [Side::Below, Side::Above, Side::Left, Side::Right].get((n as usize).wrapping_sub(1)).copied()
    }
    fn saved(self) -> u8 {
        match self {
            Side::Below => 1,
            Side::Above => 2,
            Side::Left => 3,
            Side::Right => 4,
        }
    }
}

/// How long the toolbar takes to glide to a new place, in seconds; and to turn (to fold up,
/// travel and unfold in the other direction).
const BAR_GLIDE: f32 = 0.26;
const BAR_TURN: f32 = 0.46;

/// A damped spring as an easing, for what pops into place.
fn radial_pop(x: f32) -> f32 {
    radial::pop(x)
}

/// Arrives a little past its place and settles back (`over` says how far past).
fn settle(x: f32, over: f32) -> f32 {
    let x = x.clamp(0.0, 1.0) - 1.0;
    1.0 + (over + 1.0) * x * x * x + over * x * x
}

#[derive(Clone)]
pub struct Bar {
    pub rect: R,
    pub items: Vec<(Btn, R)>,
    /// Where the separators are, along the bar.
    pub seps: Vec<i32>,
    /// The bar stands upright beside the selection.
    pub vertical: bool,
    /// How large each item is drawn, 0 to 1 and a little over (while the bar turns, its items
    /// shrink away and pop back in one after the other); empty: all at their size.
    pub grow: Vec<f32>,
}

pub enum Drag {
    None,
    New { ax: i32, ay: i32 },
    Move { mx: i32, my: i32, orig: R },
    Resize { mask: u8, orig: R },
    /// A freeform area is being drawn around what is wanted (`Overlay::lasso`).
    Lasso,
    /// The line of a freeform area is pulled where it was taken hold of (`at`, a point of
    /// `orig`, the outline as it was, in pixels): the points near it follow, less the farther
    /// along the line they are.
    Reshape { mx: i32, my: i32, at: usize, orig: Vec<(f32, f32)> },
    Arrow,
    Blur { ax: i32, ay: i32 },
    /// The size slider is being dragged.
    Slider,
    /// A placed mark is being moved.
    Mark { idx: usize, mx: i32, my: i32 },
    /// A line is being drawn by hand.
    Pen,
    /// One handle of a placed mark is being dragged (an arrow's end, a rectangle's corner).
    Handle { idx: usize, which: usize },
    /// The toolbar is being dragged; (dx, dy) is where the mouse holds it.
    Bar { dx: i32, dy: i32 },
}

/// A press of the left button made while the overlay was not there yet. Opened from the
/// right-click menu of the desktop or a folder, Skyshot first waits for that menu to be off
/// the screen; whoever starts dragging in that time is heard by a window that only listens,
/// and the overlay then begins with this: where the button went down, where the mouse is now,
/// and whether the button is still held. Points in the overlay's pixels.
#[cfg_attr(not(windows), allow(dead_code))] // (only Windows opens the overlay from a menu)
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Carried {
    pub down: (i32, i32),
    pub now: (i32, i32),
    pub held: bool,
    /// Shift, Ctrl and Alt as they were when the button went down.
    pub shift: bool,
    pub cmd: bool,
    pub alt: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Carried {
    /// The button went down at a point.
    pub fn press(x: i32, y: i32, shift: bool, cmd: bool, alt: bool) -> Carried {
        Carried { down: (x, y), now: (x, y), held: true, shift, cmd, alt }
    }

    /// The mouse moved. After the button was let go nothing more is taken in: one click or
    /// one drag is carried over, and what follows it waits for the overlay.
    pub fn moved(&mut self, x: i32, y: i32) {
        if self.held {
            self.now = (x, y);
        }
    }

    /// The button was let go.
    pub fn up(&mut self, x: i32, y: i32) {
        self.moved(x, y);
        self.held = false;
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    None,
    Close,
    Copy,
    Save,
    /// Save as a PDF.
    SavePdf,
    /// Print the selection, with its marks: the system closes the overlay and opens its print
    /// window (ui/print.rs) on the picture.
    Print,
    /// Hide the private details in the selection: the system reads its text (as for `Ocr`)
    /// and gives the words to `hide_private`.
    Private,
    /// Read the text in the selection: the system reads it (without the marks) and gives the
    /// words to `set_words`; then some of them are picked with the mouse.
    Ocr,
    /// The picked text is to be copied (`Overlay::picked`): the system copies it and closes
    /// the overlay.
    TextPicked,
    /// The colour under the pointer is to be copied, as #RRGGBB (`Overlay::picked`): the
    /// system copies it as text and closes the overlay.
    CopyColor,
    /// Keep the selection (with its marks) on the screen, above the windows.
    Pin,
    Record,
    Gif,
    Scroll,
    /// Whole page, scrolled by the user ("By hand"): the system photographs the area while
    /// they scroll, until a click or Enter (ui/hand.rs).
    ScrollHand,
    /// A countdown was asked for (`Overlay::count_ask`); once `gate` lets it through it has
    /// begun, and the system makes the screen live and shows it (ui/count.rs).
    Count,
    /// "Now" under Delay capture: the system takes the screen again at once and gives the new
    /// picture to `Overlay::retake_with`; the area and the marks stay, and the capture then
    /// finishes by itself, as at zero of a countdown (saved, copied, the overlay goes).
    Retake,
}

/// The next overlay is opened to copy text ("Copy text" in the panel, or its shortcut): the
/// system sets this, opens its overlay as for a capture, and clears it again.
pub static TEXT_NEXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The next overlay is opened for a freeform area ("Freeform area" in the panel, or its
/// shortcut): every new area is drawn around what is wanted, as with Alt (Option) held.
pub static FREE_NEXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What the next overlay does once its area is chosen, for the tasks of the Windows Jump list
/// ("Record GIF", "Whole page"): `AFTER_GIF` or `AFTER_PAGE`, 0 for nothing. The system sets
/// this, opens its overlay as for a capture, and clears it again.
pub static AFTER_NEXT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// `AFTER_NEXT`: a GIF is recorded of the area (the overlay is opened as for video).
pub const AFTER_GIF: u8 = 1;
/// `AFTER_NEXT`: the area is taken as a whole page, by scrolling.
pub const AFTER_PAGE: u8 = 2;

/// Points of a freeform outline closer than this (in pixels) to the one before are left out.
const LASSO_STEP: f32 = 1.5;
/// How near (in units) the pointer has to be to the line of a freeform area to pull it.
const LINE_GRIP: f32 = 7.0;
/// How far along the line (in units) a pull reaches: the points about this far from where it
/// was taken move half as much.
const PULL_REACH: f32 = 70.0;

/// The outline with a point at least every `step` pixels: a long straight piece gets points
/// along it.
fn dense(pts: &[(f32, f32)], step: f32) -> Vec<(f32, f32)> {
    let mut out = Vec::with_capacity(pts.len());
    for (i, &p) in pts.iter().enumerate() {
        out.push(p);
        if let Some(&q) = pts.get(i + 1) {
            let n = ((q.0 - p.0).hypot(q.1 - p.1) / step).floor() as usize;
            for k in 1..n {
                let t = k as f32 / n as f32;
                out.push((p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t));
            }
        }
    }
    out
}

/// The line `pts` with its points evenly `step` pixels apart along it (the first and the
/// last kept): a hand moves unevenly, and the pointer's whole pixels make steps.
fn even(pts: &[(f32, f32)], step: f32) -> Vec<(f32, f32)> {
    let Some(&first) = pts.first() else { return Vec::new() };
    let mut out = vec![first];
    let mut left = step;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        let mut at = 0.0;
        while len - at >= left {
            at += left;
            let t = at / len;
            out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            left = step;
        }
        left -= len - at;
    }
    let last = pts[pts.len() - 1];
    if out.len() == 1 || out.last().map(|l| (l.0 - last.0).hypot(l.1 - last.1) > step * 0.3).unwrap_or(true) {
        out.push(last);
    } else if let Some(l) = out.last_mut() {
        *l = last;
    }
    out
}

/// How many times a freeform line is made calm (each time every point moves towards its
/// neighbours, which lie `LASSO_EVEN` units apart).
const LASSO_CALM: usize = 12;
/// How far apart (in units) the points of a freeform line are put before it is made calm.
const LASSO_EVEN: f32 = 2.0;

/// A line drawn by hand made calm: the ends stay where they are (`closed`: it goes round, and
/// where it began and ended is calmed as any other point).
fn calm(pts: &mut [(f32, f32)], closed: bool) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let mut next = pts.to_vec();
    for _ in 0..LASSO_CALM {
        for i in 0..n {
            let (a, b) = if closed {
                ((i + n - 1) % n, (i + 1) % n)
            } else if i == 0 || i == n - 1 {
                continue;
            } else {
                (i - 1, i + 1)
            };
            next[i] = ((pts[a].0 + 2.0 * pts[i].0 + pts[b].0) / 4.0, (pts[a].1 + 2.0 * pts[i].1 + pts[b].1) / 4.0);
        }
        pts.copy_from_slice(&next);
    }
}

/// The line drawn by hand, calm: evenly spaced and smoothed between its corners (where a
/// straight piece drawn with Shift begins and ends), which stay put. With no corner in it, it
/// goes round smoothly where it began and ended.
pub fn calm_line(pts: &[(f32, f32)], corners: &[usize], step: f32, closed: bool) -> Vec<(f32, f32)> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let mut cs: Vec<usize> = corners.iter().map(|&c| c.min(n - 1)).filter(|&c| c > 0 && c < n - 1).collect();
    cs.sort_unstable();
    cs.dedup();
    if cs.is_empty() {
        let mut out = even(pts, step);
        // (closed: the way back to the start is part of the line, so it is evened too)
        if closed && out.len() > 2 {
            let back = even(&[out[out.len() - 1], out[0]], step);
            out.extend_from_slice(&back[1..back.len() - 1]);
        }
        calm(&mut out, closed);
        return out;
    }
    let mut ends = vec![0];
    ends.extend(cs);
    ends.push(n - 1);
    let mut out: Vec<(f32, f32)> = Vec::new();
    for w in ends.windows(2) {
        let mut piece = even(&pts[w[0]..=w[1]], step);
        calm(&mut piece, false);
        let skip = usize::from(!out.is_empty());
        out.extend_from_slice(&piece[skip..]);
    }
    out
}

/// The point of the closed outline `pts` nearest to (x, y), and how far it is.
fn nearest_on(pts: &[(f32, f32)], x: f32, y: f32) -> Option<(usize, f32)> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let mut best: Option<(usize, f32)> = None;
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 { (((x - a.0) * dx + (y - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
        let d = (a.0 + t * dx - x).hypot(a.1 + t * dy - y);
        if best.map(|(_, bd)| d < bd).unwrap_or(true) {
            best = Some((if t < 0.5 { i } else { (i + 1) % n }, d));
        }
    }
    best
}

/// The outline `orig` pulled by (dx, dy) where it was taken hold of (point `at`): every point
/// moves by as much as a bell curve of its distance along the line from there gives (`reach`
/// pixels: half as much), so the line bends smoothly and stays one line.
pub fn pulled(orig: &[(f32, f32)], at: usize, dx: f32, dy: f32, reach: f32) -> Vec<(f32, f32)> {
    let n = orig.len();
    // (the distance along the line from `at`, both ways round, the shorter one)
    let mut along = vec![0f32; n];
    let mut total = 0.0;
    for k in 1..=n {
        let (a, b) = (orig[(at + k - 1) % n], orig[(at + k) % n]);
        total += (b.0 - a.0).hypot(b.1 - a.1);
        if k < n {
            along[(at + k) % n] = total;
        }
    }
    let k = std::f32::consts::LN_2 / (reach * reach).max(1.0);
    orig.iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            let d = along[i].min(total - along[i]);
            let w = (-k * d * d).exp();
            (x + w * dx, y + w * dy)
        })
        .collect()
}

/// How near to the spot the overlay was opened from a click counts as the same spot, in units.
const SAME_SPOT: f32 = 8.0;

pub struct Overlay {
    pub shot: Shot,
    pub scale: f32,
    /// Opened to copy text: there is no toolbar, and as soon as an area is chosen (or moved,
    /// or resized) the text in it is read (`Action::Ocr`).
    pub text: bool,
    /// Opened by a click on Skyshot's icon (in the tray, or the menu bar): where that click was,
    /// in the overlay's coordinates. A plain click on the same spot again, before anything was
    /// done, closes the overlay: the first click was a mistake.
    pub opened_at: Option<(i32, i32)>,
    /// The words read in the selection, and where the selection's picture began when they
    /// were read. While they are there, there is no toolbar and no ring: the mouse picks words
    /// inside the selection, a drag from one word to another takes everything between them,
    /// as in a document, and letting go copies them at once (`Action::TextPicked`). A plain
    /// click, or a drag over no word, does nothing. Enter (or Ctrl+C) copies all of them,
    /// Esc closes.
    pub words: Option<(crate::ui::words::Words, (i32, i32))>,
    /// The words picked: where the pick began and where it reaches (in either order).
    pub pick: Option<(usize, usize)>,
    /// While the mouse is down on the words: where it went down, and whether it has left
    /// that spot since.
    pick_from: Option<(i32, i32, bool)>,
    /// The text that was picked.
    pub picked: String,
    /// Opened to record: the Record button is the main one and Enter starts recording.
    pub video: bool,
    pub sel: Option<R>,
    /// A freeform area: its outline, each point as a part (0 to 1) of the selection's width
    /// and height. `sel` is the rectangle around it, so moving, resizing and nudging the
    /// selection take the outline along. None: the selection is the whole rectangle.
    pub shape: Option<Vec<(f32, f32)>>,
    /// Opened for a freeform area (`FREE_NEXT`): every new area is drawn by hand.
    pub free: bool,
    /// What happens once the area is chosen (`AFTER_NEXT`): 0, `AFTER_GIF` or `AFTER_PAGE`.
    pub after: u8,
    /// Alt is held (Option on a Mac): a new area is drawn by hand. Each system's window sets
    /// this before it passes a press of the left button on.
    pub alt: bool,
    /// The outline being drawn by hand, in the overlay's pixels.
    pub lasso: Vec<(f32, f32)>,
    /// The corners of the outline being drawn: where Shift went down (the line from there
    /// runs straight to the pointer while it is held) and where a straight piece ended. They
    /// stay sharp when the rest is smoothed.
    lasso_corners: Vec<usize>,
    /// Shift is held while drawing: the straight piece begins at this point of `lasso`.
    lasso_anchor: Option<usize>,
    pub drag: Drag,
    pub marks: Vec<Mark>,
    pub cur: Option<Arrow>,
    pub cur_blur: Option<R>,
    /// The drawing tool in use; with none, dragging inside the selection moves it.
    pub tool: Tool,
    /// Text being typed with the text tool: where it starts, and what was typed so far.
    pub typing: Option<(i32, i32, String)>,
    /// The text mark being edited (opened again with the text tool): where it was among the
    /// marks, and the mark as it was. Esc puts it back; committing puts the new text there.
    pub editing: Option<(usize, Mark)>,
    /// The windows that were on screen, front to back: one click selects the one under the mouse.
    pub wins: Vec<R>,
    /// The screens, in the shot's coordinates.
    pub monitors: Vec<R>,
    pub color: u32,
    pub width: f32,
    pub mouse: (i32, i32),
    /// Top-left corner of the right-click menu while it is open.
    pub menu: Option<(i32, i32)>,
    /// What the last redraw covered and showed (see `refresh`).
    pub prev_ext: Option<R>,
    pub prev_key: (Option<R>, Option<Btn>, Option<usize>),
    /// The placed mark that is selected: it shows handles, and colour and size apply to it.
    pub selected: Option<usize>,
    /// What a click asked for; it happens when the button is let go (see WM_LBUTTONUP).
    pub pending: Action,
    /// Scrolling capture or a recording was asked for while marks are placed, which it does
    /// not keep: that button now says so, and asked for again it goes on.
    pub warned: Option<Btn>,
    /// Where `hide_private` laid its blurs: while any of them is there, the same button shows
    /// the details again (it takes those blurs away) and wears an open eye.
    pub privates: Vec<(f32, f32, f32, f32)>,
    /// The mark as it was when a move of it began.
    pub drag_orig: Option<Mark>,
    /// The palette with more colours is open (ui/colors.rs).
    pub palette: bool,
    /// "Custom" is open in it: the ring of hues stands where the dots were.
    pub pal_custom: bool,
    /// The hue (degrees) and the saturation (0 to 1) the ring and its five tones show.
    pub pal_hue: f32,
    pub pal_sat: f32,
    /// What the arrow keys have reached in the palette.
    pub pal_focus: Option<PalHit>,
    /// The ring's handle or the saturation's knob is held by the mouse.
    pub pal_drag: Option<PalHit>,
    /// "Pick from screen": the pointer is an eyedropper, and the next click on the picture
    /// takes the colour of the captured pixel under it.
    pub dropper: bool,
    /// The custom colours used lately, the newest first (`config.recent_colors`).
    pub recent: Vec<u32>,
    /// The variant each tool draws (by `Tool::idx`): the one chosen last, kept for the next
    /// capture too (`config.vars`).
    pub vars: [u8; 7],
    /// Shift is held: a drag keeps straight (an arrow to every 45 degrees, a box square).
    /// Each system's window sets this before it passes the mouse on.
    pub shift: bool,
    /// Ctrl is held (Cmd on a Mac): an area dragged with it is copied as soon as the button is
    /// let go, as one dragged with the middle button is. Each system's window sets this
    /// before it passes a press of the left button on.
    pub cmd: bool,
    /// An area is being dragged to be copied at once (with the middle button, or with `cmd`
    /// held): the selection as it was before, which a press that drags nothing puts back,
    /// and whether the middle button began it. Until that button is let go, the other one
    /// is not heard.
    quick: Option<(Option<R>, bool)>,
    /// The freeform outline of the selection a quick area replaced, put back with it.
    quick_shape: Option<Vec<(f32, f32)>>,
    /// What the text being typed becomes: 0 plain text, 1 a callout (the point is its tail's
    /// tip), 2 text on a plate.
    pub text_kind: u8,
    /// The text tool was pressed on a text: a plain click opens it for typing again (when
    /// the button is let go where it went down); a drag moves it.
    edit_click: Option<(usize, i32, i32)>,
    /// The line being drawn by hand.
    pub cur_pen: Option<Vec<(f32, f32)>>,
    /// The row beside the toolbar: what it shows (a tool's variants; with `Tool::None` only
    /// the colours and the size, for a selected mark), whether with colours and size, how
    /// far it is open, and how long it is.
    row_shown: Tool,
    row_style: u8,
    row_open: Glide,
    row_len: Glide,
    /// The tile behind the tool in use: where it is along the toolbar, and how much it shows.
    pill: Glide,
    pill_on: Glide,
    /// The marks as they were before each change (a mark drawn, moved, reshaped, restyled,
    /// edited, deleted): undo goes back through these, one change at a time.
    history: Vec<Vec<Mark>>,
    /// The mark that was just drawn (it settles into its form), and those that were just
    /// removed (each fades its whole way, also when another goes right after it: at most
    /// `DYING_MAX`, the oldest dropped first).
    born: Option<(usize, std::time::Instant)>,
    dying: Vec<(Mark, std::time::Instant)>,
    /// Since when the right-click menu is open, and the highlight that follows the mouse
    /// down its rows.
    menu_since: Option<std::time::Instant>,
    /// The menu put away with nothing taken, fading as it stood (`MENU_OUT`): since when,
    /// where it stood, whether it was the list under "More", and its columns.
    menu_gone: Option<(std::time::Instant, (i32, i32), bool, i32)>,
    menu_hl: Glide,
    menu_hl_on: Glide,
    /// The open menu is the list under the toolbar's "More" (only the commands that have no
    /// button on a small screen), not the right-click menu.
    menu_more: bool,
    /// The row of the open menu the arrow keys have reached.
    menu_focus: Option<usize>,
    /// In how many columns the open menu's rows stand: one; the list under "More" in two where
    /// one is too high to lie clear of the toolbar on that small screen.
    menu_cols: i32,
    /// The marks as they were when a move of the frame began.
    pub move_marks: Vec<Mark>,
    /// Where the toolbar was dragged to by hand (its top-left corner, and whether it stood
    /// upright); None is its own place.
    /// Every capture starts with None.
    pub bar_pos: Option<(i32, i32, bool)>,
    /// The side of the selection the toolbar sticks to (put there by hand, now or at an earlier
    /// capture: `config.bar_side`); None is its own choice. It stays with the selection when
    /// that moves.
    pub bar_side: Option<Side>,
    /// While the toolbar glides to a new place: how it stood, since when, and how long the way
    /// takes in seconds.
    pub bar_from: Option<(Bar, std::time::Instant, f32)>,
    /// The window gives frames while something glides (`animating`, `tick`); without, the
    /// toolbar is at its new place at once. Each system's window sets this.
    pub animate: bool,
    /// What needs painting (see `refresh`).
    pub inval: Option<R>,
    /// The round menu chosen in Settings (None: the toolbar), and the ring while it is open.
    pub ring_kind: Option<radial::Kind>,
    pub ring: Option<radial::Ring>,
    /// The ring stepped aside for a move or a resize of the selection: it opens again where the
    /// button is let go.
    ring_back: bool,
    /// How the round menu and the toolbar look (Settings > Appearance and Menu), as they were when this
    /// capture opened.
    pub look: radial::Look,
    /// The toolbar came into being: since when, and from where along it (it grows out from the
    /// point nearest the pointer); whether it was there at the last look.
    bar_born: Option<(std::time::Instant, f32)>,
    bar_was: bool,
    /// The highlight under the button the pointer is on: where along the bar, how much it shows,
    /// and whether it is red (recording, Close).
    hov_at: Glide,
    hov_on: Glide,
    hov_red: bool,
    /// How far the toolbar was moved along itself so that the favourite is under the pointer.
    bar_shift: i32,
    /// The same glowing tile under the button pointed at in the row beside the toolbar.
    row_hov_at: Glide,
    row_hov_on: Glide,
    /// Since when the palette is open (it fades and grows in), and whether it was at the last look.
    palette_since: Option<std::time::Instant>,
    palette_was: bool,
    /// How far the palette has changed from the dots (0) to the ring of hues (1).
    pal_view: Glide,
    /// The glowing tile under what is pointed at in the palette: its middle, how much it
    /// shows, what it is under, and its size and rounding.
    pal_hov_x: Glide,
    pal_hov_y: Glide,
    pal_hov_on: Glide,
    pal_hov: Option<PalHit>,
    pal_hov_box: (f32, f32, f32),
    /// The palette as it stood at the last look, and the one that is fading away since it closed.
    pal_last: Option<Pal>,
    pal_gone: Option<(std::time::Instant, Pal)>,
    /// The commands used in this capture: counted into the settings once, when it closes.
    uses: Vec<Btn>,
    /// A tool on the toolbar the pointer rests on, and since when; and the tool whose row shows
    /// after it rested there (its variants, colours and size, before it is in use), as the ring
    /// opens a tool's options.
    bar_dwell: Option<(Tool, std::time::Instant)>,
    pub row_peek: Option<Tool>,
    /// A tool just clicked (on, or off again): its row does not open by resting on it until the
    /// pointer has left it.
    peek_blocked: Option<Tool>,
    /// The blurred picture behind the toolbar's glass, worked out once while the toolbar and
    /// what is under it stay as they are (by a key of its place, the marks, the selection, the
    /// theme and the scale), as the ring keeps its own: worked out anew for every move of the
    /// pointer it was most of a frame at the larger sizes.
    bar_under: std::cell::RefCell<Option<(u64, Option<std::rc::Rc<tiny_skia::Pixmap>>)>>,
    /// Where the round menu was when a click in its middle hid it for the first time ever: the
    /// hint that a right-click brings it back stands there until the next click or key.
    pub ring_hint: Option<(i32, i32)>,
    /// The toolbar's scale as last worked out (`ui`), by a key of what it depends on.
    ui_kept: std::cell::Cell<Option<(u64, f32, bool)>>,
    /// Where the round menu was last opened (the pointer, then): its screen is the one the
    /// ring's size is fitted to (`ring_monitor`), not the selection's, which can be another.
    pub(super) ring_at: Option<(i32, i32)>,
    /// The red command of the toolbar whose seconds show in the row (now, 3 s, 5 s, 10 s),
    /// after the pointer rested on it; the one it rests on, and since when; and whether a
    /// click on Delay capture (or its key) opened them, so that they stay.
    pub row_cmd: Option<Btn>,
    cmd_dwell: Option<(Btn, std::time::Instant)>,
    cmd_sticky: bool,
    /// The choice of the open row the keys have reached (Left and Right go through them), and
    /// where the pointer was then: it takes over again once it moves.
    pub chip_focus: Option<usize>,
    chip_origin: (i32, i32),
    /// Which of the row's seconds is lit, and since when: a glow breathes round it, as on the
    /// rings (`radial::beat_glow`).
    row_beat: std::cell::Cell<Option<(usize, std::time::Instant)>>,
    /// The countdown asked for by a seconds chip (the command and the seconds), until `gate`
    /// has let it through; and the countdown while it runs (ui/count.rs).
    pub count_ask: Option<(Btn, u8)>,
    /// A picture captured earlier that is marked up again, laid over the screen (laid.rs).
    pub laid: Option<laid::Laid>,
    /// An overlay that is only looked at (`preview`) with "Most used first": the order its
    /// commands stand in, made up, since the real one reads and writes the settings.
    pub rank_made_up: Option<Vec<String>>,
    pub count: Option<count::Count>,
    /// The backdrop the picture goes out on (ui/backdrop.rs); None: as it is. Every capture
    /// starts without one.
    pub backdrop: Option<backdrop::Choice>,
    /// The backdrop as the overlay shows it, kept while nothing about it changes.
    back_kept: std::cell::RefCell<Option<std::rc::Rc<backdrop::Kept>>>,
    /// The window that was picked by a click on it while it was lit: while the selection is
    /// still that, the capture is a window's (`win_shadow`).
    pub win_pick: Option<R>,
    /// How round the corners of each window in `wins` are, in pixels (the system's window
    /// says: none for a window that fills its screen, or on a system with square windows).
    pub win_round: Vec<(R, f32)>,
    /// The capture was cancelled and is leaving the screen (`leave`): since when, and the
    /// point along the toolbar it draws back to.
    leaving: Option<(std::time::Instant, f32)>,
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // (the pictures kept for the ring's arcs while it was open)
        crate::glass::forget_covers();
        radial::used_all(&self.uses);
    }
}

/// The selection cursor: a white cross with a dark outline, clear on any background.
/// A square picture with an odd side; the hot spot is its middle.
pub fn cross_pixmap(scale: f32) -> Option<tiny_skia::Pixmap> {
    let n = ((33.0 * scale) as i32) | 1;
    let c = n as f32 / 2.0;
    let mut pix = tiny_skia::Pixmap::new(n as u32, n as u32)?;
    {
        let mut pm = pix.as_mut();
        let (gap, end) = (4.5 * scale, c - 1.5 * scale);
        let mut pb = tiny_skia::PathBuilder::new();
        for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            pb.move_to(c + dx * gap, c + dy * gap);
            pb.line_to(c + dx * end, c + dy * end);
        }
        if let Some(p) = pb.finish() {
            let mut st = tiny_skia::Stroke { width: 2.0 * scale + 2.0, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
            pm.stroke_path(&p, &paint(0x000000, 190), &st, tiny_skia::Transform::identity(), None);
            st.width = 2.0 * scale;
            pm.stroke_path(&p, &paint(0xffffff, 255), &st, tiny_skia::Transform::identity(), None);
        }
        fill_circle(&mut pm, c, c, 1.4 * scale + 1.0, 0x000000, 190);
        fill_circle(&mut pm, c, c, 1.4 * scale, 0xffffff, 255);
    }
    Some(pix)
}

/// The mouse pointer the overlay asks for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cursor {
    Arrow,
    Hand,
    Cross,
    Move,
    IBeam,
    SizeWE,
    SizeNS,
    SizeNWSE,
    SizeNESW,
    /// The eyedropper of "Pick from screen" (`colors::dropper_pixmap`).
    Dropper,
}

/// A key press, as far as the overlay cares.
#[derive(Clone, Copy, PartialEq)]
pub enum Key {
    Esc,
    Enter,
    Left,
    Right,
    Up,
    Down,
    Delete,
    Space,
    /// A letter key, in upper case (for the shortcuts with Ctrl, or Cmd on a Mac).
    Letter(u8),
    Other,
}

enum ToolShortcut {
    Select(Tool, Option<u8>),
    Dropper,
    Deselect,
}

fn tool_shortcut(k: Key) -> Option<ToolShortcut> {
    let ch = match k {
        Key::Letter(b) => b.to_ascii_uppercase(),
        Key::Space => b' ',
        _ => return None,
    };
    let idx = crate::config::tool_shortcuts().iter().position(|&b| b == ch)?;
    Some(match idx {
        0 => ToolShortcut::Select(Tool::Arrow, Some(0)),
        1 => ToolShortcut::Select(Tool::Arrow, Some(2)),
        2 => ToolShortcut::Select(Tool::Shape, Some(0)),
        3 => ToolShortcut::Select(Tool::Shape, Some(1)),
        4 => ToolShortcut::Select(Tool::Pen, Some(0)),
        5 => ToolShortcut::Select(Tool::Pen, Some(1)),
        6 => ToolShortcut::Select(Tool::Text, None),
        7 => ToolShortcut::Select(Tool::Step, Some(0)),
        8 => ToolShortcut::Select(Tool::Hide, None),
        9 => ToolShortcut::Select(Tool::Focus, Some(0)),
        10 => ToolShortcut::Dropper,
        11 | 12 => ToolShortcut::Deselect,
        _ => return None,
    })
}

fn format_tool_tip(tool: Tool, v: u8, base: &str) -> String {
    let Some(slot) = tool.shortcut_slot(v) else { return base.into() };
    let def = format!(" ({})", crate::config::tool_shortcut_label(crate::config::DEFAULT_TOOL_SHORTCUTS[slot]));
    let repl = match tool.shortcut(v) {
        Some(k) => format!(" ({k})"),
        None => String::new(),
    };
    base.replacen(&def, &repl, 1)
}


/// Whether (x, y) lies on the way from `a` to `b`: inside the smallest shape without dents
/// that holds both (every box part of the way from the one to the other, laid together).
fn between(a: R, b: R, x: i32, y: i32) -> bool {
    // (each side of the box `t` of the way along is a straight line in `t`, so each asks for
    // a stretch of `t`; the point is inside when one `t` pleases all four)
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    // v0 + (v1 - v0) * t <= p
    let mut at_most = |v0: i32, v1: i32, p: i32| {
        let (c, k) = ((p - v0) as f32, (v1 - v0) as f32);
        if k > 0.0 {
            hi = hi.min(c / k);
        } else if k < 0.0 {
            lo = lo.max(c / k);
        } else if c < 0.0 {
            hi = -1.0;
        }
    };
    at_most(a.l, b.l, x);
    at_most(-a.r, -b.r, -x);
    at_most(a.t, b.t, y);
    at_most(-a.b, -b.b, -y);
    lo <= hi
}

impl Overlay {
    /// A new overlay over `shot`. `monitors` are the screens in the shot's own coordinates,
    /// `wins` the windows on them, front to back.
    pub fn new(shot: Shot, scale: f32, video: bool, sel: Option<R>, wins: Vec<R>, monitors: Vec<R>, color: u32, width: f32) -> Overlay {
        let mut o = Overlay::bare(shot, scale, video, sel, wins, monitors, color, width);
        // (opened with an area already chosen: the round menu is there in its middle)
        if let Some(s) = o.sel {
            o.open_ring((s.l + s.r) / 2, (s.t + s.b) / 2);
        }
        o
    }

    /// An overlay that is only looked at: the welcome draws its small pictures of the toolbar
    /// and the rings with it, so that they are the program's own drawing and never fall behind
    /// it. Over the made-up screen `shot`, with `sel` chosen and the pointer at `at`; `menu` as
    /// `config.capture_menu`. It writes nothing to the settings and takes nothing that waits
    /// for the next real capture.
    ///
    /// "Favourite under the pointer" needs a favourite, and nothing has been used yet on a
    /// first start: with `look.fav` Copy stands for it.
    pub fn preview(shot: Shot, scale: f32, sel: R, at: (i32, i32), menu: u8, look: radial::Look, animate: bool) -> Overlay {
        use std::sync::atomic::Ordering::SeqCst;
        // ("Copy text" or "Freeform area" may be waiting for the capture that opens next)
        let (text, free, after) = (TEXT_NEXT.load(SeqCst), FREE_NEXT.load(SeqCst), AFTER_NEXT.load(SeqCst));
        // (a ring is moved in from the edges of its screen with room for what may open on it;
        // the small picture is a piece of a screen, not a whole one, so the ring stays where it
        // is put. The toolbar keeps to the picture, as it keeps to a screen.)
        let far = if menu == 0 { 0 } else { (400.0 * scale) as i32 };
        let screen = R { l: -far, t: -far, r: shot.w + far, b: shot.h + far };
        let mut o = Overlay::bare(shot, scale, false, Some(sel), Vec::new(), vec![screen], COLORS[0], 5.0);
        TEXT_NEXT.store(text, SeqCst);
        FREE_NEXT.store(free, SeqCst);
        AFTER_NEXT.store(after, SeqCst);
        (o.text, o.free, o.after) = (false, false, 0);
        o.bar_side = None;
        o.ring_kind = match menu {
            1 => Some(radial::Kind::One),
            2 => Some(radial::Kind::Two),
            _ => None,
        };
        // (the real favourite and "Most used first" read the counts, and may write them: a
        // made-up order stands for "Most used first", as Copy does for the favourite)
        o.look = radial::Look { fav: false, order: false, ..look };
        o.rank_made_up = look.order.then(|| ["save", "pin", "copy", "page"].iter().map(|n| n.to_string()).collect());
        o.animate = animate;
        o.mouse = at;
        if o.ring_kind.is_some() {
            o.open_ring(at.0, at.1);
            if look.fav {
                o.ring_fav_made_up(Btn::Copy);
            }
        } else if look.fav {
            // (as `sync` moves it for the real favourite)
            let copy = o.layout_target().and_then(|bar| bar.items.iter().find(|(b, _)| *b == Btn::Copy).map(|(_, r)| (r.l + r.r) / 2));
            if let Some(x) = copy {
                o.bar_shift = at.0 - x;
            }
        }
        o.refresh();
        o
    }

    /// Where the middle of command `b` is, on the toolbar or on the ring (the made-up pointer
    /// of the welcome's pictures goes there).
    pub fn preview_spot(&self, b: Btn) -> Option<(i32, i32)> {
        if let Some(r) = &self.ring {
            let (i, mid) = (r.acts.iter().position(|a| *a == b)?, r.act_mid());
            let a = r.act_angle(i).to_radians();
            // (at the menu's own size: a ring that is drawn larger or smaller has its commands further out or in)
            return Some((r.cx + (a.cos() * mid * self.ui()).round() as i32, r.cy + (a.sin() * mid * self.ui()).round() as i32));
        }
        self.layout_target().and_then(|bar| bar.items.iter().find(|(x, _)| *x == b).map(|(_, r)| ((r.l + r.r) / 2, (r.t + r.b) / 2)))
    }

    /// What an overlay opened for one thing does at once when its area is chosen (or on Enter):
    /// record (opened for video), a GIF or a whole page (`after`). None for a plain capture.
    fn chosen_action(&self) -> Option<Action> {
        match self.after {
            AFTER_GIF => Some(Action::Gif),
            AFTER_PAGE => Some(Action::Scroll),
            _ if self.video => Some(Action::Record),
            _ => None,
        }
    }

    fn bare(shot: Shot, scale: f32, video: bool, sel: Option<R>, wins: Vec<R>, monitors: Vec<R>, color: u32, width: f32) -> Overlay {
        Overlay {
            shot,
            scale,
            text: !video && TEXT_NEXT.swap(false, std::sync::atomic::Ordering::SeqCst),
            opened_at: None,
            words: None,
            pick: None,
            pick_from: None,
            picked: String::new(),
            video,
            sel,
            shape: None,
            free: !video && FREE_NEXT.swap(false, std::sync::atomic::Ordering::SeqCst),
            after: AFTER_NEXT.swap(0, std::sync::atomic::Ordering::SeqCst),
            alt: false,
            lasso: Vec::new(),
            lasso_corners: Vec::new(),
            lasso_anchor: None,
            drag: Drag::None,
            marks: Vec::new(),
            cur: None,
            cur_blur: None,
            wins,
            monitors,
            // No tool is on at the start: the first drag inside the selection moves it.
            tool: Tool::None,
            typing: None,
            editing: None,
            color,
            width,
            mouse: (-1, -1),
            menu: None,
            prev_ext: None,
            prev_key: (None, None, None),
            selected: None,
            pending: Action::None,
            warned: None,
            privates: Vec::new(),
            drag_orig: None,
            palette: false,
            pal_custom: false,
            pal_hue: 212.0,
            pal_sat: 0.9,
            pal_focus: None,
            pal_drag: None,
            dropper: false,
            recent: {
                let mut v: Vec<u32> = Vec::new();
                for c in crate::config::get().recent_colors.iter().rev() {
                    crate::config::recent_color(&mut v, *c);
                }
                v
            },
            vars: {
                let mut v = crate::config::get().vars;
                for t in Tool::ALL {
                    v[t.idx()] = v[t.idx()].min(t.count() - 1);
                }
                v
            },
            shift: false,
            text_kind: 0,
            edit_click: None,
            cur_pen: None,
            row_shown: Tool::None,
            row_style: 0,
            row_open: Glide::at(0.0),
            row_len: Glide::at(0.0),
            pill: Glide::at(0.0),
            pill_on: Glide::at(0.0),
            history: Vec::new(),
            born: None,
            dying: Vec::new(),
            menu_since: None,
            menu_gone: None,
            menu_hl: Glide::at(0.0),
            menu_hl_on: Glide::at(0.0),
            menu_more: false,
            menu_focus: None,
            menu_cols: 1,
            move_marks: Vec::new(),
            bar_pos: None,
            bar_side: Side::from_saved(crate::config::get().bar_side),
            bar_from: None,
            animate: false,
            inval: None,
            cmd: false,
            quick: None,
            quick_shape: None,
            ring_kind: radial::chosen(),
            ring: None,
            ring_back: false,
            look: radial::look(),
            bar_born: None,
            bar_was: false,
            hov_at: Glide::at(0.0),
            hov_on: Glide::at(0.0),
            hov_red: false,
            bar_shift: 0,
            row_hov_at: Glide::at(0.0),
            row_hov_on: Glide::at(0.0),
            palette_since: None,
            palette_was: false,
            pal_view: Glide::at(0.0),
            pal_hov_x: Glide::at(0.0),
            pal_hov_y: Glide::at(0.0),
            pal_hov_on: Glide::at(0.0),
            pal_hov: None,
            pal_hov_box: (0.0, 0.0, 0.0),
            pal_last: None,
            pal_gone: None,
            uses: Vec::new(),
            bar_dwell: None,
            row_peek: None,
            peek_blocked: None,
            bar_under: std::cell::RefCell::new(None),
            ring_hint: None,
            ui_kept: std::cell::Cell::new(None),
            ring_at: None,
            row_cmd: None,
            cmd_dwell: None,
            cmd_sticky: false,
            chip_focus: None,
            chip_origin: (0, 0),
            row_beat: std::cell::Cell::new(None),
            count_ask: None,
            count: None,
            laid: None,
            rank_made_up: None,
            backdrop: None,
            back_kept: std::cell::RefCell::new(None),
            win_pick: None,
            win_round: Vec::new(),
            leaving: None,
        }
    }

    /// A freeform area is drawn by the next drag that makes a new area: Alt (Option) is held,
    /// or the overlay was opened for one. Not when recording or copying text: those take a
    /// rectangle.
    fn lasso_on(&self) -> bool {
        (self.alt || self.free) && !self.video && !self.text
    }

    /// Whether (x, y) is on one of the round handles of the frame `s` (its corners and the
    /// middles of its sides).
    fn on_handle(&self, s: R, x: i32, y: i32) -> bool {
        let r = 7.0 * self.scale;
        let (mx, my) = ((s.l + s.r) as f32 / 2.0, (s.t + s.b) as f32 / 2.0);
        [s.l as f32, mx, s.r as f32].iter().any(|&hx| [s.t as f32, my, s.b as f32].iter().any(|&hy| (hx, hy) != (mx, my) && (x as f32 - hx).hypot(y as f32 - hy) <= r))
    }

    /// The point of the freeform outline the pointer at (x, y) would take hold of: near the
    /// line, with no tool in use and nothing else open; None anywhere else.
    pub fn line_at(&self, x: i32, y: i32) -> Option<usize> {
        if self.tool != Tool::None || self.words.is_some() || self.typing.is_some() || self.menu.is_some() {
            return None;
        }
        let pts = self.outline()?;
        let (i, d) = nearest_on(&pts, x as f32, y as f32)?;
        (d <= LINE_GRIP * self.scale).then_some(i)
    }

    /// The freeform outline in the overlay's pixels, as it lies in the selection now; None for
    /// a plain rectangle.
    pub fn outline(&self) -> Option<Vec<(f32, f32)>> {
        let s = self.sel?;
        let pts = self.shape.as_ref()?;
        let (w, h) = (s.w() as f32, s.h() as f32);
        Some(pts.iter().map(|&(u, v)| (s.l as f32 + u * w, s.t as f32 + v * h)).collect())
    }

    /// The selection as a picture, with its marks or without them. For a freeform area the
    /// pixels outside the outline are see-through (white, alpha 0) and its edge is smooth:
    /// `output::on_white` gives the same on white, for what has no see-through pixels.
    pub fn picture(&self, marks: bool) -> Option<crate::output::Image> {
        let img = self.picture_bare(marks)?;
        // (what goes out wears its backdrop, or a window its shadow; what is read does not)
        Some(if marks { self.dressed(img) } else { img })
    }

    /// The selection as a picture, without a backdrop or a window's shadow.
    pub(super) fn picture_bare(&self, marks: bool) -> Option<crate::output::Image> {
        let s = self.sel?;
        // (a picture marked up again that was shown smaller: the whole of it, laid.rs)
        if let Some(img) = self.laid_picture(marks) {
            return Some(img);
        }
        let mut img = crate::output::crop(&self.shot, s.l, s.t, s.r, s.b, if marks { &self.marks } else { &[] })?;
        if let Some(pts) = self.outline() {
            let (ox, oy) = (s.l.clamp(0, self.shot.w) as f32, s.t.clamp(0, self.shot.h) as f32);
            let local: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| (x - ox, y - oy)).collect();
            crate::output::cut_out(&mut img, &local);
            // (the edge chosen in the menu goes on the picture with its marks: what is copied,
            // saved, pinned and printed; text is read from the picture as it is)
            if marks {
                img = crate::output::with_edge(&img, &local, crate::config::get().cut_edge, self.scale);
            }
        }
        Some(img)
    }

    /// Whether the selection is a freeform area (its picture has see-through pixels).
    pub fn shaped(&self) -> bool {
        self.sel.is_some() && self.shape.is_some()
    }

    /// The outline drawn by hand so far, as the selection: the rectangle around it, and the
    /// points as parts of that rectangle.
    fn lasso_to_sel(&mut self) {
        let Some(&(x0, y0)) = self.lasso.first() else { return };
        let (mut l, mut t, mut r, mut b) = (x0, y0, x0, y0);
        for &(x, y) in &self.lasso {
            (l, t, r, b) = (l.min(x), t.min(y), r.max(x), b.max(y));
        }
        let s = R { l: l.floor() as i32, t: t.floor() as i32, r: r.ceil() as i32, b: b.ceil() as i32 };
        let (w, h) = (s.w().max(1) as f32, s.h().max(1) as f32);
        self.shape = Some(self.lasso.iter().map(|&(x, y)| ((x - s.l as f32) / w, (y - s.t as f32) / h)).collect());
        self.sel = Some(s);
    }

    /// Begins an area that is copied as soon as the button is let go. Only on a capture with
    /// nothing drawn on it and nothing open (a menu, the palette, words read, text being
    /// typed), and not on the toolbar: there the press does what it always does. False when
    /// it did not begin.
    fn quick_begin(&mut self, x: i32, y: i32, middle: bool) -> bool {
        let free = !self.text && !self.video && self.menu.is_none() && !self.palette && self.words.is_none() && self.typing.is_none() && !self.frame_locked();
        if !free || !self.marks.is_empty() || !matches!(self.drag, Drag::None) || self.bar_hit(x, y).1 {
            return false;
        }
        // (what undo goes back to stays until an area is taken: a press that drags nothing
        // changes nothing)
        self.quick = Some((self.sel, middle));
        self.quick_shape = self.shape.take();
        self.warned = None;
        self.selected = None;
        self.sel = Some(R { l: x, t: y, r: x, b: y });
        self.drag = Drag::New { ax: x, ay: y };
        true
    }

    /// The button that began such an area was let go. An area that was dragged is copied
    /// (`Action::Copy`), however thin: what was outlined is what is taken. Only a press that
    /// stayed on its spot is a click: it takes the window under the pointer and copies that,
    /// when nothing was selected before; with a selection, that stays as it was.
    fn quick_end(&mut self, before: Option<R>, x: i32, y: i32) -> Action {
        self.moved(x, y);
        let near = self.px(3.0);
        let click = match self.drag {
            Drag::New { ax, ay } => (self.mouse.0 - ax).abs() <= near && (self.mouse.1 - ay).abs() <= near,
            _ => true,
        };
        self.drag = Drag::None;
        let area = self.sel.filter(|s| s.w() >= 1 && s.h() >= 1);
        let a = match (click, area) {
            (false, Some(_)) => {
                // (a new area: what was done in the one before is not undone into this one)
                self.history.clear();
                self.dying.clear();
                Action::Copy
            }
            (true, _) if before.is_none() => {
                self.sel = self.pick_win(x, y);
                if self.sel.is_some() {
                    Action::Copy
                } else {
                    Action::None
                }
            }
            // (a click on a capture with a selection, or a drag along one line: as it was)
            _ => {
                self.sel = before;
                self.shape = self.quick_shape.take();
                Action::None
            }
        };
        self.refresh();
        a
    }

    /// The window lost the mouse in the middle of a drag (another program took it): the end
    /// of the drag will never arrive. An area being dragged to be copied is given up, and the
    /// selection is as it was; anything else is left as far as it got.
    pub fn drag_lost(&mut self) {
        if let Some(r) = self.ring.as_mut() {
            r.pressed = false;
            r.sliding = false;
        }
        if let Some((before, _)) = self.quick.take() {
            self.drag = Drag::None;
            self.sel = before;
            self.shape = self.quick_shape.take();
        } else if !matches!(self.drag, Drag::None) {
            self.up();
        }
        self.pending = Action::None;
        self.pick_from = None;
        self.refresh();
    }

    /// Takes over a press of the left button that was made before the overlay was there (see
    /// `Carried`): the overlay goes on as if it had seen the press itself. Held still, the drag
    /// is under way and the system's window passes on what the mouse does next; let go already,
    /// it was a click or a short drag, and what that asks for is returned.
    #[cfg_attr(not(windows), allow(dead_code))] // (only Windows opens the overlay from a menu)
    pub fn carry(&mut self, p: Carried) -> Action {
        (self.shift, self.cmd, self.alt) = (p.shift, p.cmd, p.alt);
        self.mouse_move(p.down.0, p.down.1);
        self.lbutton_down(p.down.0, p.down.1);
        // (Alt counts at the press only, as each system's window sets it)
        self.alt = false;
        if p.now != p.down {
            self.mouse_move(p.now.0, p.now.1);
        }
        if p.held {
            return Action::None;
        }
        self.lbutton_up(p.now.0, p.now.1)
    }

    /// The middle button went down: an area dragged with it is copied at once.
    pub fn mbutton_down(&mut self, x: i32, y: i32) {
        if self.quick.is_some() || self.leaving.is_some() {
            return;
        }
        self.mouse = (x, y);
        if self.quick_begin(x, y, true) {
            self.refresh();
        }
    }

    /// The middle button was let go.
    pub fn mbutton_up(&mut self, x: i32, y: i32) -> Action {
        match self.quick {
            Some((before, true)) => {
                self.quick = None;
                self.mouse = (x, y);
                self.quick_end(before, x, y)
            }
            _ => Action::None,
        }
    }

    pub fn lbutton_down(&mut self, x: i32, y: i32) {
        // (an area is being dragged with the middle button: this button is not heard; nor is
        // any while a countdown runs)
        if self.quick.is_some() || self.count.is_some() || self.leaving.is_some() {
            return;
        }
        // (the hint that a right-click brings the ring back has been read)
        if self.ring_hint.take().is_some() {
            self.inval = Some(self.bounds());
        }
        self.mouse = (x, y);
        // (the eyedropper: this click takes the colour under it and nothing else)
        if self.dropper_down(x, y) {
            self.refresh();
            return;
        }
        // (with Ctrl held, or Cmd on a Mac: the area dragged is copied at once)
        if self.cmd && self.quick_begin(x, y, false) {
            self.refresh();
            return;
        }
        // What the click asks for happens when the button is let go. Closing on the
        // press let the release fall through to whatever lay underneath: over the
        // tray icon that opened the overlay again.
        // (a click anywhere else takes the warning about the marks back)
        // (not while the menu is open: asked for there a second time, it goes on)
        // (a seconds chip of the command that warned is that command asked for again)
        let hit = match self.bar_hit(x, y).0 {
            Some(b) if chip(b) => self.row_cmd,
            hit => hit,
        };
        if self.warned.is_some() && self.menu.is_none() && hit != self.warned && !self.on_ring(x, y) {
            self.warned = None;
        }
        // The round menu: a press on it is its own. Anywhere else (but on the palette it opened)
        // it goes; pressed on the selection's edges, its label, or inside it to move it, it only
        // steps aside and opens again where the button is let go.
        if self.ring_live() && !self.palette_layout().map(|(r, _)| r.has(x, y)).unwrap_or(false) {
            if self.on_ring(x, y) {
                self.ring_down(x, y);
                self.refresh();
                return;
            }
            // (a picture marked up again: its frame is not taken hold of; a press on the
            // picture still puts the ring aside until the button is let go)
            let locked = self.frame_locked();
            let aside = self.sel.map(|s| (!locked && (self.label_rect(s).0.has(x, y) || self.edge_hit(s, x, y) != 0)) || (s.has(x, y) && self.tool == Tool::None && self.mark_at(x, y).is_none())).unwrap_or(false);
            self.ring = None;
            self.palette = false;
            self.ring_back = aside;
        }
        // With words read: inside the selection the mouse picks words, from the word nearest
        // to where it went down (nothing shows as picked until it moves); anywhere else the
        // words go, and the click does what it always does (a new area, in the first place).
        if self.words.is_some() && self.menu.is_none() {
            if self.sel.map(|s| s.has(x, y)).unwrap_or(false) {
                let (fx, fy) = self.word_point(x, y);
                let i = self.words.as_ref().and_then(|(w, _)| w.nearest(fx, fy));
                self.pick = i.map(|i| (i, i));
                self.pick_from = Some((x, y, false));
                self.refresh();
                return;
            }
            self.drop_words();
        }
        self.pending = self.down(x, y);
        self.refresh();
    }

    /// The words the system read in the selection (in pixels of the selection's picture), to
    /// hide the private details among them: a strong blur over each, as one change that undo
    /// takes back at once. How many were hidden (0: none found, nothing changes).
    pub fn hide_private(&mut self, words: &[crate::ui::words::Word]) -> usize {
        let Some(s) = self.sel else { return 0 };
        let (ox, oy) = (s.l.max(0) as f32, s.t.max(0) as f32);
        let pad = 3.0 * self.scale;
        let found = crate::ui::private::find(words);
        let boxes: Vec<(f32, f32, f32, f32)> = found
            .iter()
            .map(|f| {
                let (l, t, r, b) = f.rect;
                ((ox + l - pad).max(s.l as f32), (oy + t - pad).max(s.t as f32), (ox + r + pad).min(s.r as f32), (oy + b + pad).min(s.b as f32))
            })
            .filter(|(l, t, r, b)| r - l >= 2.0 && b - t >= 2.0)
            // (a box that is hidden already, by an earlier search, is not hidden twice)
            .filter(|(l, t, r, b)| !self.marks.iter().any(|m| matches!(m, Mark::Blur { l: ml, t: mt, r: mr, b: mb, .. } if (ml - l).abs() < 1.0 && (mt - t).abs() < 1.0 && (mr - r).abs() < 1.0 && (mb - b).abs() < 1.0)))
            .collect();
        if boxes.is_empty() {
            return 0;
        }
        self.commit_text();
        self.checkpoint();
        let k = strength(SIZE_MAX * 0.7, self.scale);
        for (l, t, r, b) in &boxes {
            self.marks.push(Mark::Blur { l: *l, t: *t, r: *r, b: *b, k });
        }
        for b in &boxes {
            if !self.privates.contains(b) {
                self.privates.push(*b);
            }
        }
        self.selected = None;
        self.refresh();
        boxes.len()
    }

    /// Whether a blur laid by `hide_private` is a mark now (not taken back by undo or removed).
    fn is_private(&self, m: &Mark) -> bool {
        matches!(m, Mark::Blur { l, t, r, b, .. } if self.privates.iter().any(|(pl, pt, pr, pb)| (pl - l).abs() < 1.0 && (pt - t).abs() < 1.0 && (pr - r).abs() < 1.0 && (pb - b).abs() < 1.0))
    }

    /// Whether private details are hidden now: the button then shows them again.
    pub fn private_hidden(&self) -> bool {
        self.marks.iter().any(|m| self.is_private(m))
    }

    /// Shows the hidden private details again: the blurs `hide_private` laid are taken away,
    /// as one change that undo takes back. False when none is there.
    pub fn show_private(&mut self) -> bool {
        if !self.private_hidden() {
            return false;
        }
        self.commit_text();
        self.checkpoint();
        let keep: Vec<Mark> = self.marks.iter().filter(|m| !self.is_private(m)).cloned().collect();
        self.marks = keep;
        // (the places are kept: undo brings the blurs back, and the button knows them again)
        self.selected = None;
        self.refresh();
        true
    }

    /// The button for private details (and Ctrl+H, and the menu's row): with details hidden it
    /// shows them again here; otherwise the system is asked to read the text and hide them.
    fn private_action(&mut self) -> Action {
        if self.show_private() {
            Action::None
        } else {
            Action::Private
        }
    }

    /// The words the system read in the selection (in pixels of the selection's picture).
    /// False when there are none: the overlay stays as it is.
    pub fn set_words(&mut self, raw: Vec<crate::ui::words::Word>) -> bool {
        let Some(s) = self.sel else { return false };
        let words = crate::ui::words::Words::arrange(raw);
        if words.is_empty() {
            return false;
        }
        self.words = Some((words, (s.l.max(0), s.t.max(0))));
        self.pick = None;
        self.pick_from = None;
        self.tool = Tool::None;
        self.selected = None;
        // (nothing to choose with words read: the ring goes too, as the toolbar does)
        self.close_ring();
        self.refresh();
        true
    }

    fn drop_words(&mut self) {
        self.words = None;
        self.pick = None;
        self.pick_from = None;
    }

    /// A point of the overlay in the coordinates of the words.
    fn word_point(&self, x: i32, y: i32) -> (f32, f32) {
        let (ox, oy) = self.words.as_ref().map(|(_, o)| *o).unwrap_or((0, 0));
        ((x - ox) as f32, (y - oy) as f32)
    }

    /// What is to be copied: the words picked, or all of them when none is. False when there
    /// are no words.
    fn take_picked(&mut self) -> bool {
        match (&self.words, self.pick) {
            (Some((w, _)), Some((a, b))) => self.picked = w.text(a, b),
            (Some((w, _)), None) => self.picked = w.all(),
            _ => return false,
        }
        !self.picked.is_empty()
    }

    /// Scrolling capture and recordings take the screen afresh and keep none of the marks: a
    /// blur over something private would be gone from the result. With marks placed, the
    /// first asking only says so (on the toolbar's button); the second goes on.
    fn gate(&mut self, a: Action) -> Action {
        let live = match a {
            Action::Scroll | Action::ScrollHand => Some(Btn::Scroll),
            Action::Record => Some(Btn::Record),
            Action::Gif => Some(Btn::Gif),
            // (a recording after a countdown keeps no marks either; a delayed capture does)
            Action::Count => self.count_ask.map(|c| c.0).filter(|b| matches!(b, Btn::Record | Btn::Gif)),
            _ => None,
        };
        match live {
            Some(b) if !self.marks.is_empty() && self.warned != Some(b) => {
                self.warned = Some(b);
                self.count_ask = None;
                self.refresh();
                Action::None
            }
            _ => {
                if a != Action::None {
                    self.warned = None;
                }
                // (let through: the countdown begins here)
                if a == Action::Count && !self.count_begin() {
                    return Action::None;
                }
                a
            }
        }
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) {
        // (leaving, nothing is the overlay's any more: the pointer stays where it was)
        if self.leaving.is_some() {
            return;
        }
        self.mouse = (x, y);
        // (while it counts, the screen is the other programs')
        if self.count.is_some() {
            return;
        }
        // (the mouse takes over from the keys in the open choices once it moves on)
        if self.chip_focus.is_some() && ((x - self.chip_origin.0).abs() > 4 || (y - self.chip_origin.1).abs() > 4) {
            self.chip_focus = None;
        }
        // (the mouse takes over from the keys once it reaches a row of the open menu)
        if self.menu_focus.is_some() && self.menu_layout().map(|(_, items)| items.iter().any(|(_, r)| r.has(x, y))).unwrap_or(false) {
            self.menu_focus = None;
        }
        // (the ring of hues or its slider is held: the mouse is theirs wherever it goes)
        if self.pal_moved(x, y) {
            self.refresh();
            return;
        }
        if self.ring_live() && matches!(self.drag, Drag::None) && self.pick_from.is_none() && !self.palette_layout().map(|(r, _)| r.has(x, y)).unwrap_or(false) {
            self.ring_moved(x, y);
            self.refresh();
            return;
        }
        if let (Some((px, py, moved)), Some((a, b0))) = (self.pick_from, self.pick) {
            // Picking words: up to the word nearest to the mouse (once it has left its spot).
            let far = moved || (x - px).abs() > self.px(3.0) || (y - py).abs() > self.px(3.0);
            if far {
                let (fx, fy) = self.word_point(x, y);
                let b = self.words.as_ref().and_then(|(w, _)| w.nearest(fx, fy)).unwrap_or(b0);
                self.pick = Some((a, b));
            }
            self.pick_from = Some((px, py, far));
            self.refresh();
            return;
        }
        self.moved(x, y);
        // With no button down, nothing changes until the mouse reaches something new.
        if !matches!(self.drag, Drag::None) || self.palette || self.dropper || self.hover_key() != self.prev_key || self.guides() {
            self.refresh();
        }
    }

    pub fn lbutton_up(&mut self, x: i32, y: i32) -> Action {
        if self.count.is_some() || self.leaving.is_some() {
            return Action::None;
        }
        match self.quick {
            // (begun with the middle button: this one ends nothing)
            Some((_, true)) => return Action::None,
            Some((before, false)) => {
                self.quick = None;
                self.mouse = (x, y);
                return self.quick_end(before, x, y);
            }
            None => {}
        }
        if self.pal_up() {
            self.mouse = (x, y);
            self.refresh();
            return Action::None;
        }
        if self.ring.as_ref().map(|r| r.pressed).unwrap_or(false) {
            let a = self.ring_up(x, y);
            self.refresh();
            return self.gate(a);
        }
        self.mouse = (x, y);
        self.moved(x, y);
        if let Some((px, py, moved)) = self.pick_from.take() {
            // Let go after a drag over words: the words between its two ends are copied at
            // once. A plain click, or a drag that met no word on its way (in the room
            // between the lines, say), does nothing.
            let (a, b) = (self.word_point(px, py), self.word_point(x, y));
            let met = self.words.as_ref().is_some_and(|(w, _)| w.meets(a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1), self.px(3.0) as f32));
            if moved && met && self.take_picked() {
                return Action::TextPicked;
            }
            self.pick = None;
            self.refresh();
            return Action::None;
        }
        // A plain click on the icon's spot again, with nothing done yet: the overlay goes.
        if let (Drag::New { ax, ay }, Some((ox, oy))) = (&self.drag, self.opened_at) {
            let near = |a: i32, b: i32| ((a - b).abs() as f32) <= SAME_SPOT * self.scale;
            let plain = near(*ax, x) && near(*ay, y);
            if plain && near(x, ox) && near(y, oy) && self.marks.is_empty() && self.words.is_none() {
                self.drag = Drag::None;
                return Action::Close;
            }
        }
        let picked = matches!(self.drag, Drag::New { .. });
        let framed = matches!(self.drag, Drag::New { .. } | Drag::Move { .. } | Drag::Resize { .. });
        let fresh = matches!(self.drag, Drag::New { .. } | Drag::Lasso);
        // (a mark drawn with a drag: the ring comes back beside where it ends, clear of the
        // mark, for what comes next)
        let drew = matches!(self.drag, Drag::Arrow | Drag::Blur { .. } | Drag::Pen);
        let marks_before = self.marks.len();
        self.up();
        if self.ring_mode() && drew && self.marks.len() > marks_before && self.pending == Action::None && self.sel.is_some() {
            self.open_ring_clear(x, y);
        }
        // The round menu opens where a new area was chosen, and where the selection was let go
        // after the ring stepped aside for it.
        let back = std::mem::take(&mut self.ring_back);
        if self.ring_mode() && self.pending == Action::None && self.sel.is_some() && (fresh || (back && framed)) {
            self.open_ring(x, y);
        }
        self.refresh();
        // Opened to record: the recording starts as soon as the area is chosen.
        let mut a = std::mem::replace(&mut self.pending, Action::None);
        if a == Action::None && picked && self.sel.is_some() {
            a = self.chosen_action().unwrap_or(Action::None);
        }
        // Opened to copy text: the text is read as soon as the area is chosen or changed.
        if a == Action::None && self.text && framed && self.sel.is_some() {
            a = Action::Ocr;
        }
        self.gate(a)
    }

    /// The right button let go. Returns Close when nothing is chosen yet: a right-click before
    /// any area is the quick way out, as Esc is (also over a window that is only lit up; a left
    /// click takes that one).
    pub fn rbutton_up(&mut self, x: i32, y: i32) -> Action {
        if self.count.is_some() || self.leaving.is_some() {
            return Action::None;
        }
        self.mouse = (x, y);
        if self.ring_hint.take().is_some() {
            self.inval = Some(self.bounds());
        }
        // (the right button puts the eyedropper away)
        if self.dropper {
            self.dropper = false;
            self.refresh();
            return Action::None;
        }
        // (a text being typed becomes a mark first: the ring or the menu that opens now may copy,
        // save or undo, and the text must be part of what they act on. Opened by a press, they
        // had it done by `down`; opened by the right button, the text was left out of the copy,
        // or an edited text ended up twice after Undo)
        self.commit_text();
        if matches!(self.drag, Drag::None) && self.sel.is_none() && self.shape.is_none() && self.menu.is_none() {
            // Before any area is chosen, a right click on a window that is lit up copies that
            // window, with the toolbar and with the ring alike; anywhere else it is the quick way
            // out, as Esc (owner's choice, 12 Dec 2026).
            if let Some(win) = self.pick_win(x, y) {
                self.sel = Some(win);
                return Action::Copy;
            }
            return Action::Close;
        }
        // With the round menu, right-click opens the ring, with the tool in use and its options
        // ready.
        if self.ring_mode() && matches!(self.drag, Drag::None) {
            if let Some(win) = self.hover_win() {
                self.sel = Some(win);
                self.win_pick = Some(win);
                self.shape = None;
            }
            if self.sel.is_some() {
                self.reopen_ring(x, y);
            }
            self.refresh();
            return Action::None;
        }
        if matches!(self.drag, Drag::None) {
            // On a window that is only lit up, the right click takes it first, so
            // Copy, Save and the rest apply to it.
            if let Some(win) = self.hover_win() {
                self.sel = Some(win);
                self.win_pick = Some(win);
                self.shape = None;
            }
            self.open_menu(x, y);
        }
        self.refresh();
        Action::None
    }

    /// The mouse wheel: one step up or down changes the size.
    pub fn wheel(&mut self, up: bool) {
        if self.count.is_some() || self.leaving.is_some() {
            return;
        }
        self.set_size(self.width + if up { 1.0 } else { -1.0 });
        self.refresh();
    }

    /// A key went down. `cmd` is Ctrl (Cmd on a Mac), `shift` is Shift.
    pub fn key_down(&mut self, k: Key, cmd: bool, shift: bool) -> Action {
        // (while it counts no key is the overlay's: not Esc either, the screen and the
        // keyboard belong to the other program; a click on the countdown cancels)
        // (nor while it leaves)
        if self.count.is_some() || self.leaving.is_some() {
            return Action::None;
        }
        if self.ring_hint.take().is_some() {
            self.inval = Some(self.bounds());
        }
        let a = self.key_action(k, cmd, shift);
        self.gate(a)
    }

    fn key_action(&mut self, k: Key, cmd: bool, shift: bool) -> Action {
        // While text is being typed: Esc drops it, Enter keeps it, and a shortcut
        // keeps it first and then does its own thing.
        if self.typing.is_some() {
            if k == Key::Esc {
                self.typing = None;
                // (an edit that is given up leaves the mark as it was, where it was)
                if let Some((at, mark)) = self.editing.take() {
                    self.marks.insert(at.min(self.marks.len()), mark);
                    if self.history.last() == Some(&self.marks) {
                        self.history.pop();
                    }
                }
                self.refresh();
                return Action::None;
            }
            if k == Key::Enter {
                self.commit_text();
                self.refresh();
                return Action::None;
            }
            if !cmd {
                return Action::None;
            }
            self.commit_text();
            self.refresh();
        }
        // (the open palette and the eyedropper take the arrows, Enter and Esc first; I toggles dropper off)
        if !cmd && self.dropper && k == Key::Letter(b'I') {
            self.dropper = false;
            self.refresh();
            return Action::None;
        }
        if !cmd && (self.palette || self.dropper) {
            if let Some(a) = self.palette_key(k, shift) {
                return a;
            }
        }
        // Unmodified single-key shortcuts for annotation tools when an area is selected.
        if !cmd
            && self.typing.is_none()
            && self.sel.is_some()
            && !self.video
            && !self.text
            && self.words.is_none()
            && self.menu.is_none()
            && self.apply_tool_shortcut(k)
        {
            return Action::None;
        }
        // (the choices of a command open in the toolbar's row take the arrows, Enter and Esc)
        if !cmd {
            if let Some(a) = self.chips_key(k) {
                return a;
            }
        }
        if self.ring_live() && !cmd {
            if let Some(a) = self.ring_key(k) {
                return a;
            }
        }
        // (an open menu takes Up, Down and Enter)
        if self.menu.is_some() && !cmd {
            if let Some(a) = self.menu_key(k) {
                return a;
            }
        }
        if matches!(k, Key::Left | Key::Right | Key::Up | Key::Down) {
            // One pixel at a time, ten with Shift.
            let n = if shift { 10 } else { 1 };
            let (dx, dy) = match k {
                Key::Left => (-n, 0),
                Key::Right => (n, 0),
                Key::Up => (0, -n),
                _ => (0, n),
            };
            if self.selected.map(|i| i < self.marks.len()).unwrap_or(false) {
                self.checkpoint();
            }
            // (the frame of a picture marked up again stays where it is)
            let locked = self.frame_locked();
            match self.selected.and_then(|i| self.marks.get_mut(i)) {
                Some(m) => m.translate(dx as f32, dy as f32),
                None if locked => {}
                None => self.nudge(dx, dy),
            }
            self.refresh();
            return Action::None;
        }
        let letter = |c: u8| cmd && k == Key::Letter(c);
        // While the magnifier shows: C alone copies the colour under the pointer.
        if !cmd && k == Key::Letter(b'C') && self.guides() {
            if let Some(rgb) = self.color_at(self.mouse.0, self.mouse.1) {
                self.picked = format!("#{:06X}", rgb);
                return Action::CopyColor;
            }
        }
        // With words read: Enter and the copy key copy all of them (a drag copies some as it
        // is let go); the select-all key shows them all picked (then Enter or the copy key, as
        // ever); Esc gives the words up (opened to copy text, it closes as always).
        if let Some(n) = self.words.as_ref().map(|(w, _)| w.list.len()) {
            if k == Key::Enter || letter(b'C') {
                self.pick = None;
                return if self.take_picked() { Action::TextPicked } else { Action::None };
            }
            if letter(b'A') {
                self.pick = Some((0, n.saturating_sub(1)));
                self.refresh();
                return Action::None;
            }
            if k == Key::Esc && !self.text && self.menu.is_none() {
                self.drop_words();
                self.refresh();
                return Action::None;
            }
        }
        if k == Key::Esc {
            if self.menu.is_some() {
                self.menu_shut();
                self.refresh();
                Action::None
            } else {
                Action::Close
            }
        } else if letter(b'A') {
            self.menu_pick(Mi::Full);
            self.refresh();
            Action::None
        } else if k == Key::Enter {
            if let Some(a) = self.chosen_action() {
                a
            } else if self.text {
                Action::Ocr
            } else {
                Action::Copy
            }
        } else if letter(b'C') {
            Action::Copy
        } else if letter(b'S') {
            Action::Save
        } else if letter(b'P') {
            // (Ctrl+P prints, as everywhere; with Shift it saves a PDF)
            if shift || !PRINTS {
                Action::SavePdf
            } else {
                Action::Print
            }
        } else if letter(b'H') && crate::ui::private::FINDS {
            self.private_action()
        } else if letter(b'T') && EXTRAS {
            Action::Ocr
        } else if letter(b'F') && EXTRAS {
            Action::Pin
        } else if (letter(b'D') || letter(b'R') || letter(b'L') || letter(b'G')) && !self.live_ok() {
            // (over a picture marked up again, nothing takes the screen again)
            Action::None
        } else if letter(b'D') && DELAYS && self.sel.is_some() && !self.video && !self.text && self.words.is_none() {
            // (it never captures by itself: its seconds open and stay, and the keys are in
            // them: on the first number of seconds, Left and Right to the others, Enter runs)
            self.delay_open();
            self.chips_focus(1);
            self.refresh();
            Action::None
        } else if letter(b'B') && BACKDROPS && self.sel.is_some() && !self.video && !self.text && self.words.is_none() {
            // (its choices open and stay, the keys on the one in use: Left and Right to the
            // others, Enter takes the one reached, Esc puts them away)
            self.backdrop_open();
            self.refresh();
            Action::None
        } else if letter(b'R') {
            Action::Record
        } else if letter(b'L') {
            Action::Scroll
        } else if letter(b'G') {
            Action::Gif
        } else if !matches!(self.drag, Drag::None) && (k == Key::Delete || letter(b'Z')) {
            // (in the middle of a drag nothing is deleted or undone: the drag went on with
            // the place of the mark it held, and wrote over another mark)
            Action::None
        } else if k == Key::Delete && self.selected.is_some() {
            if let Some(i) = self.selected.take() {
                if i < self.marks.len() {
                    self.checkpoint();
                    let m = self.marks.remove(i);
                    self.fade_out(m);
                    self.renumber();
                }
            }
            self.refresh();
            Action::None
        } else if letter(b'Z') {
            self.undo();
            self.refresh();
            Action::None
        } else {
            Action::None
        }
    }

    /// Selects, switches variant, or toggles off an annotation tool from a single-key shortcut.
    fn apply_tool_shortcut(&mut self, k: Key) -> bool {
        let Some(picked) = tool_shortcut(k) else {
            return false;
        };
        match picked {
            ToolShortcut::Dropper => {
                self.dropper = !self.dropper;
                self.palette = false;
                self.ring = None;
            }
            ToolShortcut::Deselect => {
                self.tool = Tool::None;
                self.dropper = false;
                self.row_peek = None;
                self.ring = None;
            }
            ToolShortcut::Select(t, var) => {
                let same_variant = var.map(|v| self.vars[t.idx()] == v).unwrap_or(true);
                if self.tool == t && same_variant {
                    self.tool = Tool::None;
                } else {
                    self.tool = t;
                    if let Some(v) = var.filter(|&v| v < t.count()) {
                        self.vars[t.idx()] = v;
                        if crate::config::get().vars != self.vars {
                            let vars = self.vars;
                            crate::config::update(|c| c.vars = vars);
                        }
                    }
                }
                self.selected = None;
                self.row_peek = None;
                self.palette = false;
                self.dropper = false;
                self.ring = None;
            }
        }
        self.refresh();
        true
    }

    /// A typed character for the text tool (8 is backspace).
    pub fn type_char(&mut self, c: u32) {
        if self.leaving.is_some() {
            return;
        }
        if let Some((_, _, s)) = self.typing.as_mut() {
            if c == 8 {
                s.pop();
            } else if c >= 32 && s.chars().count() < 200 {
                if let Some(ch) = char::from_u32(c) {
                    s.push(ch);
                }
            }
            self.refresh();
        }
    }


    /// Whether the guide lines show: dashed lines across the whole screen through the pointer,
    /// while an area is being chosen (before there is a selection, and while one is dragged).
    pub fn guides(&self) -> bool {
        self.menu.is_none() && !self.palette && !self.dropper && (self.sel.is_none() || matches!(self.drag, Drag::New { .. } | Drag::Lasso)) && crate::config::get().guides
    }

    /// A key of the marks as drawn now: their kinds and boxes, the one fading out, the text being
    /// typed. The blurred pictures kept behind the toolbar and the ring are worked out again when
    /// it changes: keyed by the number of marks only, they showed a mark still at its old place
    /// while it was dragged under them.
    pub(crate) fn marks_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hs = std::collections::hash_map::DefaultHasher::new();
        let q = |b: (f32, f32, f32, f32)| ((b.0 * 4.0) as i64, (b.1 * 4.0) as i64, (b.2 * 4.0) as i64, (b.3 * 4.0) as i64);
        for m in self.marks.iter().chain(self.dying.iter().map(|d| &d.0)) {
            std::mem::discriminant(m).hash(&mut hs);
            q(m.bbox()).hash(&mut hs);
        }
        self.typing.as_ref().map(|(x, y, s)| (*x, *y, s.len())).hash(&mut hs);
        (self.marks.len(), self.history.len(), self.selected).hash(&mut hs);
        // (the backdrop lies under the menus' glass too)
        self.backdrop.map(|c| (c.kind, c.pad)).hash(&mut hs);
        hs.finish()
    }

    pub fn bounds(&self) -> R {
        R { l: 0, t: 0, r: self.shot.w, b: self.shot.h }
    }

    pub fn px(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }

    /// The scale of the toolbar, its rows, the colour panel and the rings: the screen's, times
    /// the size chosen for them in Settings > Appearance. (The selection, its handles and labels, the
    /// menus with words and the tooltips keep the screen's own.)
    pub fn ui(&self) -> f32 {
        self.sizes().0
    }

    /// `ui`, and whether the buttons of the toolbar and its row keep to `CELL_MIN`.
    fn sizes(&self) -> (f32, bool) {
        let want = self.want_ui();
        // (cheap to ask again: kept by what it depends on, worked out anew when that changes)
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            (want.to_bits(), self.scale.to_bits(), self.sel.map(|s| (s.l, s.t, s.r, s.b)), self.words.is_some()).hash(&mut hs);
            (self.ring_kind.map(|k| k == radial::Kind::One), self.look.grad).hash(&mut hs);
            self.sel.map(|s| self.monitor_of(s)).map(|m| (m.l, m.t, m.r, m.b)).hash(&mut hs);
            // (a ring's own screen: where it opens)
            self.ring_kind.map(|_| self.ring_monitor()).map(|m| (m.l, m.t, m.r, m.b)).hash(&mut hs);
            hs.finish()
        };
        if let Some((k, v, floor)) = self.ui_kept.get() {
            if k == key {
                return (v, floor);
            }
        }
        // The size chosen, unless the toolbar would not fit the selection's screen even with
        // its less used commands under "More" (a small screen at a large size: 1280 by 720 at
        // 200 % with the menu at 140 %): then just as small as fits, 8 units free at each end,
        // lying or upright. It used to run off the screen there, Close and "More" with it.
        // At a small size the buttons keep to `CELL_MIN` while the toolbar still fits so.
        let (v, floor) = match self.sel {
            // A ring: all it can reach to when everything on it is open (`radial::reach_units`)
            // fits its screen across and down, 8 units free all round, or it is as much
            // smaller as it takes. (At 1280 by 720 and 200 % with the menu at 150 %, the lower
            // commands of the ring with tools lay below the screen, where no pointer goes.) Its
            // screen is the one it opens on, under the pointer: a selection mostly on a large
            // screen, let go on a small one beside it, opened a ring sized for the large one
            // that ran off the small one.
            Some(_) if self.ring_kind.is_some() => {
                let m = self.ring_monitor();
                let need = 2.0 * radial::reach_units(self.ring_kind.unwrap_or(radial::Kind::One), self.look.grad) + 16.0;
                let room = (m.w().min(m.h()) as f32 - 16.0 * self.scale).max(1.0);
                (want.min(room / need).max(0.4 * self.scale).min(want), true)
            }
            Some(sel) => {
                let m = self.monitor_of(sel);
                let room = (m.w().max(m.h()) as f32 - 16.0 * self.scale).max(1.0);
                let groups = self.groups();
                let units = Self::bar_units(&groups);
                if Self::bar_px(&groups, want, self.scale) <= room {
                    (want, true)
                } else if units * want > room {
                    ((room / units).max(0.5 * self.scale).min(want), false)
                } else {
                    (want, false)
                }
            }
            None => (want, true),
        };
        self.ui_kept.set(Some((key, v, floor)));
        (v, floor)
    }

    /// A button of the toolbar or its row that is `units` long: at the menu's size, but no
    /// smaller to press than `CELL_MIN` of the screen's own units. At a menu size of 60 % a
    /// button was 19 of them: the icons may be that small, what is pressed may not. (Not on a
    /// screen so small that the toolbar would no longer fit: `sizes`.)
    pub fn cell_of(&self, units: f32) -> i32 {
        let (ui, floor) = self.sizes();
        let c = (units * ui).round() as i32;
        if floor { c.max(self.px(CELL_MIN)) } else { c }
    }

    /// A button of the toolbar: 32 units, or `CELL_MIN`.
    pub fn cell(&self) -> i32 {
        self.cell_of(32.0)
    }

    /// How long a toolbar of these groups is in pixels at the size `ui`, with its buttons no
    /// smaller than `CELL_MIN` on a screen of scaling `scale`.
    fn bar_px(groups: &[Vec<Btn>], ui: f32, scale: f32) -> f32 {
        let n = groups.iter().map(|g| g.len()).sum::<usize>() as f32;
        (Self::bar_units(groups) - n * 32.0) * ui + n * (32.0 * ui).max(CELL_MIN * scale)
    }

    /// The size chosen for the toolbar and the rings, before it is fitted to the screen.
    fn want_ui(&self) -> f32 {
        self.scale * self.look.size
    }

    /// How long a toolbar of these groups is, in units (`bar_long` in pixels).
    fn bar_units(groups: &[Vec<Btn>]) -> f32 {
        let n: usize = groups.iter().map(|g| g.len()).sum();
        5.0 + 13.0 + n as f32 * 32.0 + (groups.len().max(1) - 1) as f32 * 9.0 + 5.0
    }

    /// `v` units of the toolbar and the rings in pixels (see `ui`).
    pub fn ux(&self, v: f32) -> i32 {
        (v * self.ui()).round() as i32
    }

    /// Which edges of the selection are under the mouse: 1 left, 2 right, 4 top, 8 bottom.
    pub fn edge_hit(&self, s: R, x: i32, y: i32) -> u8 {
        let out = self.px(7.0);
        let inn = self.px(3.0);
        if x < s.l - out || x > s.r + out || y < s.t - out || y > s.b + out {
            return 0;
        }
        let mut m = 0;
        if x <= s.l + inn {
            m |= 1;
        } else if x >= s.r - inn {
            m |= 2;
        }
        if y <= s.t + inn {
            m |= 4;
        } else if y >= s.b - inn {
            m |= 8;
        }
        m
    }

    pub fn bar_hit(&self, x: i32, y: i32) -> (Option<Btn>, bool) {
        if let Some(row) = self.row_layout().filter(|r| r.open > 0.6) {
            for (b, r) in &row.items {
                if r.has(x, y) {
                    return (Some(*b), true);
                }
            }
            if row.rect.has(x, y) {
                return (None, true);
            }
        }
        if let Some(bar) = self.layout() {
            for (b, r) in &bar.items {
                if r.has(x, y) {
                    return (Some(*b), true);
                }
            }
            if bar.rect.has(x, y) {
                return (None, true);
            }
        }
        (None, false)
    }

    /// Whether the point is on the row beside the toolbar.
    fn on_row(&self, x: i32, y: i32) -> bool {
        self.row_layout().map(|r| r.open > 0.6 && r.rect.has(x, y)).unwrap_or(false)
    }

    /// A button's tooltip.
    pub fn tip(&self, b: Btn) -> &'static str {
        match b {
            Btn::Tool(t) => t.var(self.vars[t.idx()]).1,
            Btn::Var(v) => self.row_shown.var(v).1,
            Btn::Slider if self.row_style == 2 => "Strength (drag, or use the mouse wheel)",
            Btn::Private if self.private_hidden() => "Show the hidden private details again (Ctrl+H)",
            // ("Now" says what it does under the command whose choice it is: Delay capture takes
            // the area again at once, Record and GIF begin at once)
            Btn::Now => match self.chips_of() {
                Some(Btn::Delay) => NOW_RETAKE,
                Some(Btn::Record | Btn::Gif) => NOW_START,
                _ => b.tip(),
            },
            _ => b.tip(),
        }
    }

    /// A hairline with its own gap sits above these items.
    pub fn menu_sep(m: Mi) -> bool {
        matches!(m, Mi::Ocr | Mi::Record | Mi::Full | Mi::Cancel)
    }

    /// The menu's rows: every item, the edge of a freeform area only for one. The list under
    /// "More" has only the commands that lost their button, in the toolbar's order.
    #[cfg(test)]
    pub fn menu_rows(&self) -> Vec<(Mi, &'static str, &'static str)> {
        self.menu_rows_of(self.menu_more)
    }

    fn menu_rows_of(&self, more: bool) -> Vec<(Mi, &'static str, &'static str)> {
        if more {
            return self.overflow().into_iter().filter_map(mi_of).filter_map(|m| MENU.iter().chain(&MENU_MORE).copied().find(|(x, _, _)| *x == m)).collect();
        }
        MENU.iter().copied().filter(|(m, _, _)| *m != Mi::Edge || self.shaped()).collect()
    }

    /// Whether a hairline sits above this row of the open menu (the short list under "More"
    /// has none: its rows are all of a kind).
    fn row_sep_of(more: bool, m: Mi) -> bool {
        !more && Self::menu_sep(m)
    }

    pub fn menu_size(&self) -> (i32, i32) {
        self.menu_size_of(self.menu_more, self.menu_cols)
    }

    fn menu_size_of(&self, more: bool, cols: i32) -> (i32, i32) {
        let rows = self.menu_rows_of(more);
        let seps = rows.iter().filter(|(m, _, _)| Self::row_sep_of(more, *m)).count() as i32;
        let cols = cols.max(1);
        // (side by side, the columns share the edge's room and keep 4 units between them)
        let (col, pad) = (self.px(236.0), self.px(6.0));
        (cols * col + (cols - 1) * self.px(4.0) + 2 * pad, self.px(32.0) * Self::menu_deep_of(cols, rows.len()) + seps * self.px(9.0) + 2 * pad)
    }

    /// How many rows the open menu has in a column, with `n` rows in all.
    fn menu_deep(&self, n: usize) -> i32 {
        Self::menu_deep_of(self.menu_cols, n)
    }

    fn menu_deep_of(cols: i32, n: usize) -> i32 {
        let cols = cols.max(1);
        (n as i32 + cols - 1) / cols
    }

    /// The commands the toolbar has no room for on this screen: they are in the list that its
    /// "More" button opens. Empty wherever the whole toolbar fits.
    pub fn overflow(&self) -> Vec<Btn> {
        if !self.compact() {
            return Vec::new();
        }
        let trio = self.trio_stays();
        self.groups_all().get(2).map(|g| g.iter().copied().filter(|b| !Self::stays(*b, trio)).collect()).unwrap_or_default()
    }

    /// Whether a command keeps its button on the short toolbar: Copy and Save; and with `trio`
    /// the three in red, Delay capture, Record and GIF, side by side. The three are one group
    /// here: they stay together, or go under "More" together, where they stand side by side
    /// too. (Delay capture used to stay alone, its two neighbours gone to the list.)
    fn stays(b: Btn, trio: bool) -> bool {
        matches!(b, Btn::Copy | Btn::Save) || (trio && self::trio(b))
    }

    /// Whether the three in red all keep their buttons on the short toolbar: where they open
    /// seconds, and the toolbar with them still fits its screen at the size chosen. (Where it
    /// would not, all three are in the list under "More", in their order, and the toolbar is
    /// not made smaller for them.)
    fn trio_stays(&self) -> bool {
        if !DELAYS {
            return false;
        }
        let Some(sel) = self.sel else { return false };
        let m = self.monitor_of(sel);
        let mut g = self.groups_all();
        if let Some(out) = g.get_mut(2) {
            out.retain(|b| Self::stays(*b, true));
            out.push(Btn::More);
        }
        Self::bar_px(&g, self.want_ui(), self.scale) <= (m.w().max(m.h()) as f32 - 16.0 * self.scale).max(1.0)
    }

    /// The command of a row of the list under "More" that has choices of its own (Whole page:
    /// Auto, By hand): the row wears a "›", and Right, or a click on that end of it, opens
    /// the choices as the toolbar's row; a plain click on the row is still the command itself.
    pub fn more_choices(&self, m: Mi) -> Option<Btn> {
        self.more_choices_of(self.more_open(), m)
    }

    fn more_choices_of(&self, more: bool, m: Mi) -> Option<Btn> {
        if !more {
            return None;
        }
        self.overflow().into_iter().find(|b| mi_of(*b) == Some(m) && chipped(*b))
    }

    /// Opens those choices: the list goes, and they stand under the toolbar at "More", the
    /// first of them reached by the keys.
    fn more_chips(&mut self, b: Btn) {
        self.menu = None;
        self.menu_focus = None;
        self.row_peek = None;
        self.row_open = Glide::at(0.0);
        (self.row_cmd, self.cmd_sticky, self.cmd_dwell) = (Some(b), true, None);
        self.chip_focus = Some(0);
        self.chip_origin = self.mouse;
    }

    /// The keys while the choices of a command stand open in the toolbar's row (the seconds of
    /// the three in red, the ways to scroll a whole page): Left and Right go through them,
    /// Enter runs the one reached, Esc puts them away. Up and Down do nothing: no arrow moves
    /// the selection while they are open.
    fn chips_key(&mut self, k: Key) -> Option<Action> {
        let cmd = self.row_cmd.filter(|_| !self.ring_mode() && self.menu.is_none() && self.count.is_none())?;
        let all = chips(cmd);
        match k {
            Key::Left | Key::Right => {
                let n = all.len();
                self.chip_focus = Some(match (self.chip_focus, k == Key::Right) {
                    (None, true) => 0,
                    (None, false) => n - 1,
                    (Some(j), true) => (j + 1) % n,
                    (Some(j), false) => (j + n - 1) % n,
                });
                (self.cmd_sticky, self.chip_origin) = (true, self.mouse);
            }
            Key::Up | Key::Down => {}
            Key::Enter => {
                let b = *all.get(self.chip_focus?)?;
                let a = self.click(b);
                self.refresh();
                return Some(a);
            }
            Key::Esc => {
                (self.row_cmd, self.cmd_sticky, self.chip_focus) = (None, false, None);
                self.row_open = Glide::at(0.0);
            }
            _ => return None,
        }
        self.refresh();
        Some(Action::None)
    }

    /// Opens the list under "More": a glass list as the right-click menu is, with the same
    /// rows, highlight and keys, under the toolbar at that button (above it, or beside an
    /// upright toolbar, where that is where the room is), 8 units from the screen's edges.
    fn open_more(&mut self) {
        let Some(bar) = self.layout() else { return };
        let Some(br) = bar.items.iter().find(|(b, _)| *b == Btn::More).map(|(_, r)| *r) else { return };
        self.menu_more = true;
        let m = self.monitor_of(bar.rect);
        let (e, gap) = (self.px(8.0), self.px(8.0));
        // One column where it lies clear of the toolbar, under it or above it (beside an
        // upright one); else two, half as high: the screen this is for is a low one. Only
        // when not even that has room does it lie over the toolbar, kept on the screen.
        let mut place = None;
        for cols in [1, 2] {
            self.menu_cols = cols;
            let (w, h) = self.menu_size();
            let at = if bar.vertical {
                let x = [bar.rect.r + gap, bar.rect.l - gap - w].into_iter().find(|x| *x >= m.l + e && *x + w <= m.r - e);
                x.filter(|_| h <= m.h() - 2 * e).map(|x| (x, (br.t + br.b) / 2 - h / 2))
            } else {
                let y = [bar.rect.b + gap, bar.rect.t - gap - h].into_iter().find(|y| *y >= m.t + e && *y + h <= m.b - e);
                y.filter(|_| w <= m.w() - 2 * e).map(|y| ((br.l + br.r) / 2 - w / 2, y))
            };
            if at.is_some() {
                place = at;
                break;
            }
        }
        let (w, h) = self.menu_size();
        let (x, y) = place.unwrap_or(if bar.vertical { (bar.rect.r + gap, (br.t + br.b) / 2 - h / 2) } else { ((br.l + br.r) / 2 - w / 2, bar.rect.b + gap) });
        self.menu = Some((x.min(m.r - w - e).max(m.l + e), y.min(m.b - h - e).max(m.t + e)));
        self.menu_since = (self.animate && !crate::ui::anim::reduced()).then(crate::ui::anim::now);
        self.menu_gone = None;
        self.menu_hl_on = Glide::at(0.0);
        self.menu_focus = None;
        self.palette = false;
    }

    /// Whether the list under "More" is open.
    pub fn more_open(&self) -> bool {
        self.menu_more && self.menu.is_some()
    }

    /// A row of the open menu was chosen, by a click or by Enter: the menu closes and the row
    /// does what it is for. (The edge of a freeform area keeps the menu, to show the one
    /// chosen or take the next.)
    fn menu_take(&mut self, m: Mi) -> Action {
        let (open, more) = (self.menu.take(), self.menu_more);
        self.menu_focus = None;
        let a = self.menu_pick(m);
        if m == Mi::Edge {
            self.menu = open;
        }
        // (from the list under "More", a command that keeps no marks and has not yet said so
        // keeps the list open: the warning shows beside its row, and a second click on that
        // row goes on. Closed, the list's button had to be clicked again first, and that click
        // took the warning back, so it was said again)
        let warns = match a {
            Action::Scroll => Some(Btn::Scroll),
            Action::Record => Some(Btn::Record),
            Action::Gif => Some(Btn::Gif),
            _ => None,
        };
        if more && !self.marks.is_empty() && warns.is_some() && self.warned != warns {
            self.menu = open;
        }
        // (from the list under "More" it counts as a use, as the button would)
        if more {
            if let Some(b) = [Btn::Print, Btn::Pdf, Btn::Ocr, Btn::Pin, Btn::Backdrop, Btn::Scroll, Btn::Record, Btn::Gif].into_iter().find(|b| mi_of(*b) == Some(m)) {
                self.count_use(b);
            }
        }
        a
    }

    /// A key with a menu open (the right-click one, or the list under "More"): Up and Down go
    /// through the rows that can be chosen, round and round; Enter takes the one reached.
    /// None: the key is not the menu's (Esc closes it, as before).
    fn menu_key(&mut self, k: Key) -> Option<Action> {
        let (_, items) = self.menu_layout()?;
        match k {
            Key::Up | Key::Down => {
                let able: Vec<usize> = items.iter().enumerate().filter(|(_, (m, _))| self.menu_enabled(*m)).map(|(i, _)| i).collect();
                if let Some(n) = Some(able.len()).filter(|n| *n > 0) {
                    let at = self.menu_focus.and_then(|f| able.iter().position(|i| *i == f));
                    self.menu_focus = Some(able[match (at, k == Key::Down) {
                        (None, true) => 0,
                        (None, false) => n - 1,
                        (Some(i), true) => (i + 1) % n,
                        (Some(i), false) => (i + n - 1) % n,
                    }]);
                }
                self.refresh();
                Some(Action::None)
            }
            // (Right on a row that has choices of its own opens them)
            Key::Right if self.menu_focus.and_then(|f| items.get(f)).and_then(|(m, _)| self.more_choices(*m)).is_some() => {
                let b = self.menu_focus.and_then(|f| items.get(f)).and_then(|(m, _)| self.more_choices(*m))?;
                self.more_chips(b);
                self.refresh();
                Some(Action::None)
            }
            // (in two columns: across to the row beside it)
            Key::Left | Key::Right if self.menu_cols > 1 => {
                let deep = self.menu_deep(items.len()).max(1) as usize;
                let to = match (self.menu_focus, k == Key::Right) {
                    (None, _) => Some(0),
                    (Some(f), true) => Some(f + deep),
                    (Some(f), false) => f.checked_sub(deep),
                };
                if let Some(t) = to.filter(|t| items.get(*t).map(|(m, _)| self.menu_enabled(*m)).unwrap_or(false)) {
                    self.menu_focus = Some(t);
                }
                self.refresh();
                Some(Action::None)
            }
            Key::Enter => {
                // (with no row reached by the keys, Enter is what it always is)
                let (m, _) = *items.get(self.menu_focus?)?;
                let a = self.menu_take(m);
                self.refresh();
                Some(a)
            }
            _ => None,
        }
    }

    /// The row of the open menu that is lit: the one the keys reached, or else the one under
    /// the pointer (only a row that can be chosen).
    fn menu_hot(&self) -> Option<usize> {
        let (_, items) = self.menu_layout()?;
        let (x, y) = self.mouse;
        self.menu_focus.or_else(|| items.iter().position(|(_, r)| r.has(x, y))).filter(|i| items.get(*i).map(|(m, _)| self.menu_enabled(*m)).unwrap_or(false))
    }

    pub fn open_menu(&mut self, x: i32, y: i32) {
        self.menu_more = false;
        self.menu_focus = None;
        self.menu_cols = 1;
        let (w, h) = self.menu_size();
        let m = self.monitor_of(R { l: x, t: y, r: x + 1, b: y + 1 });
        let e = self.px(6.0);
        self.menu = Some((x.min(m.r - w - e).max(m.l + e), y.min(m.b - h - e).max(m.t + e)));
        self.menu_since = (self.animate && !crate::ui::anim::reduced()).then(crate::ui::anim::now);
        self.menu_gone = None;
        self.menu_hl_on = Glide::at(0.0);
    }

    pub fn menu_layout(&self) -> Option<(R, Vec<(Mi, R)>)> {
        Some(self.menu_layout_of(self.menu?, self.menu_more, self.menu_cols))
    }

    /// Where a menu standing at `at` and its rows are (the list under "More" with `more`, in
    /// `cols` columns).
    fn menu_layout_of(&self, (mx, my): (i32, i32), more: bool, cols: i32) -> (R, Vec<(Mi, R)>) {
        let (w, h) = self.menu_size_of(more, cols);
        let (rh, pad, gap) = (self.px(32.0), self.px(6.0), self.px(9.0));
        let rows = self.menu_rows_of(more);
        let (deep, col) = (Self::menu_deep_of(cols, rows.len()).max(1), self.px(236.0) + self.px(4.0));
        let mut y = my + pad;
        let mut items = Vec::new();
        for (i, (m, _, _)) in rows.iter().enumerate() {
            // (the next column begins at the top again)
            let k = i as i32 / deep;
            if i as i32 % deep == 0 {
                y = my + pad;
            }
            if Self::row_sep_of(more, *m) {
                y += gap;
            }
            items.push((*m, R { l: mx + pad + k * col, t: y, r: mx + pad + k * col + self.px(236.0), b: y + rh }));
            y += rh;
        }
        (R { l: mx, t: my, r: mx + w, b: my + h }, items)
    }

    /// The menu is put away with nothing taken (a click beside it, Esc, the capture
    /// cancelled): it takes no more clicks or keys at once and fades as it stood over
    /// `MENU_OUT`. At once with less motion or when the overlay does not animate.
    fn menu_shut(&mut self) {
        if let Some(at) = self.menu.take() {
            self.menu_gone = (self.animate && !crate::ui::anim::reduced()).then(|| (crate::ui::anim::now(), at, self.menu_more, self.menu_cols));
        }
        self.menu_focus = None;
    }

    /// The menu put away and still fading: where it stands, how much of it shows, and what it
    /// was (the list under "More", its columns).
    fn menu_fading(&self) -> Option<((i32, i32), f32, bool, i32)> {
        let (since, at, more, cols) = self.menu_gone?;
        let k = crate::ui::anim::since(since).as_secs_f32() / MENU_OUT;
        (k < 1.0 && self.menu.is_none()).then(|| (at, 1.0 - crate::ui::anim::ease_out(k), more, cols))
    }

    /// How high typed text is at the current size setting.
    pub fn text_px(&self) -> f32 {
        text_px(self.width, self.scale)
    }

    /// Sets the size (1 to 30) for what is drawn next and for the selected mark.
    pub fn set_size(&mut self, v: f32) {
        let before = self.width;
        self.width = v.clamp(1.0, SIZE_MAX);
        // A selected mark larger than the slider can say (drawn on a screen with other
        // scaling): a step of the wheel or a key moves it from its own size, one up or one
        // down, and never to the slider's largest, which would make a step up a step down.
        // (A drag of the slider says a size outright.)
        let own = self.selected.and_then(|i| self.marks.get(i)).and_then(|m| m.size(self.scale));
        let size = match own {
            Some(own) if own > SIZE_MAX && !matches!(self.drag, Drag::Slider) && (v - before).abs() <= 1.5 => (own + (v - before)).max(1.0),
            _ => self.width,
        };
        self.width = size.clamp(1.0, SIZE_MAX);
        // (a drag of the slider is one change: it was remembered when the drag began)
        if self.selected.map(|i| i < self.marks.len()).unwrap_or(false) && !matches!(self.drag, Drag::Slider) {
            self.checkpoint();
        }
        if let Some(m) = self.selected.and_then(|i| self.marks.get_mut(i)) {
            m.set_size(size, self.scale);
        }
    }

    pub fn set_color(&mut self, c: u32) {
        self.color = c;
        if self.selected.map(|i| i < self.marks.len()).unwrap_or(false) {
            self.checkpoint();
        }
        if let Some(m) = self.selected.and_then(|i| self.marks.get_mut(i)) {
            m.set_color(c);
        }
    }

    /// The topmost placed mark under a point.
    pub fn mark_at(&self, x: i32, y: i32) -> Option<usize> {
        // (a generous reach: a thin line is hard to hit. With a drawing tool on, a blurred
        // area lets the click through to what is under it, or nothing could be drawn over it)
        let tol = 11.0 * self.scale;
        let through = !matches!(self.tool, Tool::None | Tool::Hide);
        (0..self.marks.len()).rev().find(|i| {
            let m = &self.marks[*i];
            !(through && matches!(m, Mark::Blur { .. } | Mark::BlurShape { .. } | Mark::Pixel { .. })) && m.hit(x as f32, y as f32, tol)
        })
    }

    /// The handle of the selected mark under a point.
    pub fn handle_at(&self, x: i32, y: i32) -> Option<(usize, usize)> {
        let idx = self.selected?;
        let tol = 9.0 * self.scale;
        let m = self.marks.get(idx)?;
        // (a lens is moved by its middle: the place it shows is only taken hold of once the
        // lens has been pulled away from it)
        let free = |w: usize| match m {
            Mark::Lens { l, t, r, b, sx, sy } if w == 4 => {
                let (cx, cy, rad) = lens_circle(*l, *t, *r, *b);
                (sx - cx).hypot(sy - cy) > rad
            }
            _ => true,
        };
        m.handles().iter().enumerate().position(|(w, (hx, hy))| free(w) && (hx - x as f32).abs() <= tol && (hy - y as f32).abs() <= tol).map(|w| (idx, w))
    }

    /// Numbers the steps 1, 2, 3 in the order they were placed (after one was removed).
    pub fn renumber(&mut self) {
        let mut next = 1;
        for m in &mut self.marks {
            if let Mark::Step { n, .. } = m {
                *n = next;
                next += 1;
            }
        }
    }

    /// Turns the text being typed into a mark on the picture.
    pub fn commit_text(&mut self) {
        if let Some((x, y, s)) = self.typing.take() {
            // (an edited mark goes back to its own place among the marks, not on top of them;
            // a callout's bubble stays where it was put)
            let old = self.editing.take();
            let bubble = match &old {
                Some((_, Mark::Callout { dx, dy, .. })) => (*dx, *dy),
                _ => self.callout_offset(x as f32, y as f32, &s),
            };
            // (a new text is one change; an edit was remembered when the text was opened)
            let fresh_text = old.is_none();
            let at = old.map(|(at, _)| at.min(self.marks.len()));
            if !s.trim().is_empty() {
                if fresh_text {
                    self.checkpoint();
                }
                let mark = self.text_mark(x as f32, y as f32, s, bubble);
                let fresh = at.is_none();
                let at = at.unwrap_or(self.marks.len());
                self.marks.insert(at, mark);
                self.selected = Some(at);
                if fresh {
                    self.settle(at);
                }
            }
        }
    }

    /// The mark the text being typed makes, of the kind in `text_kind`.
    fn text_mark(&self, x: f32, y: f32, text: String, bubble: (f32, f32)) -> Mark {
        let (color, px) = (self.color, self.text_px());
        match self.text_kind {
            1 => Mark::Callout { x, y, text, color, px, dx: bubble.0, dy: bubble.1 },
            2 => Mark::Label { x, y, text, color, px },
            _ => Mark::Text { x, y, text, color, px },
        }
    }

    /// Opens the text mark at `idx` for typing again.
    fn open_text(&mut self, idx: usize) {
        let open = match self.marks.get(idx) {
            Some(Mark::Text { x, y, text, color, px }) => Some((0, *x, *y, text.clone(), *color, *px)),
            Some(Mark::Callout { x, y, text, color, px, .. }) => Some((1, *x, *y, text.clone(), *color, *px)),
            Some(Mark::Label { x, y, text, color, px }) => Some((2, *x, *y, text.clone(), *color, *px)),
            _ => None,
        };
        if let Some((kind, tx, ty, text, color, px)) = open {
            self.checkpoint();
            self.editing = Some((idx, self.marks.remove(idx)));
            self.selected = None;
            self.born = None;
            self.color = color;
            self.width = ((px / self.scale - 10.0) / 2.4).clamp(1.0, SIZE_MAX);
            self.text_kind = kind;
            self.typing = Some((tx as i32, ty as i32, text));
        }
    }

    /// What the row beside the toolbar is to show: a tool (`Tool::None`: none, only what
    /// applies to the selected mark) and what of colours (1) and size (2) is in it. None: no
    /// row.
    fn row_want(&self) -> Option<(Tool, u8)> {
        if self.words.is_some() || self.sel.is_none() {
            None
        } else if self.row_cmd.is_some() && !self.ring_mode() {
            // (the seconds of a red command: style 8)
            Some((Tool::None, 8))
        } else if let Some(t) = self.row_peek.filter(|_| !self.ring_mode()) {
            // (a tool the pointer rested on shows its row before it is in use)
            Some((t, t.style()))
        } else if self.tool != Tool::None {
            (self.tool.count() > 1 || self.tool.style() != 0).then_some((self.tool, self.tool.style()))
        } else if let Some(m) = self.selected.and_then(|i| self.marks.get(i)) {
            let style = m.styled() as u8 | (m.sized() as u8) << 1;
            (style != 0).then_some((Tool::None, style))
        } else {
            None
        }
    }

    /// The row's parts along it (each button's offset and length, the separators) and how
    /// long it is in all.
    fn row_parts(&self, tool: Tool, style: u8) -> (Vec<(Btn, i32, i32)>, Vec<i32>, i32) {
        let k = self.row_scale();
        let (bs, cw, pad, sep) = (self.cell_of(32.0 * k), self.cell_of(24.0 * k), self.ux(5.0), self.ux(9.0));
        let mut rel = Vec::new();
        let mut seps = Vec::new();
        let mut x = pad;
        if style == 8 {
            // (now, as the command's own icon alone, then the seconds: each a stopwatch and
            // its number; under Whole page the two ways to scroll it: its own icon alone for
            // what a plain click does, and a wheel with "By hand")
            for b in chips(self.row_cmd.unwrap_or(Btn::Delay)) {
                // (no shorter than their words need at their least size)
                let least = |units: f32| self.ux(k * units).max(self.px(CHIP_LEAST * units));
                let len = match b {
                    Btn::Now | Btn::Auto | Btn::ByHand | Btn::Sound(_) => bs,
                    Btn::Back(_) => cw,
                    Btn::BackPad => least(82.0),
                    _ => least(52.0),
                };
                // (the margin stands apart from the grounds, the sound from the seconds)
                if b == Btn::BackPad || b == Btn::Sound(0) {
                    seps.push(x + sep / 2);
                    x += sep;
                }
                rel.push((b, x, len));
                x += len;
            }
            return (rel, seps, x + pad);
        }
        if tool.count() > 1 {
            for v in 0..tool.count() {
                rel.push((Btn::Var(v), x, bs));
                x += bs;
            }
        }
        if style & 1 != 0 {
            if x > pad {
                seps.push(x + sep / 2);
                x += sep;
            }
            for i in 0..COLORS.len() {
                rel.push((Btn::Color(i), x, cw));
                x += cw;
            }
            rel.push((Btn::Palette, x, cw));
            x += cw;
        }
        if style & 2 != 0 {
            if x > pad {
                seps.push(x + sep / 2);
                x += sep;
            }
            rel.push((Btn::Slider, x, self.ux(116.0 * k)));
            x += self.ux(116.0 * k);
        }
        (rel, seps, x + pad)
    }

    /// Brings what glides up to date with what is chosen: the row beside the toolbar, the
    /// tile behind the tool in use, the highlight in the menu.
    fn sync(&mut self) {
        let anim = self.animate && !crate::ui::anim::reduced();
        // A tool the pointer rests on opens its row after a moment (as on the ring), and the row
        // stays while the pointer is on it or on its way to it. Anywhere else, and on a button
        // that has no row, it is gone at once: it was only a look ahead, and a row that lingers
        // beside Copy or Save looks as if it belonged to them. The row of the tool in use then
        // comes back as any row opens.
        if !self.ring_mode() && matches!(self.drag, Drag::None) && self.menu.is_none() && !self.palette {
            let (x, y) = self.mouse;
            let over_tool = self.layout().and_then(|bar| {
                bar.items.iter().find_map(|(b, r)| match b {
                    Btn::Tool(t) if r.has(x, y) && (t.count() > 1 || t.style() != 0) => Some(*t),
                    _ => None,
                })
            });
            // (the row, and the way to it from the tool whose row it is: a slanted move from the
            // tool to the row keeps it, and so does the toolbar's own edge between its buttons;
            // a button without a row does not, wherever it lies)
            let bar = self.layout();
            let peek_btn = self.row_peek.and_then(|t| bar.as_ref().and_then(|bar| bar.items.iter().find(|(b, _)| *b == Btn::Tool(t)).map(|(_, r)| *r)));
            let on_button = bar.as_ref().map(|bar| bar.items.iter().any(|(_, r)| r.has(x, y))).unwrap_or(false);
            let on_bar = bar.as_ref().map(|bar| bar.rect.has(x, y)).unwrap_or(false);
            let m = self.px(8.0);
            let wide = |r: R| R { l: r.l - m, t: r.t - m, r: r.r + m, b: r.b + m };
            let over_row = self.row_layout().map(|r| !on_button && (on_bar || wide(r.rect).has(x, y) || peek_btn.map(|t| between(wide(t), wide(r.rect), x, y)).unwrap_or(false)));
            if self.peek_blocked.is_some() && over_tool != self.peek_blocked {
                self.peek_blocked = None;
            }
            let over_tool = over_tool.filter(|t| Some(*t) != self.peek_blocked);
            match over_tool {
                Some(t) if t == self.tool => {
                    self.bar_dwell = None;
                    self.row_peek = None;
                }
                Some(t) if self.row_peek == Some(t) => self.bar_dwell = None,
                // (with nothing animated, at once)
                Some(t) if !anim => {
                    self.row_peek = Some(t);
                    self.bar_dwell = None;
                }
                Some(t) => match self.bar_dwell {
                    Some((dt, at)) if dt == t => {
                        if crate::ui::anim::since(at).as_secs_f32() >= 0.25 {
                            self.row_peek = Some(t);
                            self.bar_dwell = None;
                        }
                    }
                    _ => self.bar_dwell = Some((t, crate::ui::anim::now())),
                },
                None => {
                    self.bar_dwell = None;
                    if !over_row.unwrap_or(false) && self.row_peek.take().is_some() {
                        // (no gliding shut, and no gliding over into the row of the tool in
                        // use: that one opens anew below)
                        self.row_open = Glide::at(0.0);
                    }
                }
            }
        }
        // The seconds of Delay capture, Record and GIF open the same way: the pointer rests on
        // the command, and they stay while it is on them or on its way to them (or, opened by a
        // click on Delay capture or its key, until the pointer goes to another button).
        // (and the two ways to scroll a whole page, under Whole page)
        if (DELAYS || BY_HAND) && !self.ring_mode() && matches!(self.drag, Drag::None) && self.menu.is_none() && self.count.is_none() {
            let (x, y) = self.mouse;
            let bar = self.layout();
            let over = bar.as_ref().and_then(|bar| bar.items.iter().find_map(|(b, r)| (chipped(*b) && r.has(x, y)).then_some(*b)));
            let on_button = bar.as_ref().map(|bar| bar.items.iter().any(|(_, r)| r.has(x, y))).unwrap_or(false);
            let on_bar = bar.as_ref().map(|bar| bar.rect.has(x, y)).unwrap_or(false);
            let owner = self.row_cmd.and_then(|c| bar.as_ref().and_then(|bar| bar.items.iter().find(|(b, _)| *b == c).or_else(|| bar.items.iter().find(|(b, _)| *b == Btn::More)).map(|(_, r)| *r)));
            let m = self.px(8.0);
            let wide = |r: R| R { l: r.l - m, t: r.t - m, r: r.r + m, b: r.b + m };
            let over_row = self.row_cmd.is_some() && self.row_layout().map(|r| !on_button && (on_bar || wide(r.rect).has(x, y) || owner.map(|t| between(wide(t), wide(r.rect), x, y)).unwrap_or(false))).unwrap_or(false);
            let was = self.row_cmd;
            match over {
                Some(b) if self.row_cmd == Some(b) => self.cmd_dwell = None,
                Some(b) if !anim => {
                    (self.row_cmd, self.cmd_sticky, self.cmd_dwell) = (Some(b), false, None);
                }
                Some(b) => match self.cmd_dwell {
                    Some((db, at)) if db == b => {
                        if crate::ui::anim::since(at).as_secs_f32() >= 0.25 {
                            (self.row_cmd, self.cmd_sticky, self.cmd_dwell) = (Some(b), false, None);
                        }
                    }
                    _ => self.cmd_dwell = Some((b, crate::ui::anim::now())),
                },
                None => {
                    self.cmd_dwell = None;
                    // (not while the keys are in them: the pointer may rest anywhere meanwhile)
                    if self.row_cmd.is_some() && !over_row && (on_button || !self.cmd_sticky) && self.chip_focus.is_none() {
                        self.row_cmd = None;
                        self.cmd_sticky = false;
                    }
                }
            }
            // (another command's seconds, or a tool's row in their place: it opens anew)
            if was != self.row_cmd {
                self.row_open = Glide::at(0.0);
                if self.row_cmd.is_none() {
                    self.chip_focus = None;
                }
            }
        }
        // The toolbar comes into being: it grows out from the point nearest the pointer; with
        // "Favourite under the pointer" it is moved along itself so the favourite is there.
        let shown = self.layout_target();
        match &shown {
            Some(bar) if !self.bar_was => {
                if self.look.fav && self.bar_pos.is_none() {
                    let rank = radial::ranked();
                    let fav = rank.iter().find_map(|n| bar.items.iter().find(|(b, _)| radial::use_name(*b) == Some(n.as_str()) && !matches!(b, Btn::Tool(_))));
                    if let Some((_, fr)) = fav {
                        self.bar_shift = if bar.vertical { self.mouse.1 - (fr.t + fr.b) / 2 } else { self.mouse.0 - (fr.l + fr.r) / 2 };
                    }
                }
                if anim {
                    if let Some(bar) = self.layout_target() {
                        let r = bar.rect;
                        let along = if bar.vertical { (self.mouse.1 - r.t).clamp(0, r.h()) } else { (self.mouse.0 - r.l).clamp(0, r.w()) };
                        self.bar_born = Some((crate::ui::anim::now(), along as f32));
                    }
                }
            }
            None => {
                self.bar_shift = 0;
            }
            _ => {}
        }
        self.bar_was = shown.is_some();
        // The highlight under the button the pointer is on glides from one to the next.
        let hovered = if matches!(self.drag, Drag::None) && self.menu.is_none() {
            let (x, y) = self.mouse;
            self.layout().and_then(|bar| bar.items.iter().find(|(_, r)| r.has(x, y)).map(|(b, r)| (*b, if bar.vertical { (r.t + r.b) as f32 / 2.0 } else { (r.l + r.r) as f32 / 2.0 })))
        } else {
            None
        };
        match hovered {
            Some((b, at)) => {
                if self.hov_on.val() < 0.04 {
                    self.hov_at = Glide::at(at);
                }
                self.hov_at.go(at, 0.14, anim);
                self.hov_on.go(1.0, HOVER_IN, anim);
                self.hov_red = matches!(b, Btn::Record | Btn::Gif | Btn::Delay | Btn::Close);
            }
            None => self.hov_on.go(0.0, HOVER_OUT, anim),
        }
        match self.row_want() {
            Some((tool, style)) => {
                let len = self.row_parts(tool, style).2 as f32;
                if self.row_open.val() <= 0.0 {
                    // (it opens at its length; only a row that is open changes its length)
                    self.row_len = Glide::at(len);
                }
                (self.row_shown, self.row_style) = (tool, style);
                self.row_len.go(len, 0.2, anim);
                self.row_open.go(1.0, 0.18, anim);
            }
            None => self.row_open.go(0.0, 0.13, anim),
        }
        if self.tool != Tool::None {
            let at = (self.ux(5.0) + self.ux(13.0) + self.tool.idx() as i32 * self.cell()) as f32;
            if self.pill_on.val() <= 0.0 {
                self.pill = Glide::at(at);
            }
            self.pill.go(at, 0.2, anim);
            self.pill_on.go(1.0, 0.12, anim);
        } else {
            self.pill_on.go(0.0, 0.12, anim);
        }
        let hot = self.menu_hot().and_then(|i| self.menu_layout().and_then(|(_, items)| items.get(i).map(|(_, r)| r.t as f32)));
        match hot {
            Some(top) => {
                if self.menu_hl_on.val() <= 0.0 {
                    self.menu_hl = Glide::at(top);
                }
                self.menu_hl.go(top, 0.1, anim);
                self.menu_hl_on.go(1.0, HOVER_IN, anim);
            }
            None => self.menu_hl_on.go(0.0, HOVER_OUT, anim),
        }
        // (and in the row beside it; the palette's opening)
        let row_hovered = if matches!(self.drag, Drag::None) && self.menu.is_none() {
            let (x, y) = self.mouse;
            let kf = self.chip_focus.filter(|_| self.row_cmd.is_some());
            self.row_layout().filter(|row| row.open > 0.6 || kf.is_some()).and_then(|row| {
                // (the choice the keys have reached, else the one under the pointer)
                let at = match kf {
                    Some(k) => row.items.get(k),
                    None => row.items.iter().find(|(b, r)| r.has(x, y) && *b != Btn::Slider),
                };
                at.map(|(_, r)| if row.vertical { (r.t + r.b) as f32 / 2.0 } else { (r.l + r.r) as f32 / 2.0 })
            })
        } else {
            None
        };
        match row_hovered {
            Some(at) => {
                if self.row_hov_on.val() < 0.04 {
                    self.row_hov_at = Glide::at(at);
                }
                self.row_hov_at.go(at, 0.14, anim);
                self.row_hov_on.go(1.0, HOVER_IN, anim);
            }
            None => self.row_hov_on.go(0.0, HOVER_OUT, anim),
        }
        self.pal_sync(anim);
    }

    /// The mark at `idx` was just drawn: it settles into its form.
    fn settle(&mut self, idx: usize) {
        self.born = (self.animate && !crate::ui::anim::reduced()).then(|| (idx, crate::ui::anim::now()));
    }

    /// A mark was removed: it fades away.
    fn fade_out(&mut self, m: Mark) {
        self.born = None;
        if self.animate && !crate::ui::anim::reduced() {
            if self.dying.len() >= DYING_MAX {
                self.dying.remove(0);
            }
            self.dying.push((m, crate::ui::anim::now()));
        }
    }

    /// A mark was selected: the colour and the size in use become its own, so that the
    /// slider starts from where the mark is (a strong blur, selected while the size stood at
    /// 1, became a weak one at the first step of the wheel).
    fn adopt(&mut self, idx: usize) {
        if let Some(m) = self.marks.get(idx) {
            if let Some(c) = m.color() {
                self.color = c;
            }
            if let Some(v) = m.size(self.scale) {
                self.width = v.round().clamp(1.0, SIZE_MAX);
            }
        }
    }

    /// Where a new callout's bubble goes when its own place (above the tip, to the right)
    /// would leave the selection: to the left of the tip, below it, or pushed back inside.
    fn callout_offset(&self, x: f32, y: f32, text: &str) -> (f32, f32) {
        let Some(s) = self.sel else { return (0.0, 0.0) };
        let px = self.text_px();
        let (l, t, w, h, _) = callout_box(x, y, text, px);
        let (sl, st, sr, sb) = (s.l as f32, s.t as f32, s.r as f32, s.b as f32);
        let mut nl = l;
        if l + w > sr {
            nl = x - px * 0.5 - w;
        }
        nl = nl.min(sr - w).max(sl);
        let mut nt = t;
        if t < st {
            nt = y + px * 0.9;
        }
        nt = nt.min(sb - h).max(st);
        ((nl - l).round(), (nt - t).round())
    }

    /// Remembers the marks as they are, before something changes them (see `history`).
    fn checkpoint(&mut self) {
        if self.history.last() != Some(&self.marks) {
            self.history.push(self.marks.clone());
            if self.history.len() > 200 {
                self.history.remove(0);
            }
        }
    }

    /// Whether there is anything to undo.
    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    /// Takes the last change back: the marks are again as they were before it.
    fn undo(&mut self) {
        if let Some(prev) = self.history.pop() {
            // (a mark that was added last fades away; anything else is simply as before)
            let added = self.marks.len() == prev.len() + 1 && self.marks[..prev.len()] == prev[..];
            let last = if added { self.marks.last().cloned() } else { None };
            // (one mark that was deleted comes back: it settles in as a new one does, unless
            // it hides something or is words, which are back at once as they were)
            let back = (prev.len() == self.marks.len() + 1)
                .then(|| self.marks.iter().zip(&prev).position(|(a, b)| a != b).unwrap_or(self.marks.len()))
                .filter(|&i| prev[i + 1..] == self.marks[i..]);
            if let Some(i) = back {
                // (no longer fading away as it comes back)
                self.dying.retain(|d| d.0 != prev[i]);
            }
            let back = back.filter(|&i| !matches!(prev[i], Mark::Blur { .. } | Mark::BlurShape { .. } | Mark::Pixel { .. } | Mark::Text { .. } | Mark::Callout { .. } | Mark::Label { .. }));
            self.marks = prev;
            self.born = None;
            if let Some(m) = last {
                self.fade_out(m);
            }
            if let Some(i) = back {
                self.settle(i);
            }
        }
        self.selected = None;
    }

    /// The row beside the toolbar (see `Row`), on the side away from the selection; while it
    /// opens it slides out from under the toolbar.
    pub fn row_layout(&self) -> Option<Row> {
        let open = self.row_open.val();
        if open <= 0.01 {
            return None;
        }
        let bar = self.layout()?;
        // (not while the toolbar turns)
        if !bar.grow.is_empty() {
            return None;
        }
        let sel = self.sel?;
        let (bs, pad, gap) = (self.cell_of(32.0 * self.row_scale()), self.ux(5.0), self.ux(6.0));
        let (rel, seps_rel, full) = self.row_parts(self.row_shown, self.row_style);
        // (the seconds: "now" stands under the command they belong to, not under the toolbar's
        // middle)
        // (the choices of a command that has no button here, opened from the list: under "More")
        let owner = if self.row_style == 8 { self.row_cmd.and_then(|c| bar.items.iter().find(|(b, _)| *b == c).or_else(|| bar.items.iter().find(|(b, _)| *b == Btn::More)).map(|(_, r)| *r)) } else { None };
        let first = rel.first().map(|(_, at, len)| at + len / 2).unwrap_or(0);
        let long = (self.row_len.val().round() as i32).max(2 * pad);
        let thick = bs + 2 * pad;
        let off = (long - full) / 2;
        let m = self.monitor_of(bar.rect);
        let e = self.ux(4.0);
        let slide = ((1.0 - open) * self.ux(8.0) as f32).round() as i32;
        let b = bar.rect;
        let (rect, items, seps): (R, Vec<(Btn, R)>, Vec<i32>) = if bar.vertical {
            let mut dir = if (b.l + b.r) / 2 >= (sel.l + sel.r) / 2 { 1 } else { -1 };
            if dir > 0 && b.r + gap + thick > m.r - e {
                dir = -1;
            } else if dir < 0 && b.l - gap - thick < m.l + e {
                dir = 1;
            }
            let x0 = if dir > 0 { b.r + gap } else { b.l - gap - thick } - dir * slide;
            // (centred on the toolbar, as it is under a lying one)
            let y0 = owner.map(|o| (o.t + o.b) / 2 - off - first).unwrap_or((b.t + b.b) / 2 - long / 2).min(m.b - long - e).max(m.t + e);
            (
                R { l: x0, t: y0, r: x0 + thick, b: y0 + long },
                rel.into_iter().map(|(bb, at, len)| (bb, R { l: x0 + pad, t: y0 + off + at, r: x0 + pad + bs, b: y0 + off + at + len })).collect(),
                seps_rel.into_iter().map(|v| y0 + off + v).collect(),
            )
        } else {
            let mut dir = if (b.t + b.b) / 2 >= (sel.t + sel.b) / 2 { 1 } else { -1 };
            if dir > 0 && b.b + gap + thick > m.b - e {
                dir = -1;
            } else if dir < 0 && b.t - gap - thick < m.t + e {
                dir = 1;
            }
            let y0 = if dir > 0 { b.b + gap } else { b.t - gap - thick } - dir * slide;
            let x0 = owner.map(|o| (o.l + o.r) / 2 - off - first).unwrap_or((b.l + b.r) / 2 - long / 2).min(m.r - long - e).max(m.l + e);
            (
                R { l: x0, t: y0, r: x0 + long, b: y0 + thick },
                rel.into_iter().map(|(bb, at, len)| (bb, R { l: x0 + off + at, t: y0 + pad, r: x0 + off + at + len, b: y0 + pad + bs })).collect(),
                seps_rel.into_iter().map(|v| x0 + off + v).collect(),
            )
        };
        // (while its length changes, only what lies inside it shows)
        let inside = |r: &R| r.l >= rect.l && r.r <= rect.r && r.t >= rect.t && r.b <= rect.b;
        let items = items.into_iter().filter(|(_, r)| inside(r)).collect();
        let seps = seps.into_iter().filter(|v| if bar.vertical { *v > rect.t && *v < rect.b } else { *v > rect.l && *v < rect.r }).collect();
        Some(Row { rect, items, seps, vertical: bar.vertical, open })
    }

    /// A button's name, for the tests.
    pub fn btn_name(&self, b: Btn) -> String {
        match b {
            Btn::Tool(t) => t.name().to_string(),
            Btn::Var(v) => format!("var{v}"),
            Btn::Color(i) => format!("color{i}"),
            Btn::Undo => "undo".to_string(),
            Btn::Close => "close".to_string(),
            _ => "other".to_string(),
        }
    }

    /// The mark the tool in use makes of a box dragged from (x1, y1) to (x2, y2).
    pub fn box_mark(&self, x1: f32, y1: f32, x2: f32, y2: f32) -> Mark {
        let (color, width) = (self.color, self.width * self.scale);
        let (l, t, r, b) = (x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2));
        match (self.tool, self.vars[self.tool.idx()]) {
            (Tool::Hide, 1) => Mark::Pixel { l, t, r, b, k: strength(self.width, self.scale) },
            (Tool::Hide, _) => Mark::Blur { l, t, r, b, k: strength(self.width, self.scale) },
            (Tool::Focus, 1) => {
                // The box marks the detail; the lens, twice as large, stands beside it where
                // the selection has room (and is pulled anywhere afterwards).
                let (sx, sy, sr) = lens_circle(l, t, r, b);
                let rad = sr * LENS_ZOOM;
                let d = sr + rad + 14.0 * self.scale;
                let s = self.sel.unwrap_or(self.bounds());
                let (sl, st, sr_, sb) = (s.l as f32, s.t as f32, s.r as f32, s.b as f32);
                let fits = |cx: f32, cy: f32| cx - rad >= sl && cx + rad <= sr_ && cy - rad >= st && cy + rad <= sb;
                let k = d * std::f32::consts::FRAC_1_SQRT_2;
                let (cx, cy) = [(d, 0.0), (-d, 0.0), (0.0, d), (0.0, -d), (k, k), (-k, k), (k, -k), (-k, -k)]
                    .into_iter()
                    .map(|(ax, ay)| (sx + ax, sy + ay))
                    .find(|(cx, cy)| fits(*cx, *cy))
                    .unwrap_or(((sx + d).min(sr_ - rad).max(sl + rad), sy.min(sb - rad).max(st + rad)));
                Mark::Lens { l: cx - rad, t: cy - rad, r: cx + rad, b: cy + rad, sx, sy }
            }
            (Tool::Focus, _) => Mark::Spot { l, t, r, b },
            (_, 0) => Mark::Rect { l, t, r, b, color, width },
            (_, v) => {
                let kind = [ShapeKind::Ellipse, ShapeKind::Filled, ShapeKind::Triangle, ShapeKind::Star, ShapeKind::Check][(v as usize - 1).min(4)];
                Mark::Shape { l, t, r, b, color, width, kind }
            }
        }
    }

    /// A blurred shape for the outline `pts` drawn by hand (smoothed); None when it is too
    /// small to hold anything.
    pub fn blur_shape(&self, pts: &[(f32, f32)]) -> Option<Mark> {
        if pts.len() < 3 {
            return None;
        }
        let mut pts = pts.to_vec();
        smooth(&mut pts);
        let (mut l, mut t, mut r, mut b) = (pts[0].0, pts[0].1, pts[0].0, pts[0].1);
        for &(x, y) in &pts {
            (l, t, r, b) = (l.min(x), t.min(y), r.max(x), b.max(y));
        }
        if r - l < 4.0 || b - t < 4.0 {
            return None;
        }
        let (w, h) = (r - l, b - t);
        let pts = pts.iter().map(|&(x, y)| ((x - l) / w, (y - t) / h)).collect();
        Some(Mark::BlurShape { l, t, r, b, k: strength(self.width, self.scale), pts })
    }

    /// The window under (x, y), taken as the area by a click on it: the capture is that
    /// window's until the area is changed (`win_shadow`).
    fn pick_win(&mut self, x: i32, y: i32) -> Option<R> {
        self.win_pick = self.win_at(x, y);
        self.win_pick
    }

    pub fn win_at(&self, x: i32, y: i32) -> Option<R> {
        self.wins.iter().copied().find(|r| r.has(x, y))
    }

    pub fn menu_enabled(&self, m: Mi) -> bool {
        if matches!(m, Mi::Ocr | Mi::Pin) && !EXTRAS {
            return false;
        }
        if m == Mi::Print && !PRINTS {
            return false;
        }
        if m == Mi::Private && !crate::ui::private::FINDS {
            return false;
        }
        if m == Mi::Edge {
            return self.shaped();
        }
        if m == Mi::Backdrop && !BACKDROPS {
            return false;
        }
        if matches!(m, Mi::Scroll | Mi::Record | Mi::Gif | Mi::Delay) && !self.live_ok() {
            return false;
        }
        if m == Mi::Delay && !DELAYS {
            return false;
        }
        // (a picture marked up again is the area: the whole screen is not on offer)
        if m == Mi::Full && self.frame_locked() {
            return false;
        }
        matches!(m, Mi::Full | Mi::Cancel) || self.sel.is_some()
    }

    pub fn menu_pick(&mut self, m: Mi) -> Action {
        // (with words read, Copy copies all of them, as Enter does)
        if m == Mi::Copy && self.words.is_some() {
            return if self.take_picked() { Action::TextPicked } else { Action::None };
        }
        self.drop_words();
        match m {
            Mi::Copy => return Action::Copy,
            Mi::Save => return Action::Save,
            Mi::Print => return Action::Print,
            Mi::Private => return self.private_action(),
            Mi::Pdf => return Action::SavePdf,
            Mi::Ocr => return Action::Ocr,
            Mi::Pin => return Action::Pin,
            Mi::Record => return Action::Record,
            Mi::Gif => return Action::Gif,
            Mi::Scroll => return Action::Scroll,
            Mi::Cancel => return Action::Close,
            Mi::Full if self.frame_locked() => {}
            Mi::Full => {
                let (x, y) = self.mouse;
                self.sel = Some(self.monitor_of(R { l: x, t: y, r: x + 1, b: y + 1 }));
                self.shape = None;
            }
            Mi::Clear => {
                // (a picture marked up again keeps its frame: only what was drawn goes)
                if !self.frame_locked() {
                    self.sel = None;
                    self.shape = None;
                }
                self.marks.clear();
                self.history.clear();
                self.selected = None;
            }
            Mi::Edge => {
                let next = (crate::config::get().cut_edge.min(2) + 1) % 3;
                crate::config::update(|c| c.cut_edge = next);
            }
            Mi::Backdrop => self.backdrop_toggle(),
            // (as its button: the seconds open, here at "More", and wait for a choice)
            Mi::Delay => self.delay_open(),
        }
        Action::None
    }

    pub fn cursor(&self) -> Cursor {
        let (x, y) = self.mouse;
        if let Some((_, items)) = self.menu_layout() {
            let on = items.iter().any(|(m, r)| r.has(x, y) && self.menu_enabled(*m));
            return if on { Cursor::Hand } else { Cursor::Arrow };
        }
        if self.words.is_some() && (self.pick_from.is_some() || self.sel.map(|s| s.has(x, y)).unwrap_or(false)) {
            return Cursor::IBeam;
        }
        if self.ring_live() && matches!(self.drag, Drag::None) && (self.on_ring(x, y) || self.ring.as_ref().map(|r| r.pressed).unwrap_or(false)) {
            return Cursor::Arrow;
        }
        match self.drag {
            Drag::Move { .. } => return Cursor::Move,
            Drag::Resize { mask, .. } => return Self::size_cursor(mask),
            Drag::New { .. } | Drag::Lasso | Drag::Arrow | Drag::Blur { .. } | Drag::Pen | Drag::Handle { .. } => return Cursor::Cross,
            Drag::Mark { .. } | Drag::Bar { .. } => return Cursor::Move,
            Drag::Reshape { .. } => return Cursor::Hand,
            Drag::Slider => return Cursor::Hand,
            Drag::None => {}
        }
        if matches!(self.pal_drag, Some(_)) {
            return Cursor::Hand;
        }
        if let Some(p) = self.palette_parts() {
            if p.rect.has(x, y) {
                return if p.hit(x, y).is_some() { Cursor::Hand } else { Cursor::Arrow };
            }
        }
        if self.dropping() {
            return Cursor::Dropper;
        }
        let (btn, on_bar) = self.bar_hit(x, y);
        if btn.is_some() {
            return Cursor::Hand;
        }
        if on_bar {
            return if self.on_row(x, y) { Cursor::Arrow } else { Cursor::Move };
        }
        let locked = self.frame_locked();
        if let Some(s) = self.sel {
            if self.label_rect(s).0.has(x, y) {
                return if locked { Cursor::Arrow } else { Cursor::Move };
            }
            if self.line_at(x, y).is_some() && !self.on_handle(s, x, y) {
                return Cursor::Hand;
            }
            let m = self.edge_hit(s, x, y);
            if m != 0 && !locked {
                return Self::size_cursor(m);
            }
            if s.has(x, y) {
                // A handle of the selected mark, or a mark that a drag would move.
                if self.handle_at(x, y).is_some() {
                    return Cursor::Hand;
                }
                if let Some(idx) = self.mark_at(x, y) {
                    let large = matches!(self.marks[idx], Mark::Blur { .. } | Mark::BlurShape { .. } | Mark::Pixel { .. });
                    if !large || matches!(self.tool, Tool::None | Tool::Hide) {
                        // (a hand on both systems: the Mac's move pointer is an open hand,
                        // while Windows' is four small arrows that say much less)
                        return if cfg!(windows) { Cursor::Hand } else { Cursor::Move };
                    }
                }
                return match self.tool {
                    Tool::None if locked => Cursor::Arrow,
                    Tool::None => Cursor::Move,
                    Tool::Text => Cursor::IBeam,
                    Tool::Step => Cursor::Hand,
                    _ => Cursor::Cross,
                };
            }
            if !self.marks.is_empty() || locked {
                return Cursor::Arrow;
            }
        }
        Cursor::Cross
    }

    pub fn size_cursor(mask: u8) -> Cursor {
        match mask {
            5 | 10 => Cursor::SizeNWSE,
            6 | 9 => Cursor::SizeNESW,
            1 | 2 => Cursor::SizeWE,
            _ => Cursor::SizeNS,
        }
    }


    pub fn down(&mut self, x: i32, y: i32) -> Action {
        self.commit_text();
        if let Some((_, items)) = self.menu_layout() {
            // A click picks an item or, anywhere else, just closes the menu (on "More" too:
            // the second click on it puts its list away).
            let hit = items.into_iter().find(|(_, r)| r.has(x, y)).map(|(m, _)| m);
            // (the "›" at the end of a row that has choices opens them)
            let choices = hit.and_then(|m| self.more_choices(m)).filter(|_| self.menu_layout().map(|(r, _)| x >= r.r - self.px(34.0)).unwrap_or(false));
            if let Some(b) = choices {
                self.more_chips(b);
                return Action::None;
            }
            return match hit {
                Some(m) if self.menu_enabled(m) => self.menu_take(m),
                _ => {
                    self.menu_shut();
                    Action::None
                }
            };
        }
        if self.palette {
            if let Some(a) = self.palette_down(x, y) {
                return a;
            }
        }
        let (btn, on_bar) = self.bar_hit(x, y);
        if let Some(b) = btn {
            return self.click(b);
        }
        if on_bar {
            if self.on_row(x, y) {
                return Action::None;
            }
            if let Some(bar) = self.layout() {
                self.drag = Drag::Bar { dx: x - bar.rect.l, dy: y - bar.rect.t };
            }
            return Action::None;
        }
        // A picture marked up again: its frame is the picture's and stays as it is. It is not
        // moved by its label or by a drag inside it, not resized by its edges, and no new area
        // is drawn beside it.
        let locked = self.frame_locked();
        if let Some(s) = self.sel {
            if self.label_rect(s).0.has(x, y) {
                if locked {
                    return Action::None;
                }
                self.move_marks = self.marks.clone();
                self.drag = Drag::Move { mx: x, my: y, orig: s };
                return Action::None;
            }
            // The line of a freeform area, with no tool in use: taken hold of, it is pulled
            // into a new shape. (Where it runs along the frame, the line comes first; the
            // round handles still resize.)
            if let Some(at) = self.line_at(x, y).filter(|_| !self.on_handle(s, x, y)) {
                if let Some(orig) = self.outline() {
                    self.drag = Drag::Reshape { mx: x, my: y, at, orig };
                    return Action::None;
                }
            }
            let m = self.edge_hit(s, x, y);
            if m != 0 && !locked {
                self.drag = Drag::Resize { mask: m, orig: s };
                return Action::None;
            }
            // A handle of the selected mark comes first: it turns or resizes that mark.
            if let Some((idx, which)) = self.handle_at(x, y) {
                self.checkpoint();
                self.drag = Drag::Handle { idx, which };
                return Action::None;
            }
            // A click on a placed mark selects it and a drag moves it, whichever tool is on, so
            // an earlier arrow can be put right after a later one was drawn. (A blurred area is
            // large: it only catches the click with no tool or its own tool, or nothing could
            // be drawn over it.)
            if s.has(x, y) {
                if let Some(idx) = self.mark_at(x, y) {
                    let large = matches!(self.marks[idx], Mark::Blur { .. } | Mark::BlurShape { .. } | Mark::Pixel { .. });
                    if !large || matches!(self.tool, Tool::None | Tool::Hide) {
                        // With the text tool, a plain click on text opens it for typing again
                        // (when the button is let go: a drag moves it, as any other mark).
                        if self.tool == Tool::Text && matches!(self.marks[idx], Mark::Text { .. } | Mark::Callout { .. } | Mark::Label { .. }) {
                            self.edit_click = Some((idx, x, y));
                        }
                        self.checkpoint();
                        self.selected = Some(idx);
                        self.adopt(idx);
                        self.drag_orig = Some(self.marks[idx].clone());
                        self.drag = Drag::Mark { idx, mx: x, my: y };
                        return Action::None;
                    }
                }
            }
            self.selected = None;
            if s.has(x, y) {
                let var = self.vars[self.tool.idx()];
                match self.tool {
                    Tool::Step => {
                        // One click places the next number.
                        let n = self.marks.iter().filter(|m| matches!(m, Mark::Step { .. })).count() as u32 + 1;
                        self.checkpoint();
                        self.marks.push(Mark::Step { x: x as f32, y: y as f32, n, color: self.color, r: step_r(self.width, self.scale) });
                        self.selected = Some(self.marks.len() - 1);
                        self.settle(self.marks.len() - 1);
                    }
                    Tool::Text => {
                        // (text: the click marks the middle of the first line's left end; a
                        // callout: the tip of its tail)
                        self.text_kind = var.min(2);
                        let th = text::measure_px("Ag", self.text_px()).1;
                        self.typing = Some(if self.text_kind == 1 { (x, y, String::new()) } else { (x, y - th / 2, String::new()) });
                    }
                    Tool::Hide if var == 2 => {
                        // (a shape to blur, drawn by hand as with the pen)
                        self.cur_pen = Some(vec![(x as f32, y as f32)]);
                        self.drag = Drag::Pen;
                    }
                    Tool::Shape | Tool::Hide | Tool::Focus => {
                        self.cur_blur = Some(R { l: x, t: y, r: x, b: y });
                        self.drag = Drag::Blur { ax: x, ay: y };
                    }
                    Tool::Arrow => {
                        let (fx, fy) = (x as f32, y as f32);
                        let mut a = Arrow::new(fx, fy, fx, fy, self.color, self.width * self.scale);
                        a.heads = [1, 2, 0][var.min(2) as usize];
                        self.cur = Some(a);
                        self.drag = Drag::Arrow;
                    }
                    Tool::Pen => {
                        self.cur_pen = Some(vec![(x as f32, y as f32)]);
                        self.drag = Drag::Pen;
                    }
                    Tool::None if locked => {}
                    Tool::None => {
                        // (what is drawn on the picture travels with the frame)
                        self.move_marks = self.marks.clone();
                        self.drag = Drag::Move { mx: x, my: y, orig: s };
                    }
                }
                return Action::None;
            }
            if !self.marks.is_empty() || locked {
                return Action::None;
            }
        }
        // (a new selection: what was done in the one before is not undone into this one)
        self.history.clear();
        self.dying.clear();
        self.shape = None;
        self.sel = Some(R { l: x, t: y, r: x, b: y });
        if self.lasso_on() {
            // (drawn by hand around what is wanted)
            self.lasso = vec![(x as f32, y as f32)];
            self.lasso_corners = vec![0];
            self.lasso_anchor = None;
            self.drag = Drag::Lasso;
        } else {
            self.drag = Drag::New { ax: x, ay: y };
        }
        Action::None
    }

    pub fn moved(&mut self, x: i32, y: i32) {
        let bd = self.bounds();
        let cx = x.clamp(bd.l, bd.r);
        let cy = y.clamp(bd.t, bd.b);
        match self.drag {
            Drag::None => {}
            Drag::New { ax, ay } => {
                self.sel = Some(R { l: ax, t: ay, r: cx, b: cy }.norm());
            }
            Drag::Reshape { mx, my, at, ref orig } => {
                let reach = PULL_REACH * self.scale;
                let mut pts = pulled(orig, at, (x - mx) as f32, (y - my) as f32, reach);
                for p in &mut pts {
                    *p = (p.0.clamp(bd.l as f32, bd.r as f32), p.1.clamp(bd.t as f32, bd.b as f32));
                }
                self.lasso = pts;
                self.lasso_to_sel();
                self.lasso.clear();
            }
            Drag::Lasso => {
                let q = (cx as f32, cy as f32);
                match (self.shift, self.lasso_anchor) {
                    // Shift held: one straight piece from where it went down to the pointer.
                    (true, at) => {
                        let at = at.unwrap_or(self.lasso.len().saturating_sub(1));
                        self.lasso_anchor = Some(at);
                        self.lasso.truncate(at + 1);
                        if !self.lasso_corners.contains(&at) {
                            self.lasso_corners.push(at);
                        }
                        self.lasso.push(q);
                        self.lasso_to_sel();
                    }
                    // Shift let go: the straight piece stays, its end a corner, and the line is
                    // free again from there.
                    (false, Some(_)) => {
                        self.lasso_anchor = None;
                        self.lasso_corners.push(self.lasso.len() - 1);
                    }
                    (false, None) => {
                        if self.lasso.last().map(|l| (l.0 - q.0).hypot(l.1 - q.1) >= LASSO_STEP).unwrap_or(true) {
                            self.lasso.push(q);
                            self.lasso_to_sel();
                        }
                    }
                }
            }
            Drag::Move { mx, my, orig } => {
                let dx = (x - mx).clamp(bd.l - orig.l, bd.r - orig.r);
                let dy = (y - my).clamp(bd.t - orig.t, bd.b - orig.b);
                self.sel = Some(R { l: orig.l + dx, t: orig.t + dy, r: orig.r + dx, b: orig.b + dy });
                let mut marks = self.move_marks.clone();
                for m in &mut marks {
                    m.translate(dx as f32, dy as f32);
                }
                self.marks = marks;
            }
            Drag::Resize { mask, orig } => {
                let mut s = orig;
                if mask & 1 != 0 {
                    s.l = cx;
                }
                if mask & 2 != 0 {
                    s.r = cx;
                }
                if mask & 4 != 0 {
                    s.t = cy;
                }
                if mask & 8 != 0 {
                    s.b = cy;
                }
                self.sel = Some(s.norm());
            }
            Drag::Blur { ax, ay } => {
                let (ex, ey) = self.drag_end(ax, ay);
                self.cur_blur = Some(R { l: ax, t: ay, r: ex, b: ey }.norm());
            }
            Drag::Arrow => {
                let shift = self.shift;
                if let (Some(a), Some(s)) = (self.cur.as_mut(), self.sel) {
                    a.x2 = x.clamp(s.l, s.r) as f32;
                    a.y2 = y.clamp(s.t, s.b) as f32;
                    if shift {
                        // (to every 45 degrees)
                        let (dx, dy) = (a.x2 - a.x1, a.y2 - a.y1);
                        let step = std::f32::consts::FRAC_PI_4;
                        let ang = (dy.atan2(dx) / step).round() * step;
                        // (as far that way as the selection lets it: cut at the edge, each of
                        // its ends for itself, it left the angle)
                        let (ux, uy) = (ang.cos(), ang.sin());
                        let room = |u: f32, from: f32, lo: f32, hi: f32| {
                            if u > 0.001 {
                                (hi - from) / u
                            } else if u < -0.001 {
                                (lo - from) / u
                            } else {
                                f32::MAX
                            }
                        };
                        let len = dx.hypot(dy).min(room(ux, a.x1, s.l as f32, s.r as f32)).min(room(uy, a.y1, s.t as f32, s.b as f32)).max(0.0);
                        a.x2 = a.x1 + len * ux;
                        a.y2 = a.y1 + len * uy;
                    }
                }
            }
            Drag::Pen => {
                let shift = self.shift;
                if let (Some(p), Some(s)) = (self.cur_pen.as_mut(), self.sel) {
                    let q = (x.clamp(s.l, s.r) as f32, y.clamp(s.t, s.b) as f32);
                    if shift {
                        // (a straight line from where it began)
                        p.truncate(1);
                        p.push(q);
                    } else if p.last().map(|l| (l.0 - q.0).hypot(l.1 - q.1) >= 1.5).unwrap_or(true) {
                        p.push(q);
                    }
                }
            }
            Drag::Bar { dx, dy } => {
                // Near a side of the selection the bar sticks to it (upright at the left and
                // the right); away from all of them it follows the mouse, lying down.
                let was = (self.bar_side, self.bar_pos.is_some());
                let shown = self.layout();
                match self.side_near(x, y) {
                    Some(side) => {
                        self.bar_side = Some(side);
                        self.bar_pos = None;
                    }
                    None => {
                        // (it was upright: held by its grip from here on)
                        let (dx, dy) = if shown.as_ref().map(|b| b.vertical).unwrap_or(false) {
                            let held = (self.px(12.0), self.px(20.0));
                            self.drag = Drag::Bar { dx: held.0, dy: held.1 };
                            held
                        } else {
                            (dx, dy)
                        };
                        self.bar_side = None;
                        self.bar_pos = Some((x - dx, y - dy, false));
                    }
                }
                if was != (self.bar_side, self.bar_pos.is_some()) && self.animate && !crate::ui::anim::reduced() {
                    // (a turn takes longer than a glide)
                    let turns = self.layout_target().map(|b| b.vertical) != shown.as_ref().map(|b| b.vertical);
                    self.bar_from = shown.map(|b| (b, crate::ui::anim::now(), if turns { BAR_TURN } else { BAR_GLIDE }));
                }
            }
            Drag::Slider => {
                if let Some(r) = self.row_layout().and_then(|b| b.items.into_iter().find(|(b, _)| *b == Btn::Slider).map(|(_, r)| r)) {
                    let pad = self.px(10.0);
                    // (lying down it grows to the right, standing up it grows downwards)
                    let f = if r.h() > r.w() {
                        (y - r.t - pad) as f32 / (r.h() - 2 * pad).max(1) as f32
                    } else {
                        (x - r.l - pad) as f32 / (r.w() - 2 * pad).max(1) as f32
                    };
                    self.set_size((1.0 + f.clamp(0.0, 1.0) * (SIZE_MAX - 1.0)).round());
                }
            }
            Drag::Mark { idx, mx, my } => {
                // The mark follows the mouse but stays inside the selection.
                if let (Some(orig), Some(s)) = (self.drag_orig.clone(), self.sel) {
                    let (l, t, r, b) = orig.bbox();
                    let dx = ((x - mx) as f32).clamp((s.l as f32 - l).min(0.0), (s.r as f32 - r).max(0.0));
                    let dy = ((y - my) as f32).clamp((s.t as f32 - t).min(0.0), (s.b as f32 - b).max(0.0));
                    let mut m = orig.clone();
                    m.translate(dx, dy);
                    // (a lens is pulled away from the place it shows: that place stays)
                    if let (Mark::Lens { sx, sy, .. }, Mark::Lens { sx: ox, sy: oy, .. }) = (&mut m, &orig) {
                        (*sx, *sy) = (*ox, *oy);
                    }
                    if let Some(slot) = self.marks.get_mut(idx) {
                        *slot = m;
                    }
                }
            }
            Drag::Handle { idx, which } => {
                if let (Some(m), Some(s)) = (self.marks.get_mut(idx), self.sel) {
                    m.set_handle(which, x.clamp(s.l, s.r) as f32, y.clamp(s.t, s.b) as f32);
                }
            }
        }
    }

    pub fn up(&mut self) {
        // The side the toolbar was left on is remembered for the next capture (left away from
        // every side, it goes back to choosing its own place next time).
        if matches!(self.drag, Drag::Bar { .. }) {
            let side = self.bar_side.map(Side::saved).unwrap_or(0);
            if crate::config::get().bar_side != side {
                crate::config::update(|c| c.bar_side = side);
            }
        }
        // The text tool was pressed on a text and let go on the spot: it opens for typing.
        if let (Drag::Mark { idx, mx, my }, Some((at, _, _))) = (&self.drag, self.edit_click.take()) {
            let near = self.px(3.0);
            if *idx == at && (self.mouse.0 - mx).abs() <= near && (self.mouse.1 - my).abs() <= near {
                self.open_text(at);
            }
        }
        match self.drag {
            Drag::New { .. } | Drag::Resize { .. } => {
                if let Some(s) = self.sel {
                    if s.w() < 3 || s.h() < 3 {
                        if let Drag::Resize { orig, .. } = self.drag {
                            // (resized to nothing: the frame is as it was, with everything
                            // drawn on it. It used to go, and the marks with it, for good.)
                            self.sel = Some(orig);
                        } else {
                            // A plain click: take the window under the mouse, if there is one.
                            self.sel = self.pick_win(self.mouse.0, self.mouse.1);
                            self.shape = None;
                            self.marks.clear();
                            self.history.clear();
                            self.selected = None;
                        }
                    }
                }
            }
            Drag::Lasso => {
                let mut pts = std::mem::take(&mut self.lasso);
                let small = self.sel.map(|s| s.w() < 3 || s.h() < 3).unwrap_or(true);
                if small || pts.len() < 3 {
                    // A plain click (or a scribble too small to hold anything): take the window
                    // under the mouse, as a click does without Alt.
                    self.sel = self.pick_win(self.mouse.0, self.mouse.1);
                    self.shape = None;
                    self.marks.clear();
                    self.history.clear();
                    self.selected = None;
                } else {
                    // Evened and smoothed between the corners (the straight pieces keep their
                    // ends; with none, round where it began and ended too), then with a point
                    // every few pixels, so that a pull bends a straight piece too.
                    let mut corners = std::mem::take(&mut self.lasso_corners);
                    if let Some(at) = self.lasso_anchor.take() {
                        corners.push(at);
                    }
                    pts = calm_line(&pts, &corners, LASSO_EVEN * self.scale.max(1.0), true);
                    self.lasso = dense(&pts, 3.0 * self.scale.max(1.0));
                    self.lasso_to_sel();
                    self.lasso.clear();
                }
            }
            Drag::Blur { ax, ay } => {
                if let Some(b) = self.cur_blur.take() {
                    if b.w() >= 4 && b.h() >= 4 {
                        let (ex, ey) = self.drag_end(ax, ay);
                        self.checkpoint();
                        self.marks.push(self.box_mark(ax as f32, ay as f32, ex as f32, ey as f32));
                        self.selected = Some(self.marks.len() - 1);
                        self.settle(self.marks.len() - 1);
                    }
                }
            }
            Drag::Arrow => {
                if let Some(a) = self.cur.take() {
                    let (dx, dy) = (a.x2 - a.x1, a.y2 - a.y1);
                    if dx * dx + dy * dy >= 36.0 {
                        self.checkpoint();
                        self.marks.push(Mark::Arrow(a));
                        self.selected = Some(self.marks.len() - 1);
                        self.settle(self.marks.len() - 1);
                    }
                }
            }
            Drag::Pen => {
                if let Some(mut pts) = self.cur_pen.take() {
                    let len: f32 = pts.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
                    if self.tool == Tool::Hide {
                        if let Some(m) = self.blur_shape(&pts) {
                            self.checkpoint();
                            self.marks.push(m);
                            self.selected = Some(self.marks.len() - 1);
                            self.settle(self.marks.len() - 1);
                        }
                    } else if len >= 6.0 {
                        smooth(&mut pts);
                        let marker = self.vars[Tool::Pen.idx()] == 1;
                        self.checkpoint();
                        self.marks.push(Mark::Pen { pts, color: self.color, width: self.width * self.scale, marker });
                        self.settle(self.marks.len() - 1);
                    }
                }
            }
            _ => {}
        }
        // (the frame was moved with everything on it: what undo goes back to moves too)
        if let (Drag::Move { orig, .. }, Some(s)) = (&self.drag, self.sel) {
            let (dx, dy) = ((s.l - orig.l) as f32, (s.t - orig.t) as f32);
            for m in self.history.iter_mut().flatten() {
                m.translate(dx, dy);
            }
        }
        // (a press on a mark that moved nothing is not a change)
        if matches!(self.drag, Drag::Mark { .. } | Drag::Handle { .. } | Drag::Slider) && self.history.last() == Some(&self.marks) {
            self.history.pop();
        }
        self.cur = None;
        self.cur_pen = None;
        self.cur_blur = None;
        self.drag_orig = None;
        self.drag = Drag::None;
    }

    pub fn click(&mut self, b: Btn) -> Action {
        // (what is used most can come first: "Most used nearest the pointer")
        if !matches!(b, Btn::Var(_) | Btn::Color(_) | Btn::Slider | Btn::Palette | Btn::Close) && !(matches!(b, Btn::Tool(t) if t == self.tool)) {
            self.count_use(b);
        }
        match b {
            // A second click on the tool in use switches it off again.
            Btn::Tool(t) => {
                self.row_peek = None;
                self.bar_dwell = None;
                self.peek_blocked = Some(t);
                self.tool = if self.tool == t { Tool::None } else { t };
                self.palette = false;
                // (the size chosen for the pen must not change the blur drawn before it)
                self.selected = None;
            }
            // A variant: the tool draws it from now on (and at the next capture). What is
            // already drawn stays as it is, also the mark that is selected.
            Btn::Var(v) => {
                self.row_peek = None;
                let t = self.row_shown;
                if t != Tool::None && v < t.count() {
                    self.vars[t.idx()] = v;
                    self.tool = t;
                    if crate::config::get().vars != self.vars {
                        let vars = self.vars;
                        crate::config::update(|c| c.vars = vars);
                    }
                }
            }
            Btn::Scroll => return Action::Scroll,
            // The colour is for what is drawn next, and for the selected mark.
            Btn::Color(i) => {
                self.set_color(COLORS[i]);
                // (a colour from the row of a tool the pointer rested on puts that tool in use)
                if let Some(t) = self.row_peek.take() {
                    self.tool = t;
                    self.selected = None;
                }
            }
            Btn::Slider => {
                // (the size from the row of a tool the pointer rested on puts that tool in use)
                if let Some(t) = self.row_peek.take() {
                    self.tool = t;
                    self.selected = None;
                }
                if self.selected.map(|i| i < self.marks.len()).unwrap_or(false) {
                    self.checkpoint();
                }
                self.drag = Drag::Slider;
                let (x, y) = self.mouse;
                self.moved(x, y);
            }
            Btn::Undo => self.undo(),
            Btn::Copy => return Action::Copy,
            Btn::Save => return Action::Save,
            Btn::Print => return Action::Print,
            Btn::Private => return self.private_action(),
            Btn::Pdf => return Action::SavePdf,
            Btn::Ocr => return Action::Ocr,
            Btn::Pin => return Action::Pin,
            Btn::Record => return Action::Record,
            Btn::Gif => return Action::Gif,
            // The stopwatch never captures: it opens its seconds and keeps them open.
            Btn::Delay => self.delay_open(),
            Btn::Now => {
                return match self.chips_of() {
                    Some(Btn::Delay) => Action::Retake,
                    Some(Btn::Record) => {
                        self.count_use(Btn::Record);
                        Action::Record
                    }
                    Some(Btn::Gif) => {
                        self.count_use(Btn::Gif);
                        Action::Gif
                    }
                    _ => Action::None,
                }
            }
            Btn::Secs(n) => {
                if let Some(src) = self.chips_of() {
                    self.count_ask = Some((src, n));
                    return Action::Count;
                }
            }
            // The two ways to take a whole page: scrolled for the user, or by the user.
            Btn::Auto | Btn::ByHand => {
                if self.chips_of() == Some(Btn::Scroll) {
                    self.count_use(Btn::Scroll);
                    return if b == Btn::ByHand && BY_HAND { Action::ScrollHand } else { Action::Scroll };
                }
            }
            // Backdrop: on with the choice used last, or off again; a ground picked from its
            // choices; the next margin. None of them takes the picture: the overlay shows it.
            Btn::Backdrop => self.backdrop_toggle(),
            Btn::Back(k) => self.backdrop_pick(k),
            Btn::BackPad => self.backdrop_pad_next(),
            // The sound of the recording: on or off, and the choices stay open.
            Btn::Sound(i) => crate::ui::settings::toggle_rec_sound(i),
            Btn::Palette => self.palette = !self.palette,
            Btn::More => self.open_more(),
            Btn::Close => return Action::Close,
        }
        Action::None
    }

    /// The red command whose seconds are open, on the ring or in the toolbar's row.
    pub fn chips_of(&self) -> Option<Btn> {
        match self.ring.as_ref().filter(|r| r.closing_is_none()) {
            Some(r) => r.opts.as_ref().and_then(|o| o.cmd),
            None => self.row_cmd,
        }
    }

    /// The keys reach choice `k` of the choices that stand open (in the toolbar's row, or on
    /// the ring): what Left, Right and Enter go on from.
    fn chips_focus(&mut self, k: usize) {
        if let Some(r) = self.ring.as_mut().filter(|r| r.closing_is_none()) {
            r.focus_chip(k, self.mouse, self.animate && !crate::ui::anim::reduced());
        } else if self.row_cmd.is_some() {
            (self.chip_focus, self.chip_origin) = (Some(k), self.mouse);
        }
    }

    /// Opens the seconds of Delay capture and keeps them open (a click on it, or its key):
    /// on the ring, opened first if it is away, or in the toolbar's row.
    pub fn delay_open(&mut self) {
        if !DELAYS || self.sel.is_none() || self.count.is_some() {
            return;
        }
        if self.ring_mode() {
            if !self.ring_live() {
                let (x, y) = self.mouse;
                let s = self.sel.unwrap_or(R { l: x, t: y, r: x, b: y });
                let at = if s.has(x, y) { (x, y) } else { ((s.l + s.r) / 2, (s.t + s.b) / 2) };
                self.open_ring(at.0, at.1);
            }
            self.ring_secs(Btn::Delay, true);
        } else {
            self.row_peek = None;
            if self.row_cmd != Some(Btn::Delay) {
                self.row_open = Glide::at(0.0);
            }
            (self.row_cmd, self.cmd_sticky, self.cmd_dwell) = (Some(Btn::Delay), true, None);
        }
    }

    /// How large the row beside the toolbar is drawn against the toolbar itself: with
    /// "Graduated sizes" a step smaller.
    pub fn row_scale(&self) -> f32 {
        if self.look.grad { 0.82 } else { 1.0 }
    }

    /// Where a drag that began at (ax, ay) has reached: the mouse, kept inside the selection;
    /// with Shift, as far to the side as up or down (a square, a circle).
    fn drag_end(&self, ax: i32, ay: i32) -> (i32, i32) {
        match self.sel {
            Some(s) => {
                let (ex, ey) = (self.mouse.0.clamp(s.l, s.r), self.mouse.1.clamp(s.t, s.b));
                if self.shift {
                    let d = (ex - ax).abs().min((ey - ay).abs());
                    (ax + d * (ex - ax).signum(), ay + d * (ey - ay).signum())
                } else {
                    (ex, ey)
                }
            }
            None => (ax, ay),
        }
    }

    /// The screen the round menu stands on: the one it was last opened on (at the pointer),
    /// or before it has opened, the one the pointer is on. Its size, where it goes, where its
    /// options turn to and what is hit are all worked out on this one screen.
    pub fn ring_monitor(&self) -> R {
        let (x, y) = self.ring_at.unwrap_or(self.mouse);
        self.monitor_of(R { l: x, t: y, r: x + 1, b: y + 1 })
    }

    /// The monitor the selection is on, in overlay coordinates: the one that holds most of
    /// it, or the nearest one when it lies on none.
    pub fn monitor_of(&self, s: R) -> R {
        let area = |m: &R| ((s.r.min(m.r) - s.l.max(m.l)).max(0) as i64) * ((s.b.min(m.b) - s.t.max(m.t)).max(0) as i64);
        let far = |m: &R| {
            let dx = (m.l - s.r).max(s.l - m.r).max(0) as i64;
            let dy = (m.t - s.b).max(s.t - m.b).max(0) as i64;
            dx * dx + dy * dy
        };
        let best = self.monitors.iter().max_by_key(|m| area(m)).filter(|m| area(m) > 0);
        best.or_else(|| self.monitors.iter().min_by_key(|m| far(m))).copied().unwrap_or_else(|| self.bounds())
    }


    /// The toolbar and where it goes.
    ///
    /// It lies under the selection, or above it when there is no room below. When the selection
    /// leaves no room above or below, the bar stands upright beside it instead: on the right, or
    /// on the left when the selection reaches the right edge of the screen. Only when no side
    /// has room does it lie inside the selection, at the bottom. Dragged by hand, it stays where
    /// it was put, in the direction it had.
    pub fn layout(&self) -> Option<Bar> {
        let to = self.layout_target()?;
        let Some((from, since, time)) = &self.bar_from else { return Some(to) };
        let t = crate::ui::anim::since(since).as_secs_f32() / time;
        if t >= 1.0 || from.items.len() != to.items.len() {
            return Some(to);
        }
        let ease = crate::ui::anim::ease_in_out;
        if from.vertical == to.vertical {
            // A glide: every part between where it was and where it goes, arriving a little
            // past its place and settling back.
            let k = settle(t, 0.9);
            let mix = |a: i32, b: i32| a + ((b - a) as f32 * k).round() as i32;
            let between = |a: R, b: R| R { l: mix(a.l, b.l), t: mix(a.t, b.t), r: mix(a.r, b.r), b: mix(a.b, b.b) };
            return Some(Bar {
                rect: between(from.rect, to.rect),
                items: from.items.iter().zip(&to.items).map(|((_, a), (btn, b))| (*btn, between(*a, *b))).collect(),
                seps: from.seps.iter().zip(&to.seps).map(|(a, b)| mix(*a, *b)).collect(),
                vertical: to.vertical,
                grow: Vec::new(),
            });
        }
        // A turn: the bar folds up along its length into a small puck while its items shrink
        // away, the puck travels to the new place, and there it unfolds in the other direction,
        // its items popping back in one after the other from the grip's end.
        let fold = ease(t / 0.5); // 0 to 1 over the first half
        let open = ((t - 0.38) / 0.62).clamp(0.0, 1.0); // 0 to 1 from a little before the middle
        let unfold = settle(open, 0.7);
        let mid = |r: R| ((r.l + r.r) as f32 / 2.0, (r.t + r.b) as f32 / 2.0);
        let (c0, c1) = (mid(from.rect), mid(to.rect));
        let go = ease(t);
        let c = (c0.0 + (c1.0 - c0.0) * go, c0.1 + (c1.1 - c0.1) * go);
        let (long0, thick) = if from.vertical { (from.rect.h() as f32, from.rect.w() as f32) } else { (from.rect.w() as f32, from.rect.h() as f32) };
        let long1 = if to.vertical { to.rect.h() as f32 } else { to.rect.w() as f32 };
        // (along the old direction it shrinks to the puck; along the new one it grows from it)
        let old_len = long0 + (thick - long0) * fold;
        let new_len = thick + (long1 - thick) * unfold;
        let (w, h) = if to.vertical { (old_len, new_len) } else { (new_len, old_len) };
        let rect = R { l: (c.0 - w / 2.0).round() as i32, t: (c.1 - h / 2.0).round() as i32, r: (c.0 + w / 2.0).round() as i32, b: (c.1 + h / 2.0).round() as i32 };
        // The items of the old direction until the puck is closed, then those of the new one:
        // each keeps its share of the way along the bar as that shortens or lengthens.
        let closing = open <= 0.0;
        let (src, src_rect, len, full, upright) = if closing { (&from.items, from.rect, old_len, long0, from.vertical) } else { (&to.items, to.rect, new_len, long1, to.vertical) };
        let sc = mid(src_rect);
        let squeeze = ((len - thick) / (full - thick).max(1.0)).clamp(0.0, 1.2);
        let n = src.len() as f32;
        let mut grow = Vec::with_capacity(src.len());
        let items = src
            .iter()
            .enumerate()
            .map(|(i, (btn, r))| {
                let m = mid(*r);
                let g = if closing {
                    1.0 - ease(t / 0.3)
                } else {
                    // (a wave from the grip's end to the far end)
                    settle((open - 0.12 - 0.5 * i as f32 / n) / 0.36, 1.4).max(0.0)
                };
                grow.push(g);
                let (mx, my) = if upright { (c.0, c.1 + (m.1 - sc.1) * squeeze) } else { (c.0 + (m.0 - sc.0) * squeeze, c.1) };
                let (hw, hh) = (r.w() as f32 / 2.0, r.h() as f32 / 2.0);
                (*btn, R { l: (mx - hw).round() as i32, t: (my - hh).round() as i32, r: (mx + hw).round() as i32, b: (my + hh).round() as i32 })
            })
            .collect();
        Some(Bar { rect, items, seps: Vec::new(), vertical: upright, grow })
    }

    /// The capture was cancelled (Close, Esc, a right-click on nothing, Cancel in the menu):
    /// it leaves the way it came, in `LEAVE` seconds. The menu goes back the way it opened (a
    /// ring folds its arcs and its bands back in, the toolbar draws back to the point nearest
    /// the pointer) in the overlay's own picture, and the system's window fades the whole of
    /// it out meanwhile (`leave_veil`: the frame, the handles and the dimming go with it),
    /// lets the mouse through to what is under it and hears nothing; once `left`, it closes.
    /// False: nothing moves here (less motion was asked for, the window gives no frames, a
    /// countdown runs), and the window closes at once, as it always did. Only for a capture
    /// that was cancelled: whatever does something (Copy, Save, Pin, a recording) closes at once.
    pub fn leave(&mut self) -> bool {
        if self.leaving.is_some() {
            return true;
        }
        if !self.animate || crate::ui::anim::reduced() || self.count.is_some() {
            return false;
        }
        // (an open menu fades as it stood, as the palette does (O03); the toolbar stands where
        // it was going)
        self.menu_shut();
        self.menu_more = false;
        self.palette = false;
        self.ring_hint = None;
        self.bar_from = None;
        self.bar_dwell = None;
        self.cmd_dwell = None;
        self.drag = Drag::None;
        self.ring_leave();
        let along = self.layout_target().map(|bar| if bar.vertical { (self.mouse.1 - bar.rect.t).clamp(0, bar.rect.h()) } else { (self.mouse.0 - bar.rect.l).clamp(0, bar.rect.w()) }).unwrap_or(0);
        self.leaving = Some((crate::ui::anim::now(), along as f32));
        self.inval = Some(self.bounds());
        true
    }

    /// Whether it is leaving (`leave`).
    #[cfg_attr(not(windows), allow(dead_code))] // (the Mac's window does not ask yet)
    pub fn leaving(&self) -> bool {
        self.leaving.is_some()
    }

    /// How far it has left, 0 to 1 (0 while it is not leaving).
    fn leave_q(&self) -> f32 {
        self.leaving.map(|(since, _)| (crate::ui::anim::since(since).as_secs_f32() / LEAVE).clamp(0.0, 1.0)).unwrap_or(0.0)
    }

    /// How much of the overlay's window shows while it leaves, 1 to 0: slowly at first, then
    /// faster, as things do that go. (1 while it is not leaving.)
    pub fn leave_veil(&self) -> f32 {
        let q = self.leave_q();
        1.0 - q * q
    }

    /// It has left: the window closes now.
    pub fn left(&self) -> bool {
        self.leaving.is_some() && self.leave_q() >= 1.0
    }

    /// While the toolbar comes into being or draws back: how far into its coming it is (s)
    /// and the point along it that it grows from. Leaving runs the coming backwards.
    fn bar_grows(&self, bar: &Bar) -> Option<(f32, f32, bool)> {
        if let Some((_, o)) = self.leaving {
            return Some((BAR_BACK * (1.0 - self.leave_q()), o, true));
        }
        self.bar_born.map(|(s, o)| (crate::ui::anim::since(s).as_secs_f32(), o, false)).filter(|(t, _, _)| *t < 0.45 && bar.grow.is_empty())
    }

    /// True while something is moving (the toolbar gliding, its row opening, a mark settling
    /// or fading, the menu opening): the window then calls `tick` for every frame.
    pub fn animating(&self) -> bool {
        let within = |since: Option<std::time::Instant>, time: f32| since.map(|s| crate::ui::anim::since(s).as_secs_f32() < time).unwrap_or(false);
        self.bar_from.as_ref().map(|(_, since, time)| crate::ui::anim::since(since).as_secs_f32() < *time).unwrap_or(false)
            || [&self.row_open, &self.row_len, &self.pill, &self.pill_on, &self.menu_hl, &self.menu_hl_on].iter().any(|g| g.busy())
            || within(self.born.map(|b| b.1), POP)
            || self.dying.iter().any(|d| within(Some(d.1), FADE))
            || within(self.menu_since, MENU_IN + 0.2)
            || self.menu_fading().is_some()
            || self.ring.as_ref().map(|r| r.busy()).unwrap_or(false)
            || self.hov_at.busy()
            || self.hov_on.busy()
            || within(self.bar_born.map(|b| b.0), 0.45)
            || self.row_hov_at.busy()
            || self.row_hov_on.busy()
            || within(self.palette_since, 0.2)
            || self.pal_busy()
            || self.bar_dwell.is_some()
            || self.cmd_dwell.is_some()
            || (self.row_beat.get().is_some() && self.row_cmd.is_some())
            || self.count.is_some()
            || self.leaving.is_some()
    }

    /// One frame of whatever is moving.
    pub fn tick(&mut self) {
        if self.bar_from.is_some() && !self.bar_from.as_ref().map(|(_, since, time)| crate::ui::anim::since(since).as_secs_f32() < *time).unwrap_or(false) {
            self.bar_from = None;
        }
        if self.born.map(|b| crate::ui::anim::since(b.1).as_secs_f32() >= POP).unwrap_or(false) {
            self.born = None;
        }
        self.dying.retain(|d| crate::ui::anim::since(d.1).as_secs_f32() < FADE);
        if self.menu_gone.is_some() && self.menu_fading().is_none() {
            self.menu_gone = None;
        }
        self.ring_tick();
        self.refresh();
    }

    /// The side of the selection whose band the point is in, if the toolbar has room there:
    /// the nearest one when two bands meet at a corner.
    fn side_near(&self, x: i32, y: i32) -> Option<Side> {
        let sel = self.sel?;
        let (long, thick) = self.bar_size();
        let (gap, reach, inside) = (self.ux(10.0), self.ux(18.0), self.ux(8.0));
        let along = self.ux(24.0);
        let mut best: Option<(i32, Side)> = None;
        for side in [Side::Below, Side::Above, Side::Right, Side::Left] {
            if self.side_place(side, sel, long, thick).is_none() {
                continue;
            }
            // How far the point is from the side's line, outwards; and whether it is beside it.
            let (out, beside) = match side {
                Side::Below => (y - sel.b, x >= sel.l - along && x <= sel.r + along),
                Side::Above => (sel.t - y, x >= sel.l - along && x <= sel.r + along),
                Side::Right => (x - sel.r, y >= sel.t - along && y <= sel.b + along),
                Side::Left => (sel.l - x, y >= sel.t - along && y <= sel.b + along),
            };
            if beside && out >= -inside && out <= gap + thick + reach {
                let d = (out - gap - thick / 2).abs();
                if best.map(|(b, _)| d < b).unwrap_or(true) {
                    best = Some((d, side));
                }
            }
        }
        best.map(|(_, s)| s)
    }

    /// The toolbar's groups of buttons, with a separator between each two. On a screen too
    /// small for all of them (`compact`), the commands that send the picture somewhere, Copy
    /// and Save apart, give their places to one button, "More", which lists them.
    fn groups(&self) -> Vec<Vec<Btn>> {
        let mut g = self.groups_all();
        if self.compact() {
            if let Some(out) = g.get_mut(2) {
                // (the three in red stay too, side by side, where the short toolbar still fits
                // its screen with them at the size chosen; else Delay capture alone of them)
                let trio = self.trio_stays();
                out.retain(|b| Self::stays(*b, trio));
                out.push(Btn::More);
            }
        }
        g
    }

    /// How long a toolbar of these groups is.
    fn bar_long(&self, groups: &[Vec<Btn>]) -> i32 {
        let (bs, pad, sep) = (self.cell(), self.ux(5.0), self.ux(9.0));
        let n: usize = groups.iter().map(|g| g.len()).sum();
        pad + self.ux(13.0) + n as i32 * bs + (groups.len() as i32 - 1) * sep + pad
    }

    /// Whether the whole toolbar is too long for the selection's screen both lying and
    /// upright, 8 units kept free at each end: 1280 by 720 at 200 %, say. It used to be laid
    /// out all the same, with its last buttons (Close among them) beyond the screen's edge.
    fn compact(&self) -> bool {
        if self.words.is_some() {
            return false;
        }
        let Some(sel) = self.sel else { return false };
        let m = self.monitor_of(sel);
        // (at the size chosen, before any fitting: `ui` fits to the outcome of this)
        let need = Self::bar_px(&self.groups_all(), self.want_ui(), self.scale) + 16.0 * self.scale;
        need > m.w() as f32 && need > m.h() as f32
    }

    /// Every group of the toolbar, as it is where there is room for all of it.
    fn groups_all(&self) -> Vec<Vec<Btn>> {
        let mut out = if EXTRAS {
            vec![Btn::Copy, Btn::Save, Btn::Print, Btn::Pdf, Btn::Ocr, Btn::Pin, Btn::Backdrop, Btn::Scroll, Btn::Delay, Btn::Record, Btn::Gif]
        } else {
            vec![Btn::Copy, Btn::Save, Btn::Print, Btn::Pdf, Btn::Scroll, Btn::Delay, Btn::Record, Btn::Gif]
        };
        if !PRINTS {
            out.retain(|b| *b != Btn::Print);
        }
        if !DELAYS {
            out.retain(|b| *b != Btn::Delay);
        }
        if !BACKDROPS {
            out.retain(|b| *b != Btn::Backdrop);
        }
        if !self.live_ok() {
            out.retain(|b| !matches!(b, Btn::Scroll | Btn::Delay | Btn::Record | Btn::Gif));
        }
        // ("Most used first": the most used of them at the front)
        let out = match &self.rank_made_up {
            Some(rank) => radial::by_rank(out, rank),
            None => radial::by_use(out, self.look.order),
        };
        // (hiding private details sits with the tools: it lays blurs, as the blur tool does)
        let edit = if crate::ui::private::FINDS { vec![Btn::Private, Btn::Undo] } else { vec![Btn::Undo] };
        vec![Tool::ALL.iter().map(|t| Btn::Tool(*t)).collect(), edit, out, vec![Btn::Close]]
    }

    /// How long and how thick the toolbar is.
    fn bar_size(&self) -> (i32, i32) {
        (self.bar_long(&self.groups()), self.cell() + 2 * self.ux(5.0))
    }

    /// Where the toolbar stands at a side of the selection (its corner, and whether upright),
    /// centred on that side and kept on the screen; None when it has no room there.
    fn side_place(&self, side: Side, sel: R, long: i32, thick: i32) -> Option<(i32, i32, bool)> {
        let m = self.monitor_of(sel);
        let (edge, gap) = (self.ux(8.0), self.ux(10.0));
        let hx = ((sel.l + sel.r) / 2 - long / 2).min(m.r - long - edge).max(m.l + edge);
        let vy = ((sel.t + sel.b) / 2 - long / 2).min(m.b - long - edge).max(m.t + edge);
        let fits_upright = long + 2 * edge <= m.b - m.t;
        // (lying down it must fit across the screen: on a narrow screen at 200 % its last
        // buttons were off the screen)
        let fits_lying = long + 2 * edge <= m.r - m.l;
        match side {
            Side::Below => (fits_lying && sel.b + gap + thick <= m.b - edge).then_some((hx, sel.b + gap, false)),
            Side::Above => (fits_lying && sel.t - gap - thick >= m.t + edge).then_some((hx, sel.t - gap - thick, false)),
            Side::Right => (fits_upright && sel.r + gap + thick <= m.r - edge).then_some((sel.r + gap, vy, true)),
            Side::Left => (fits_upright && sel.l - gap - thick >= m.l + edge).then_some((sel.l - gap - thick, vy, true)),
        }
    }

    /// Where the toolbar is going (see `layout`, which also glides it there).
    fn layout_target(&self) -> Option<Bar> {
        let sel = self.sel?;
        // (the round menu takes the toolbar's place)
        if self.ring_mode() {
            return None;
        }
        // (opened to copy text: nothing to choose until the words are read, so no toolbar; and
        // with words read, none either: a drag over them copies them, Enter copies all)
        if self.text || self.words.is_some() {
            return None;
        }
        if matches!(self.drag, Drag::New { .. } | Drag::Lasso | Drag::Reshape { .. } | Drag::Move { .. } | Drag::Resize { .. }) {
            return None;
        }
        let bs = self.cell();
        let pad = self.ux(5.0);
        let sep = self.ux(9.0);
        let gap = self.ux(10.0);
        let groups = self.groups();
        // Along the bar: every button's offset and length, and the offsets of the separators.
        let mut rel: Vec<(Btn, i32, i32)> = Vec::new();
        let mut seps_rel = Vec::new();
        // (room at the near end for the grip the bar is dragged by)
        let mut x = pad + self.ux(13.0);
        for (gi, g) in groups.iter().enumerate() {
            if gi > 0 {
                seps_rel.push(x + sep / 2);
                x += sep;
            }
            for b in g.iter() {
                rel.push((*b, x, bs));
                x += bs;
            }
        }
        let long = x + pad;
        let thick = bs + 2 * pad;

        let m = self.monitor_of(sel);
        let edge = self.ux(8.0);
        let (bx, by, vertical) = match self.bar_pos {
            Some((x, y, vertical)) => {
                let b = self.bounds();
                let (w, h) = if vertical { (thick, long) } else { (long, thick) };
                (x.min(b.r - w).max(b.l), y.min(b.b - h).max(b.t), vertical)
            }
            None => {
                // The side it was put on by hand, when it has room there; otherwise its own
                // choice: below, above, right, left; and inside at the bottom when no side has
                // room. Centred on the selection and kept on the screen.
                let own = [Side::Below, Side::Above, Side::Right, Side::Left];
                let wanted = self.bar_side.and_then(|s| self.side_place(s, sel, long, thick));
                match wanted.or_else(|| own.into_iter().find_map(|s| self.side_place(s, sel, long, thick))) {
                    Some(place) => place,
                    None => {
                        let hx = ((sel.l + sel.r) / 2 - long / 2).min(m.r - long - edge).max(m.l + edge);
                        (hx, sel.b - gap - thick, false)
                    }
                }
            }
        };
        let (bw, bh) = if vertical { (thick, long) } else { (long, thick) };
        // (moved along itself so that the favourite is under the pointer, kept on the screen)
        let (bx, by) = if self.bar_shift == 0 || self.bar_pos.is_some() {
            (bx, by)
        } else if vertical {
            (bx, (by + self.bar_shift).min(m.b - bh - edge).max(m.t + edge))
        } else {
            ((bx + self.bar_shift).min(m.r - bw - edge).max(m.l + edge), by)
        };
        Some(Bar {
            rect: R { l: bx, t: by, r: bx + bw, b: by + bh },
            items: rel
                .into_iter()
                .map(|(b, at, len)| {
                    let r = if vertical {
                        R { l: bx + pad, t: by + at, r: bx + pad + bs, b: by + at + len }
                    } else {
                        R { l: bx + at, t: by + pad, r: bx + at + len, b: by + pad + bs }
                    };
                    (b, r)
                })
                .collect(),
            seps: seps_rel.into_iter().map(|v| if vertical { by + v } else { bx + v }).collect(),
            vertical,
            grow: Vec::new(),
        })
    }

    /// The label with the selection's size (and the move sign), and where it sits: above the
    /// top-left corner, or just inside it at the top of the screen.
    pub fn label_rect(&self, s: R) -> (R, String) {
        let txt = if self.words.is_some() {
            "Drag over the text to copy it · Enter copies all".to_string()
        } else if self.text {
            format!("Text in {} × {}", s.w(), s.h())
        } else {
            // (a picture marked up again that is shown smaller: the size it has and is copied at)
            let (w, h) = self.out_size().unwrap_or((s.w(), s.h()));
            format!("{w} × {h}")
        };
        let (tw, th) = text::measure(&txt, Font::Small, self.scale);
        // (the move sign before the size; not on a locked frame, which the label does not move)
        let (pw, ph) = (tw + self.px(if self.frame_locked() { 18.0 } else { 36.0 }), th + 2 * self.px(5.0));
        let mut y = s.t - ph - self.px(9.0);
        if y < self.monitor_of(s).t + self.px(4.0) {
            y = s.t + self.px(9.0);
        }
        // (kept on its screen: a narrow selection at the right edge pushed it off)
        let m = self.monitor_of(s);
        let x = s.l.min(m.r - pw).max(m.l);
        // (and clear of a toolbar that stands above the selection: just inside, then)
        if let Some(bar) = self.layout_target() {
            let b = bar.rect;
            if !(x + pw <= b.l || b.r <= x || y + ph <= b.t || b.b <= y) {
                y = s.t + self.px(9.0);
            }
        }
        // (and on its screen from top to bottom: a thin selection at the bottom edge put it under)
        let y = y.min(m.b - ph).max(m.t);
        (R { l: x, t: y, r: x + pw, b: y + ph }, txt)
    }

    /// Moves the frame by (dx, dy), with everything drawn on it, as far as the screen allows.
    pub fn nudge(&mut self, dx: i32, dy: i32) {
        let Some(s) = self.sel else { return };
        let b = self.bounds();
        let dx = dx.clamp(b.l - s.l, b.r - s.r);
        let dy = dy.clamp(b.t - s.t, b.b - s.b);
        self.sel = Some(R { l: s.l + dx, t: s.t + dy, r: s.r + dx, b: s.b + dy });
        for m in self.marks.iter_mut().chain(self.history.iter_mut().flatten()) {
            m.translate(dx as f32, dy as f32);
        }
    }

    /// Where the row of the toolbar `bar` lies when one is open, as long as the toolbar: under
    /// it (or beside it), on the side away from the selection, as `row_layout` puts it.
    fn row_band(&self, bar: &Bar) -> R {
        let (pad, gap) = (self.ux(5.0), self.ux(6.0));
        let thick = self.cell_of(32.0 * self.row_scale()) + 2 * pad;
        let (b, m, e) = (bar.rect, self.monitor_of(bar.rect), self.ux(4.0));
        let sel = self.sel.unwrap_or(b);
        if bar.vertical {
            let mut dir = if (b.l + b.r) / 2 >= (sel.l + sel.r) / 2 { 1 } else { -1 };
            if dir > 0 && b.r + gap + thick > m.r - e {
                dir = -1;
            } else if dir < 0 && b.l - gap - thick < m.l + e {
                dir = 1;
            }
            let x0 = if dir > 0 { b.r + gap } else { b.l - gap - thick };
            R { l: x0, t: b.t, r: x0 + thick, b: b.b }
        } else {
            let mut dir = if (b.t + b.b) / 2 >= (sel.t + sel.b) / 2 { 1 } else { -1 };
            if dir > 0 && b.b + gap + thick > m.b - e {
                dir = -1;
            } else if dir < 0 && b.t - gap - thick < m.t + e {
                dir = 1;
            }
            let y0 = if dir > 0 { b.b + gap } else { b.t - gap - thick };
            R { l: b.l, t: y0, r: b.r, b: y0 + thick }
        }
    }

    /// The name of what the pointer is on, on the toolbar or its row (or what a refused
    /// command says): its words and where its pill stands. Always one line: the pill is as
    /// wide as its words measure, wider than a button where it must be, centred on the button
    /// and kept on the screen. It stands clear of the toolbar and of the place of its row,
    /// also before a row has opened there: a toolbar button's name stands on the toolbar's
    /// other side, away from the row, so it never moves when the row slides out; a row
    /// button's name beyond the row (with the row above the toolbar it stood under the
    /// toolbar, and a toolbar button's name with no room under a low toolbar moved when a
    /// row opened).
    pub fn bar_tip(&self) -> Option<(String, R)> {
        let bar = self.layout().filter(|_| self.count.is_none() && self.leaving.is_none())?;
        let r = bar.rect;
        let sliding = matches!(self.drag, Drag::Slider);
        let hover = if sliding {
            Some(Btn::Slider)
        } else if matches!(self.drag, Drag::None) && self.menu.is_none() {
            self.bar_hit(self.mouse.0, self.mouse.1).0
        } else {
            None
        };
        // (no tooltip for the palette's button while the palette is open: it would lie
        // over it)
        let hover = hover.filter(|b| !(*b == Btn::Palette && self.palette));
        let b = self.warned.or(hover)?;
        let txt = if self.warned == Some(b) {
            "Marks are not kept in this. Click again to go on without them".to_string()
        } else if sliding {
            format!("Size {}", self.width as i32)
        } else {
            let txt = crate::ui::keys(self.tip(b));
            match b {
                Btn::Tool(t) => format_tool_tip(t, self.vars[t.idx()], &txt),
                Btn::Var(v) => format_tool_tip(self.row_shown, v, &txt),
                _ => txt,
            }
        };
        if txt.is_empty() {
            return None;
        }
        let (pw, ph) = self.pill_size(&txt);
        let at = |x: i32, y: i32| Some((txt.clone(), R { l: x, t: y, r: x + pw, b: y + ph }));
        // (a warning about a command in the list under "More": beside its row there,
        // since the toolbar has no button for it)
        let listed = (self.warned == Some(b) && self.more_open())
            .then(|| self.menu_layout())
            .flatten()
            .and_then(|(list, items)| mi_of(b).and_then(|mi| items.into_iter().find(|(m, _)| *m == mi)).map(|(_, rr)| (list, rr)));
        if let Some((list, rr)) = listed {
            let m = self.monitor_of(list);
            let mut tx = list.r + self.px(8.0);
            if tx + pw > m.r - self.px(4.0) {
                tx = list.l - self.px(8.0) - pw;
            }
            let ty = ((rr.t + rr.b) / 2 - ph / 2).min(m.b - ph - self.px(4.0)).max(m.t + self.px(4.0));
            return at(tx.max(m.l + self.px(4.0)), ty);
        }
        let row = self.row_layout();
        let in_row = row.as_ref().and_then(|rw| rw.items.iter().find(|(bb, _)| *bb == b).map(|(_, r)| *r));
        let br = in_row.or_else(|| bar.items.iter().find(|(bb, _)| *bb == b).map(|(_, r)| *r)).unwrap_or(r);
        // Clear of the toolbar and of its row: of where a row is and of where one opens (for
        // every button alike, whether a row is open or not, so that no name moves when one
        // slides out and all names stand on one side). A button of the toolbar itself has its
        // name on the side away from the row, right beside the toolbar, where the row never
        // comes; a button of the row has it beyond the row. Where the screen has no room
        // there, the other of the two; never on the toolbar or on the row. The same with the
        // row above the toolbar or below it, and left or right of an upright one.
        let rb = self.row_band(&bar);
        let rw = row.as_ref().map(|x| x.rect).unwrap_or(rb);
        let u = R { l: r.l.min(rb.l).min(rw.l), t: r.t.min(rb.t).min(rw.t), r: r.r.max(rb.r).max(rw.r), b: r.b.max(rb.b).max(rw.b) };
        let m = self.monitor_of(r);
        let (gap, e) = (self.px(8.0), self.px(4.0));
        let upright = bar.vertical;
        let row_after = if upright { rb.l > r.l } else { rb.t > r.t };
        // (across the toolbar: the name's size, the room, the toolbar and all that is kept clear)
        let (size, lo, hi, r0, r1, u0, u1) = if upright { (pw, m.l + e, m.r - e - pw, r.l, r.r, u.l, u.r) } else { (ph, m.t + e, m.b - e - ph, r.t, r.b, u.t, u.b) };
        let away = if row_after { r0 - gap - size } else { r1 + gap };
        let beyond = if row_after { u1 + gap } else { u0 - gap - size };
        let order = if in_row.is_none() { [away, beyond] } else { [beyond, away] };
        let across = order.into_iter().find(|v| *v >= lo && *v <= hi).unwrap_or(order[0].clamp(lo, hi.max(lo)));
        if upright {
            at(across, ((br.t + br.b) / 2 - ph / 2).min(m.b - ph - e).max(m.t + e))
        } else {
            at(((br.l + br.r) / 2 - pw / 2).min(m.r - pw - e).max(m.l + e), across)
        }
    }

    /// A small glass pill with text; returns where the text goes.
    pub fn pill(&self, pm: &mut PixmapMut, txt: &str, x: i32, y: i32) -> (i32, i32) {
        let (w, h) = (self.shot.w as usize, self.shot.h as usize);
        let (tw, th) = text::measure(txt, Font::Small, self.scale);
        let (px_, py_) = (self.px(9.0), self.px(5.0));
        let (pw, ph) = (tw + 2 * px_, th + 2 * py_);
        let bd = glass::backdrop(pm.as_ref().data(), w, h, x, y, pw, ph);
        glass::panel(pm, bd.as_ref(), x as f32, y as f32, pw as f32, ph as f32, 7.0 * self.scale, self.scale * 0.5, 160);
        (x + px_, y + py_)
    }

    pub fn pill_size(&self, txt: &str) -> (i32, i32) {
        let (tw, th) = text::measure(txt, Font::Small, self.scale);
        (tw + 2 * self.px(9.0), th + 2 * self.px(5.0))
    }

    /// Before anything is selected, the window under the mouse lights up: a click takes it.
    pub fn hover_win(&self) -> Option<R> {
        if self.sel.is_none() && matches!(self.drag, Drag::None) && self.menu.is_none() {
            self.win_at(self.mouse.0, self.mouse.1)
        } else {
            None
        }
    }

    /// What decides the look while the mouse only moves: the lit window and the hovered items.
    pub fn hover_key(&self) -> (Option<R>, Option<Btn>, Option<usize>) {
        let (x, y) = self.mouse;
        let item = self.menu_layout().and_then(|(_, items)| items.iter().position(|(_, r)| r.has(x, y)));
        (self.hover_win(), if self.menu.is_none() { self.bar_hit(x, y).0 } else { None }, item)
    }

    /// The part of the screen that everything drawn over the dimmed picture fits in.
    pub fn extent(&self) -> Option<R> {
        let mut e: Option<R> = None;
        let mut add = |r: R, m: i32| {
            let r = R { l: r.l - m, t: r.t - m, r: r.r + m, b: r.b + m };
            e = Some(match e {
                Some(x) => R { l: x.l.min(r.l), t: x.t.min(r.t), r: x.r.max(r.r), b: x.b.max(r.b) },
                None => r,
            });
        };
        // (the guide lines cross the whole screen)
        if self.guides() {
            add(self.bounds(), 0);
        }
        if let Some(s) = self.sel {
            add(s, self.px(130.0)); // handles, and the size label beside it
            if self.words.is_some() {
                add(self.label_rect(s).0, self.px(30.0)); // (a long label over a narrow selection)
            }
        } else if let Some(hv) = self.hover_win() {
            add(hv, self.px(6.0));
        }
        if let Some(bar) = self.layout() {
            // its shadow and its tooltip: under a lying bar, beside a standing one (and wide)
            add(bar.rect, self.px(if bar.vertical { 440.0 } else { 120.0 }));
        }
        if let Some((r, _)) = self.menu_layout() {
            add(r, self.px(50.0));
        }
        if let Some((at, _, more, cols)) = self.menu_fading() {
            add(self.menu_layout_of(at, more, cols).0, self.px(50.0));
        }
        if let Some(r) = self.pal_extent() {
            add(r, 0);
        }
        if let Some(row) = self.row_layout() {
            add(row.rect, self.px(60.0));
        }
        if let Some(r) = self.ring_extent() {
            add(r, 0);
        }
        if let Some(r) = self.ring_hint_rect() {
            add(r, self.px(40.0));
        }
        if let Some(r) = self.back_extent() {
            add(r, 2);
        }
        e
    }

    /// Where the hint that a right-click brings the round menu back stands: centred where the
    /// ring was, kept on the screen.
    pub fn ring_hint_rect(&self) -> Option<R> {
        let (x, y) = self.ring_hint?;
        let (w, h) = self.pill_size(radial::RING_BACK);
        let b = self.bounds();
        let l = (x - w / 2).clamp(b.l, (b.r - w).max(b.l));
        let t = (y - h / 2).clamp(b.t, (b.b - h).max(b.t));
        Some(R { l, t, r: l + w, b: t + h })
    }

    /// Redraws only the part that changed (what was drawn before, and what is drawn now), so
    /// dragging stays smooth on large screens.
    ///
    /// This only notes the part as needing paint (the window picks it up with `take_inval`).
    /// The drawing itself happens when the system asks the window to paint, once the mouse
    /// messages are dealt with: a fast mouse sends many moves between two frames, and drawing
    /// for each of them made resizing stutter.
    pub fn refresh(&mut self) {
        self.sync();
        self.prev_key = self.hover_key();
        if let Some(d) = self.dirty() {
            self.inval = Some(match self.inval {
                Some(a) => R { l: a.l.min(d.l), t: a.t.min(d.t), r: a.r.max(d.r), b: a.b.max(d.b) },
                None => d,
            });
        }
    }

    /// The selection went to a monitor with another scaling: the toolbar, the handles and
    /// the marks drawn from now on are sized for it. Marks already drawn stay as they are
    /// (they are pixels of the picture). The whole window is painted again.
    pub fn set_scale(&mut self, scale: f32) {
        if !(0.5..=8.0).contains(&scale) || (self.scale - scale).abs() < 0.01 {
            return;
        }
        self.scale = scale;
        self.bar_from = None;
        // (an open ring is laid out again for this scaling, kept on its screen; with a tool's
        // options open it opens with them again, the colours over them still open: they were
        // lost, the colours left open with nothing drawn)
        if let Some((x, y, opts)) = self.ring.as_ref().filter(|r| r.closing_is_none()).map(|r| (r.cx, r.cy, r.opts.is_some())) {
            self.ring = None;
            if opts {
                self.reopen_ring(x, y);
            } else {
                self.palette = false;
                self.open_ring(x, y);
            }
        }
        // (the selected mark's size is said anew in this scaling's steps: the next step of the
        // wheel starts from the mark as it is, and a step up makes it larger)
        if let Some(i) = self.selected.filter(|i| *i < self.marks.len()) {
            self.adopt(i);
        }
        self.inval = Some(self.bounds());
    }

    /// The part of the window that needs painting since the last call, if any.
    pub fn take_inval(&mut self) -> Option<R> {
        self.inval.take()
    }


    /// Dashed lines across the screen through the pointer, with a gap around it so that the
    /// pointer itself stays clear: light dashes on a dark line, to show on any background.
    /// The colour of the screen (as it was captured) at a point of the overlay.
    pub fn color_at(&self, x: i32, y: i32) -> Option<u32> {
        if x < 0 || y < 0 || x >= self.shot.w || y >= self.shot.h {
            return None;
        }
        let i = ((y * self.shot.w + x) * 4) as usize;
        let p = self.shot.px.get(i..i + 3)?;
        Some((p[2] as u32) << 16 | (p[1] as u32) << 8 | p[0] as u32)
    }

    /// The magnifier beside the pointer while an area is chosen: the pixels around the pointer,
    /// large, with the one under it framed; under them where that pixel is on the screen and
    /// its colour (C copies it). It keeps to the screen the pointer is on.
    fn draw_loupe(&self, pm: &mut PixmapMut, labels: &mut Vec<(String, i32, i32, Font, u32)>) {
        let (mx, my) = self.mouse;
        let Some(rgb) = self.color_at(mx, my) else { return };
        let sc = self.scale;
        const N: i32 = 15;
        let cell = self.px(8.0).max(4);
        let pad = self.px(8.0);
        let grid = N * cell;
        let (lw, lh) = (grid + 2 * pad, grid + 2 * pad + self.px(40.0));
        let m = self.monitor_of(R { l: mx, t: my, r: mx + 1, b: my + 1 });
        let off = self.px(24.0);
        let mut x = mx + off;
        if x + lw > m.r {
            x = mx - off - lw;
        }
        let mut y = my + off;
        if y + lh > m.b {
            y = my - off - lh;
        }
        let (x, y) = (x.max(m.l), y.max(m.t));
        let (w, h) = (self.shot.w as usize, self.shot.h as usize);
        let bd = glass::backdrop(pm.as_ref().data(), w, h, x, y, lw, lh);
        glass::panel(pm, bd.as_ref(), x as f32, y as f32, lw as f32, lh as f32, 10.0 * sc, sc, 190);
        // The pixels, each a square; outside the screen they stay dark.
        let (gx, gy) = (x + pad, y + pad);
        for j in 0..N {
            for i in 0..N {
                let c = self.color_at(mx - N / 2 + i, my - N / 2 + j).unwrap_or(0x101010);
                fill_rect(pm, (gx + i * cell) as f32, (gy + j * cell) as f32, cell as f32, cell as f32, c, 255);
            }
        }
        stroke_rrect(pm, gx as f32 - 0.5, gy as f32 - 0.5, grid as f32 + 1.0, grid as f32 + 1.0, 0.01, 1.0, 0xffffff, 60);
        // The pixel under the pointer: framed black and white, to show on any colour.
        let (cx, cy) = ((gx + (N / 2) * cell) as f32, (gy + (N / 2) * cell) as f32);
        let t = sc.round().max(1.0);
        stroke_rrect(pm, cx - t, cy - t, cell as f32 + 2.0 * t, cell as f32 + 2.0 * t, 0.01, t, 0x000000, 200);
        stroke_rrect(pm, cx, cy, cell as f32, cell as f32, 0.01, t, 0xffffff, 230);
        // Under it: where the pixel is, and its colour.
        let line_h = text::measure("Ag", Font::Small, sc).1;
        let ty = gy + grid + self.px(7.0);
        // (on a Mac in points from the corner of this screen, as macOS's own tools say it; on
        // Windows in pixels of the desktop)
        #[cfg(target_os = "macos")]
        let at = format!("{}, {}", ((mx + self.shot.x) as f32 / sc).round() as i32, ((my + self.shot.y) as f32 / sc).round() as i32);
        #[cfg(not(target_os = "macos"))]
        let at = format!("{}, {}", mx + self.shot.x, my + self.shot.y);
        labels.push((at, gx, ty, Font::Small, ink()));
        let hex = format!("#{:06X}", rgb);
        let (hw, _) = text::measure(&hex, Font::Small, sc);
        let sw = self.px(12.0);
        let hx = gx + grid - hw;
        fill_rrect(pm, (hx - self.px(6.0) - sw) as f32, (ty + (line_h - sw) / 2) as f32, sw as f32, sw as f32, 3.0 * sc, rgb, 255);
        stroke_rrect(pm, (hx - self.px(6.0) - sw) as f32, (ty + (line_h - sw) / 2) as f32, sw as f32, sw as f32, 3.0 * sc, 1.0, 0xffffff, 90);
        labels.push((hex, hx, ty, Font::Small, ink()));
        labels.push(("C copies the colour".into(), gx, ty + line_h + self.px(2.0), Font::Small, muted()));
    }

    fn draw_guides(&self, pm: &mut PixmapMut) {
        let (mx, my) = self.mouse;
        let (w, h) = (self.shot.w as f32, self.shot.h as f32);
        let (x, y) = (mx as f32 + 0.5, my as f32 + 0.5);
        let gap = self.px(14.0) as f32;
        let mut pb = tiny_skia::PathBuilder::new();
        for (a, b) in [((0.0, y), (x - gap, y)), ((x + gap, y), (w, y)), ((x, 0.0), (x, y - gap)), ((x, y + gap), (x, h))] {
            if (a.0 - b.0).abs() + (a.1 - b.1).abs() > 1.0 {
                pb.move_to(a.0, a.1);
                pb.line_to(b.0, b.1);
            }
        }
        let Some(path) = pb.finish() else { return };
        let sc = self.scale.max(1.0);
        let under = tiny_skia::Stroke { width: 1.0 * sc, ..Default::default() };
        pm.stroke_path(&path, &paint(0x000000, 90), &under, tiny_skia::Transform::identity(), None);
        let dash = tiny_skia::StrokeDash::new(vec![5.0 * sc, 4.0 * sc], 0.0);
        let over = tiny_skia::Stroke { width: 1.0 * sc, dash, ..Default::default() };
        pm.stroke_path(&path, &paint(0xffffff, 200), &over, tiny_skia::Transform::identity(), None);
    }

    /// What was drawn at the last paint together with what is to be drawn now.
    pub fn dirty(&self) -> Option<R> {
        let b = self.bounds();
        let d = match (self.prev_ext, self.extent()) {
            (Some(a), Some(c)) => R { l: a.l.min(c.l), t: a.t.min(c.t), r: a.r.max(c.r), b: a.b.max(c.b) },
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => return None,
        };
        let d = R { l: d.l.max(b.l), t: d.t.max(b.t), r: d.r.min(b.r), b: d.b.min(b.b) };
        (d.w() > 0 && d.h() > 0).then_some(d)
    }

    /// Brings the frame up to date before it is copied to the screen.
    pub fn update_frame(&mut self, frame: &mut [u8]) {
        if let Some(dirty) = self.dirty() {
            self.compose(frame, dirty);
        }
        self.prev_ext = self.extent();
    }

    /// Puts the dimmed screen back in the part of `area` that lies outside the selection `s`.
    fn dim_outside(&self, frame: &mut [u8], area: R, s: R) {
        let (w, h) = (self.shot.w, self.shot.h);
        let (l, r) = (area.l.clamp(0, w), area.r.clamp(0, w));
        let mut dim = |y: i32, x0: i32, x1: i32| {
            if x1 > x0 {
                let (a, e) = (((y * w + x0) * 4) as usize, ((y * w + x1) * 4) as usize);
                for (d, p) in frame[a..e].iter_mut().zip(&self.shot.px[a..e]) {
                    *d = ((*p as u16 * 140) >> 8) as u8;
                }
            }
        };
        for y in area.t.clamp(0, h)..area.b.clamp(0, h) {
            if y < s.t || y >= s.b {
                dim(y, l, r);
            } else {
                dim(y, l, s.l.clamp(l, r));
                dim(y, s.r.clamp(l, r), r);
            }
        }
    }

    /// Dims, in the part of `area` inside the selection `s`, what lies outside the freeform
    /// outline `pts` (smoothly along its edge): as the picture that is copied, which has
    /// nothing there.
    fn dim_outside_shape(&self, frame: &mut [u8], area: R, s: R, pts: &[(f32, f32)]) {
        let (w, h) = (self.shot.w, self.shot.h);
        let (l, r) = (area.l.max(s.l).clamp(0, w), area.r.min(s.r).clamp(0, w));
        let (t, b) = (area.t.max(s.t).clamp(0, h), area.b.min(s.b).clamp(0, h));
        if r <= l || b <= t {
            return;
        }
        let (mw, mh) = (s.w().max(1) as u32, s.h().max(1) as u32);
        let Some(cover) = outline_cover(pts, -(s.l as f32), -(s.t as f32), mw, mh) else { return };
        for y in t..b {
            for x in l..r {
                let c = cover[((y - s.t) as u32 * mw + (x - s.l) as u32) as usize] as u32;
                if c == 255 {
                    continue;
                }
                let i = ((y * w + x) * 4) as usize;
                for k in 0..4 {
                    let dim = (self.shot.px[i + k] as u32 * 140) >> 8;
                    frame[i + k] = ((frame[i + k] as u32 * c + dim * (255 - c) + 127) / 255) as u8;
                }
            }
        }
    }

    /// One button of the toolbar or of its row, `g` of its size (while the toolbar turns its
    /// items shrink away and pop back in).
    #[allow(clippy::too_many_arguments)]
    fn draw_item(&self, pm: &mut PixmapMut, b: Btn, br: R, g: f32, vertical: bool, hover: Option<Btn>, lit: bool) {
        // (gone: skipped; only at its size does it get its highlight, its label, its slider)
        if g < 0.04 {
            return;
        }
        let sc = self.ui();
        let (x, y, bw_, bh_) = (br.l as f32, br.t as f32, br.w() as f32, br.h() as f32);
        let (cx, cy) = (x + bw_ / 2.0, y + bh_ / 2.0);
        let whole = g > 0.9;
        let in_use = matches!(b, Btn::Tool(t) if t == self.tool);
        let chosen = matches!(b, Btn::Var(v) if self.row_shown != Tool::None && self.vars[self.row_shown.idx()] == v);
        let main = b == Btn::Record && self.video;
        if !whole {
            // (no highlights on an item that is still arriving)
        } else if chosen || (b == Btn::Palette && self.palette) || (b == Btn::More && self.more_open()) || (b == Btn::Backdrop && self.backdrop.is_some()) {
            // (the variant in use: the same blue tile as the tool in use on the toolbar)
            in_use_tile(pm, x + 1.0, y + 1.0, bw_ - 2.0, bh_ - 2.0, 8.0 * sc, 1.0);
        } else if main {
            fill_rrect(pm, x + 1.0, y + 1.0, bw_ - 2.0, bh_ - 2.0, 8.0 * sc, VIDEO, 60);
            stroke_rrect(pm, x + 1.0, y + 1.0, bw_ - 2.0, bh_ - 2.0, 8.0 * sc, 1.0, VIDEO, 110);
        }
        if whole && hover == Some(b) && b != Btn::Slider && !in_use {
            fill_rrect(pm, x + 1.0, y + 1.0, bw_ - 2.0, bh_ - 2.0, 8.0 * sc, layer(), la(20));
        }
        let hot = lit_ink(false);
        let fg = if lit { hot } else if in_use || chosen || (b == Btn::Backdrop && self.backdrop.is_some()) { tool_ink() } else { ink() };
        // (with "Graduated sizes" what stands in the row is a step smaller than the toolbar)
        let g = if (matches!(b, Btn::Var(_) | Btn::Color(_) | Btn::Palette | Btn::Slider) || chip(b)) && !self.ring_mode() { g * self.row_scale() } else { g };
        // (20 units: every line of an icon falls on whole pixels at 100 %)
        let isz = 20.0 * sc * g;
        match b {
            Btn::Tool(t) => draw_icon(pm, t.var(self.vars[t.idx()]).0, cx, cy, isz, fg),
            Btn::Var(v) => draw_icon(pm, self.row_shown.var(v).0, cx, cy, isz, fg),
            Btn::Scroll => draw_icon(pm, Icon::Scroll, cx, cy, isz, fg),
            Btn::Undo => {
                let c = if self.can_undo() { ink() } else { dimmed() };
                draw_icon(pm, Icon::Undo, cx, cy, isz, c)
            }
            Btn::Copy => draw_icon(pm, Icon::Copy, cx, cy, isz, fg),
            Btn::Save => draw_icon(pm, Icon::Save, cx, cy, isz, fg),
            Btn::Print => draw_icon(pm, Icon::Print, cx, cy, isz, fg),
            Btn::Private => draw_icon(pm, if self.private_hidden() { Icon::Eye } else { Icon::Private }, cx, cy, isz, fg),
            Btn::Pdf => draw_icon(pm, Icon::Pdf, cx, cy, isz, fg),
            Btn::Ocr => draw_icon(pm, Icon::Ocr, cx, cy, isz, fg),
            Btn::Pin => draw_icon(pm, Icon::Pin, cx, cy, isz, fg),
            Btn::Record => draw_icon(pm, Icon::Video, cx, cy, isz, if lit { lit_ink(true) } else { VIDEO }),
            Btn::Delay => draw_icon(pm, Icon::Stopwatch, cx, cy, isz, if lit { lit_ink(true) } else { VIDEO }),
            Btn::Backdrop => draw_icon(pm, Icon::Backdrop, cx, cy, isz, fg),
            Btn::Back(k) => {
                // A ground: a small sample of it; the one in use wears the ring of what is chosen.
                let half = 7.0 * sc * g;
                backdrop::swatch(pm, cx, cy, 2.0 * half, k, 1.0);
                if whole && self.backdrop.map(|c| c.kind) == Some(k) {
                    stroke_rrect(pm, cx - half - 3.0 * sc, cy - half - 3.0 * sc, 2.0 * half + 6.0 * sc, 2.0 * half + 6.0 * sc, 6.5 * sc * g, (2.0 * sc).max(1.0), if lit { lit_colors(false).1 } else { ACCENT }, 255);
                }
            }
            Btn::Sound(i) => {
                // A sound of the recording: on, its icon in the blue ring of what is chosen (as a
                // backdrop's ground in use); off, struck through and quieter.
                let on = sound_on(i);
                let (icon, _, size) = chip_face(b, self.row_cmd);
                let ts = (sc * g).max(CHIP_LEAST * self.scale * g.min(1.0));
                let isz = size * ts;
                if whole && on {
                    let half = isz / 2.0 + 3.0 * sc;
                    stroke_rrect(pm, cx - half, cy - half, 2.0 * half, 2.0 * half, 7.0 * sc * g, (2.0 * sc).max(1.0), if lit { lit_colors(false).1 } else { ACCENT }, 255);
                }
                draw_icon(pm, icon, cx, cy, isz, if lit { lit_ink(false) } else if on { fg } else { muted() });
            }
            Btn::Now | Btn::Secs(_) | Btn::Auto | Btn::ByHand | Btn::BackPad => {
                // A chip. "Now" is the solid red dot of the rings, named only by its
                // tooltip; the seconds are the stopwatch and their number; all in red as
                // the three are. Under Whole page: its own icon alone for Auto, a wheel and
                // "By hand", in the toolbar's own ink.
                let red = matches!(b, Btn::Now | Btn::Secs(_));
                let (icon, word, size) = chip_face(b, self.row_cmd);
                let word = if b == Btn::BackPad { self.back_pad_word().to_string() } else { word };
                let rgb = if !red { fg } else if lit { lit_ink(true) } else { VIDEO };
                // (lit: the glow that breathes round it, as on the rings)
                let beat = self.row_beat.get().filter(|_| lit && red).map(|p| p.1);
                if b == Btn::Now {
                    // "Now": the solid red dot, as on the rings
                    let rad = radial::NOW_DOT * sc * g;
                    if let Some(at) = beat {
                        radial::beat_glow(pm, cx, cy, rad, rad, true, at, sc, 1.0);
                    }
                    fill_circle(pm, cx, cy, rad, RED, 255);
                } else if word.is_empty() {
                    draw_icon(pm, icon, cx, cy, isz, rgb);
                } else {
                    // (the words and the icon keep a least size of their own, whatever the
                    // menu's: at 60 % with graduated sizes they were half as large as written)
                    let ts = (sc * g).max(CHIP_LEAST * self.scale * g.min(1.0));
                    let (tw, th) = text::measure(&word, Font::Small, ts);
                    let (iw, gap) = (size * ts, 4.0 * sc * g);
                    let x0 = cx - (iw + gap + tw as f32) / 2.0;
                    if let Some(at) = beat {
                        radial::beat_glow(pm, cx, cy, (iw + gap + tw as f32) / 2.0 + sc, iw.max(th as f32) / 2.0 + sc, false, at, sc, 1.0);
                    }
                    draw_icon(pm, icon, x0 + iw / 2.0, cy, iw, rgb);
                    if g > 0.6 {
                        let (pw, ph) = (pm.width() as i32, pm.height() as i32);
                        // (lit, the word is in the ink of its tile: the red tile's under the
                        // three in red; it was the blue tile's there on the light theme)
                        text::draw(pm.data_mut(), pw, ph, (x0 + iw + gap).round() as i32, (cy - th as f32 / 2.0).round() as i32, &word, Font::Small, if lit { lit_ink(red) } else { ink() }, 255, ts);
                    }
                }
            }
            Btn::Slider if !whole => fill_circle(pm, cx, cy, 6.0 * sc * g, 0xffffff, 255),
            // (the word in its frame, in lines as the other icons, in the recording colour;
            // at every size, also while it grows or shrinks: it used to stand in as a red dot
            // then, and flicked between the two as the pointer went along the toolbar)
            Btn::Gif => draw_icon(pm, Icon::Gif, cx, cy, isz, if lit { lit_ink(true) } else { VIDEO }),
            Btn::Palette => {
                // A dot of every hue, the size of the colour dots beside it. With a colour in
                // use that is none of theirs: that colour in its middle, and the outline of
                // what is chosen round it.
                if COLORS.contains(&self.color) {
                    draw_spectrum_dot(pm, cx, cy, 6.3 * sc * g);
                } else {
                    draw_spectrum_dot_of(pm, cx, cy, 6.3 * sc * g, self.color, 2.0 * sc * g);
                    if whole {
                        chosen_ring(pm, cx, cy, 6.3 * sc * g, sc, lit);
                    }
                }
            }
            Btn::Close => draw_icon(pm, Icon::Close, cx, cy, isz, if lit { lit_ink(true) } else { muted() }),
            Btn::More => {
                // Three dots in a row, as heavy as an icon's line.
                for k in -1..=1 {
                    fill_circle(pm, cx + k as f32 * 5.0 * sc * g, cy, 1.5 * sc * g, if self.more_open() && !lit { tool_ink() } else { fg }, 255);
                }
            }
            Btn::Color(i) => {
                let c = COLORS[i];
                fill_circle(pm, cx, cy, 6.3 * sc * g, c, 255);
                stroke_circle(pm, cx, cy, 6.3 * sc * g, 1.0, layer(), la(70));
                if whole && c == self.color {
                    chosen_ring(pm, cx, cy, 6.3 * sc * g, sc, lit);
                }
            }
            Btn::Slider => {
                // A track that fills up to the knob; the knob grows a little with the size.
                let pad = 10.0 * sc;
                let f = (self.width - 1.0) / (SIZE_MAX - 1.0);
                let kr = (5.5 + 3.0 * f) * sc;
                let (kx, ky) = if vertical {
                    let (y0, y1) = (y + pad, y + bh_ - pad);
                    let ky = y0 + (y1 - y0) * f;
                    fill_rrect(pm, cx - 2.0 * sc, y0, 4.0 * sc, y1 - y0, 2.0 * sc, layer(), la(46));
                    fill_rrect(pm, cx - 2.0 * sc, y0, 4.0 * sc, (ky - y0).max(4.0 * sc), 2.0 * sc, ACCENT, 255);
                    (cx, ky)
                } else {
                    let (x0, x1) = (x + pad, x + bw_ - pad);
                    let kx = x0 + (x1 - x0) * f;
                    fill_rrect(pm, x0, cy - 2.0 * sc, x1 - x0, 4.0 * sc, 2.0 * sc, layer(), la(46));
                    fill_rrect(pm, x0, cy - 2.0 * sc, (kx - x0).max(4.0 * sc), 4.0 * sc, 2.0 * sc, ACCENT, 255);
                    (kx, cy)
                };
                fill_circle(pm, kx, ky, kr + 1.0, 0x000000, 70);
                fill_circle(pm, kx, ky, kr, 0xffffff, 255);
            }
        }
    }

    /// Draws the frame (BGRA, the size of the shot); only pixels inside `clip` are restored
    /// from the dimmed picture first.
    pub fn compose(&self, frame: &mut [u8], clip: R) {
        let (w, h) = (self.shot.w as usize, self.shot.h as usize);
        let (cl, cr) = (clip.l.clamp(0, w as i32) as usize, clip.r.clamp(0, w as i32) as usize);
        let (ct, cb) = (clip.t.clamp(0, h as i32) as usize, clip.b.clamp(0, h as i32) as usize);
        if cr > cl {
            // (the dimmed picture is worked out here, not kept as a second copy in memory; on
            // all cores when the part is large: a ring's box at 200 % is millions of pixels)
            let px = &self.shot.px;
            crate::glass::rows_par(frame, w as i32, [cl as i32, ct as i32, cr as i32, cb as i32], |i, line| {
                let (a, n) = (((ct + i) * w + cl) * 4, line.len());
                for (d, s) in line.iter_mut().zip(&px[a..a + n]) {
                    *d = ((*s as u16 * 140) >> 8) as u8;
                }
            });
        }
        let hov = self.hover_win();
        // (a backdrop's result shown smaller stands in for the picture and its marks)
        let whole = self.back_whole();
        if let Some(s) = self.sel.or(hov).filter(|_| !whole) {
            let (l, r) = (s.l.clamp(cl as i32, cr as i32) as usize, s.r.clamp(cl as i32, cr as i32) as usize);
            let (t, b) = (s.t.clamp(ct as i32, cb as i32) as usize, s.b.clamp(ct as i32, cb as i32) as usize);
            if r > l {
                let px = &self.shot.px;
                crate::glass::rows_par(frame, w as i32, [l as i32, t as i32, r as i32, b as i32], |i, line| {
                    let a = ((t + i) * w + l) * 4;
                    line.copy_from_slice(&px[a..a + line.len()]);
                });
            }
        }

        let mut labels: Vec<(String, i32, i32, Font, u32)> = Vec::new();
        let sc = self.scale;
        {
            let Some(mut pm) = PixmapMut::from_bytes(frame, w as u32, h as u32) else { return };
            let ease = crate::ui::anim::ease_out;
            // What a blur, pixels and a lens may read and change: the selection, so that
            // they give the pixels of the picture that is copied, also at its edge.
            let within = self.sel.map(|s| (s.l, s.t, s.r, s.b));
            // The box being dragged out, as the mark it will be.
            let live = match (&self.cur_blur, &self.drag) {
                (Some(_), Drag::Blur { ax, ay }) => {
                    let (ex, ey) = self.drag_end(*ax, *ay);
                    Some(self.box_mark(*ax as f32, *ay as f32, ex as f32, ey as f32))
                }
                _ => None,
            };
            // The mark that was just drawn settles into its form.
            let born = self.born.map(|(i, since)| (i, (crate::ui::anim::since(since).as_secs_f32() / POP).min(1.0)));
            // The spotlights dim the rest of the selection, under everything else drawn on it.
            if let Some(s) = self.sel.filter(|_| !whole) {
                let area = (s.l as f32, s.t as f32, s.r as f32, s.b as f32);
                match &live {
                    Some(m @ Mark::Spot { .. }) => {
                        let mut all = self.marks.clone();
                        all.push(m.clone());
                        draw_spots(&mut pm, &all, area, 0.0, 0.0, 0.6);
                    }
                    _ => {
                        let fresh = born.filter(|(i, _)| matches!(self.marks.get(*i), Some(Mark::Spot { .. }))).map(|(_, t)| 0.6 + 0.4 * ease(t));
                        draw_spots(&mut pm, &self.marks, area, 0.0, 0.0, fresh.unwrap_or(1.0));
                    }
                }
            }
            for (i, m) in self.marks.iter().enumerate().filter(|_| !whole) {
                let pop = match born {
                    Some((bi, t)) if bi == i => crate::ui::anim::spring(t),
                    _ => 1.0,
                };
                draw_mark_in(&mut pm, m, 0.0, 0.0, pop, within);
            }
            // The marks that were just removed fade away, each its own way.
            for (m, since) in self.dying.iter().filter(|_| !whole) {
                let t = crate::ui::anim::since(since).as_secs_f32() / FADE;
                if t < 1.0 {
                    ghost(&mut pm, around(m, 40.0 * sc), 1.0 - ease(t), |pm| draw_mark_in(pm, m, 0.0, 0.0, 1.0, within));
                }
            }
            // Marks show only inside the selection, as in the picture that is copied: where
            // one reaches out of it (a long text, a mark left behind by a frame made
            // smaller), the dimmed screen comes back over it.
            if let Some(s) = self.sel.filter(|_| !whole) {
                if !self.marks.is_empty() || !self.dying.is_empty() {
                    let mut area = clip;
                    for m in self.marks.iter().chain(self.dying.iter().map(|d| &d.0)) {
                        let r = around(m, 60.0 * sc);
                        area = R { l: area.l.min(r.l), t: area.t.min(r.t), r: area.r.max(r.r), b: area.b.max(r.b) };
                    }
                    self.dim_outside(pm.data_mut(), area, s);
                }
            }
            // A freeform area: what lies outside its outline is dimmed, as outside the frame.
            // (while it is drawn, all of it stays dimmed and only the line shows: the way back
            // to where it began is no straight line that swings round with the pointer)
            if matches!(self.drag, Drag::Lasso) {
                self.dim_outside(pm.data_mut(), clip, R { l: -1, t: -1, r: -1, b: -1 });
            } else if let (Some(s), Some(pts), false) = (self.sel, self.outline(), self.back_around()) {
                self.dim_outside_shape(pm.data_mut(), clip, s, &pts);
            }
            // The words read: a thin line under each (this can be picked); the picked ones on a
            // coloured ground. Two different signs, so that one is not taken for the other.
            // The backdrop, as what goes out will have it (ui/backdrop.rs).
            self.back_paint(pm.data_mut(), clip);
            if let Some((words, (ox, oy))) = &self.words {
                let picked = self.pick.map(|(a, b)| (a.min(b), a.max(b)));
                let pad = sc.round().max(1.0);
                let thick = (1.5 * sc).round().max(1.0);
                for (i, wd) in words.list.iter().enumerate() {
                    let on = picked.map(|(a, b)| i >= a && i <= b).unwrap_or(false);
                    let (x, y) = (*ox as f32 + wd.x, *oy as f32 + wd.y);
                    if on {
                        fill_rrect(&mut pm, x - pad, y - pad, wd.w + 2.0 * pad, wd.h + 2.0 * pad, 2.0 * sc, ACCENT, 120);
                    } else {
                        fill_rect(&mut pm, x, (y + wd.h + pad).round(), wd.w, thick, ACCENT, 110);
                    }
                }
            }
            // The selected mark: a thin frame around what has no outline of its own, round
            // handles where it can be reshaped. None of this is part of the picture.
            if let Some(m) = self.selected.and_then(|i| self.marks.get(i)) {
                if matches!(m, Mark::Text { .. } | Mark::Callout { .. } | Mark::Label { .. } | Mark::Blur { .. } | Mark::BlurShape { .. } | Mark::Pixel { .. } | Mark::Pen { .. } | Mark::Step { .. } | Mark::Lens { .. }) {
                    let (l, t, r, b) = m.bbox();
                    stroke_rrect(&mut pm, l - 3.0 * sc, t - 2.0 * sc, r - l + 6.0 * sc, b - t + 4.0 * sc, 3.0 * sc, 1.0, 0xffffff, 190);
                    stroke_rrect(&mut pm, l - 3.0 * sc - 1.0, t - 2.0 * sc - 1.0, r - l + 6.0 * sc + 2.0, b - t + 4.0 * sc + 2.0, 3.0 * sc, 1.0, 0x000000, 90);
                }
                for (i, (hx, hy)) in m.handles().into_iter().enumerate() {
                    match m {
                        Mark::Lens { .. } if i == 4 => {
                            // A plus on the place the lens shows: it is moved by this.
                            let (n, th) = ((6.5 * sc).round(), sc.round().max(1.0));
                            let (hx, hy) = (hx.round(), hy.round());
                            fill_rrect(&mut pm, hx - n - 1.5, hy - th - 1.5, 2.0 * n + 3.0, 2.0 * th + 3.0, th + 1.5, ACCENT, 255);
                            fill_rrect(&mut pm, hx - th - 1.5, hy - n - 1.5, 2.0 * th + 3.0, 2.0 * n + 3.0, th + 1.5, ACCENT, 255);
                            fill_rect(&mut pm, hx - n, hy - th, 2.0 * n, 2.0 * th, 0xffffff, 255);
                            fill_rect(&mut pm, hx - th, hy - n, 2.0 * th, 2.0 * n, 0xffffff, 255);
                        }
                        Mark::Arrow(a) if i == 2 => {
                            // The middle bends it: quieter while the arrow is straight.
                            fill_circle(&mut pm, hx, hy, 4.6 * sc, 0x000000, 100);
                            fill_circle(&mut pm, hx, hy, 3.7 * sc, 0xffffff, if a.bent() { 255 } else { 175 });
                            if a.bent() {
                                fill_circle(&mut pm, hx, hy, 2.0 * sc, ACCENT, 255);
                            }
                        }
                        _ => {
                            fill_circle(&mut pm, hx, hy, 5.5 * sc, 0x000000, 110);
                            fill_circle(&mut pm, hx, hy, 4.5 * sc, 0xffffff, 255);
                            fill_circle(&mut pm, hx, hy, 2.5 * sc, ACCENT, 255);
                        }
                    }
                }
            }
            if let Some(wr) = hov {
                stroke_rrect(&mut pm, wr.l as f32, wr.t as f32, wr.w() as f32, wr.h() as f32, 0.01, (2.0 * sc).round(), ACCENT, 235);
                // The lit window is only an offer: say what takes it, so a window that fills the
                // screen is not mistaken for a selection that is already made.
                let hint = if self.free && !self.text { "Click to select this window, or draw around what you want" } else { "Click to select this window, or drag to select an area" };
                let (pw, _) = self.pill_size(hint);
                if wr.w() > pw + self.px(24.0) && wr.h() > self.px(80.0) {
                    let (tx, ty) = self.pill(&mut pm, hint, (wr.l + wr.r) / 2 - pw / 2, wr.t + self.px(16.0));
                    labels.push((hint.to_string(), tx, ty, Font::Small, ink()));
                }
            }
            if self.guides() {
                self.draw_guides(&mut pm);
                self.draw_loupe(&mut pm, &mut labels);
            }
            // What is being drawn right now: thinner and a little see-through until it is let go.
            if let Some(m) = &live {
                if m.styled() {
                    ghost(&mut pm, around(m, 30.0 * sc), 0.8, |pm| draw_mark_in(pm, m, 0.0, 0.0, 0.0, within));
                } else {
                    draw_mark_in(&mut pm, m, 0.0, 0.0, 0.0, within);
                    if !matches!(m, Mark::Lens { .. }) {
                        let (l, t, r, b) = m.bbox();
                        stroke_rrect(&mut pm, l, t, r - l, b - t, 0.01, 1.0, 0xffffff, 150);
                    }
                }
            }
            if let Some((tx, ty, s)) = &self.typing {
                // The text so far, and a caret after it.
                let px = self.text_px();
                let (tw, th) = text::measure_px(if s.is_empty() { "|" } else { s }, px);
                let tw = if s.is_empty() { 0 } else { tw };
                let wide = (1.5 * sc).round().max(1.0);
                if self.text_kind == 0 {
                    text::draw_px(pm.data_mut(), w as i32, h as i32, *tx, *ty, s, px, self.color);
                    fill_rect(&mut pm, (*tx + tw) as f32 + sc, *ty as f32, wide, th as f32, self.color, 255);
                } else {
                    // (a callout or a plate: as the mark it will be, with the caret in it)
                    let bubble = match &self.editing {
                        Some((_, Mark::Callout { dx, dy, .. })) => (*dx, *dy),
                        _ if self.text_kind == 1 => self.callout_offset(*tx as f32, *ty as f32, s),
                        _ => (0.0, 0.0),
                    };
                    let m = self.text_mark(*tx as f32, *ty as f32, s.clone(), bubble);
                    draw_mark(&mut pm, &m, 0.0, 0.0);
                    let (l, t, bh, pad) = if self.text_kind == 1 {
                        let (l, t, _, bh, pad) = callout_box(*tx as f32, *ty as f32, s, px);
                        (l + bubble.0, t + bubble.1, bh, pad)
                    } else {
                        let (_, bh, pad) = label_size(s, px);
                        (*tx as f32, *ty as f32, bh, pad)
                    };
                    fill_rect(&mut pm, l + pad + tw as f32 + sc, t + (bh - th as f32) / 2.0, wide, th as f32, on_color(self.color), 255);
                }
            }
            if let Some(a) = &self.cur {
                ghost(&mut pm, around(&Mark::Arrow(*a), 30.0 * sc + a.width * 4.0), 0.8, |pm| draw_arrow_pop(pm, a, 0.0, 0.0, 0.0));
            }
            if let (Some(pts), Tool::Hide) = (&self.cur_pen, self.tool) {
                // (a shape to blur: blurred as it is drawn, its line shown thin)
                if let Some(m) = self.blur_shape(pts) {
                    draw_mark_in(&mut pm, &m, 0.0, 0.0, 1.0, within);
                }
                let mut pb = tiny_skia::PathBuilder::new();
                pb.move_to(pts[0].0, pts[0].1);
                for p in &pts[1..] {
                    pb.line_to(p.0, p.1);
                }
                if let Some(path) = pb.finish() {
                    let st = tiny_skia::Stroke { width: (1.5 * sc).max(1.0), ..Default::default() };
                    pm.stroke_path(&path, &paint(0xffffff, 200), &st, tiny_skia::Transform::identity(), None);
                }
            } else if let Some(pts) = &self.cur_pen {
                let m = Mark::Pen { pts: pts.clone(), color: self.color, width: self.width * self.scale, marker: self.vars[Tool::Pen.idx()] == 1 };
                ghost(&mut pm, around(&m, 8.0 * sc), 0.8, |pm| draw_mark_pop(pm, &m, 0.0, 0.0, 0.0));
            }

            if let Some(s) = self.sel {
                // The frame and its handles.
                let (l, t, sw, sh) = (s.l as f32, s.t as f32, s.w() as f32, s.h() as f32);
                let edge = if self.video { VIDEO } else { ACCENT };
                let bwid = sc.round().max(1.0);
                if matches!(self.drag, Drag::Lasso) {
                    // Being drawn: the line so far, as calm as it will be, open at the pointer.
                    let mut corners = self.lasso_corners.clone();
                    corners.extend(self.lasso_anchor);
                    let pts = calm_line(&self.lasso, &corners, LASSO_EVEN * self.scale.max(1.0), false);
                    stroke_open(&mut pm, &pts, (1.5 * sc).max(1.0), edge);
                } else if self.back_around() {
                    // (a backdrop lies around the area: its edge is the picture's own rounded
                    // one, and no line is drawn over it; the handles stand where they did)
                } else if let Some(pts) = self.outline() {
                    // A freeform area: its outline, and a faint frame around it that its
                    // handles sit on.
                    stroke_rrect(&mut pm, l - 1.0, t - 1.0, sw + 2.0, sh + 2.0, 0.01, 1.0, 0xffffff, 70);
                    stroke_outline(&mut pm, &pts, (1.5 * sc).max(1.0), edge);
                } else {
                    fill_rect(&mut pm, l - bwid, t - bwid, sw + 2.0 * bwid, bwid, edge, 255);
                    fill_rect(&mut pm, l - bwid, t + sh, sw + 2.0 * bwid, bwid, edge, 255);
                    fill_rect(&mut pm, l - bwid, t, bwid, sh, edge, 255);
                    fill_rect(&mut pm, l + sw, t, bwid, sh, edge, 255);
                }
                // (no handles on the frame of a picture marked up again: it is not resized)
                if !matches!(self.drag, Drag::New { .. } | Drag::Lasso) && s.w() > 20 && s.h() > 20 && !self.frame_locked() {
                    let hr = 4.0 * sc;
                    for (hx, hy) in [
                        (l, t),
                        (l + sw / 2.0, t),
                        (l + sw, t),
                        (l, t + sh / 2.0),
                        (l + sw, t + sh / 2.0),
                        (l, t + sh),
                        (l + sw / 2.0, t + sh),
                        (l + sw, t + sh),
                    ] {
                        fill_circle(&mut pm, hx, hy, hr + bwid, edge, 255);
                        fill_circle(&mut pm, hx, hy, hr, 0xffffff, 255);
                    }
                }

                // The size of the selection, with a move sign: this label is also the handle the
                // frame is dragged by.
                let (lr, txt) = self.label_rect(s);
                let bd = glass::backdrop(pm.as_ref().data(), w, h, lr.l, lr.t, lr.w(), lr.h());
                glass::panel(&mut pm, bd.as_ref(), lr.l as f32, lr.t as f32, lr.w() as f32, lr.h() as f32, 7.0 * sc, sc * 0.5, 160);
                let hot = lr.has(self.mouse.0, self.mouse.1) || matches!(self.drag, Drag::Move { .. });
                let locked = self.frame_locked();
                if !locked {
                    draw_icon(&mut pm, Icon::Move, lr.l as f32 + 15.0 * sc, (lr.t + lr.b) as f32 / 2.0, 13.0 * sc, if hot { ink() } else { muted() });
                }
                // Painted right away with its own pill, so the toolbar (and the menu) can cover it.
                let th = text::measure(&txt, Font::Small, sc).1;
                text::draw(pm.data_mut(), w as i32, h as i32, lr.l + self.px(if locked { 9.0 } else { 27.0 }), (lr.t + lr.b - th) / 2, &txt, Font::Small, ink(), 255, sc);
            }

            // The white flash over the area as a countdown's picture is taken.
            if let (Some(s), fl) = (self.sel, self.count_flash()) {
                if fl > 0.004 {
                    fill_rect(&mut pm, s.l as f32, s.t as f32, s.w() as f32, s.h() as f32, 0xffffff, (255.0 * fl) as u8);
                }
            }

            // (while a countdown runs, the menu is in the countdown's own picture, not here:
            // but for a moment at each end, when the one fades over the other)
            let menu_shows = self.menu_shows();
            if let Some(bar) = self.layout().filter(|_| menu_shows) {
                // (the toolbar, its row and their hover tiles are drawn at the size chosen for them)
                let sc = self.ui();
                let r = bar.rect;
                // It grows out from the point nearest the pointer: the glass first, the buttons
                // popping in after it, the nearest first.
                // (leaving, it goes back the same way: the buttons first, then the glass)
                let grows = self.bar_grows(&bar);
                let going = grows.map(|g| g.2).unwrap_or(false);
                let born = grows.map(|(t, o, _)| (t, o));
                let long = if bar.vertical { r.h() } else { r.w() } as f32;
                let thick = if bar.vertical { r.w() } else { r.h() } as f32;
                let (gl, gr) = match born {
                    Some((t, o)) => {
                        let k = crate::ui::anim::ease_out(t / 0.25);
                        ((o - thick / 2.0).max(0.0) * (1.0 - k), (o + thick / 2.0).min(long) + (long - (o + thick / 2.0).min(long)) * k)
                    }
                    None => (0.0, long),
                };
                let shown = if bar.vertical { R { l: r.l, t: r.t + gl as i32, r: r.r, b: r.t + gr as i32 } } else { R { l: r.l + gl as i32, t: r.t, r: r.l + gr as i32, b: r.b } };
                let (bx, by, bw, bh) = (shown.l as f32, shown.t as f32, shown.w() as f32, shown.h() as f32);
                // (what was there before: the far side of the bar is mixed back towards it)
                let fade_box = R { l: (r.l - self.ux(34.0)).max(0), t: (r.t - self.ux(34.0)).max(0), r: (r.r + self.ux(34.0)).min(w as i32), b: (r.b + self.ux(40.0)).min(h as i32) };
                let focus_on = self.look.focus != 0 && self.hov_on.val() > 0.004 && born.is_none();
                let old = focus_on.then(|| radial::snapshot(&mut pm, fade_box));
                let inside = |q: f32| q >= gl - 1.0 && q <= gr + 1.0;
                // (while it grows, worked out each frame: its place changes)
                let key = {
                    use std::hash::{Hash, Hasher};
                    let mut hs = std::collections::hash_map::DefaultHasher::new();
                    (shown.l, shown.t, shown.r, shown.b, self.marks_key()).hash(&mut hs);
                    (self.sel.map(|s| (s.l, s.t, s.r, s.b)), theme(), (sc * 100.0) as i32, self.privates.len(), born.is_none()).hash(&mut hs);
                    hs.finish()
                };
                let bd = {
                    let mut kept = self.bar_under.borrow_mut();
                    match kept.as_ref() {
                        Some((k, bd)) if *k == key && born.is_none() => bd.clone(),
                        _ => {
                            let bd = glass::backdrop(pm.as_ref().data(), w, h, shown.l, shown.t, shown.w(), shown.h()).map(std::rc::Rc::new);
                            *kept = Some((key, bd.clone()));
                            bd
                        }
                    }
                };
                glass::panel(&mut pm, bd.as_deref(), bx, by, bw, bh, 12.0 * sc, sc, 160);
                for sp in &bar.seps {
                    let q = if bar.vertical { (*sp - r.t) as f32 } else { (*sp - r.l) as f32 };
                    if !inside(q) || self.look.halo {
                        continue;
                    }
                    if bar.vertical {
                        fill_rect(&mut pm, bx + 11.0 * sc, *sp as f32, bw - 22.0 * sc, 1.0, layer(), la(26));
                    } else {
                        fill_rect(&mut pm, *sp as f32, by + 11.0 * sc, 1.0, bh - 22.0 * sc, layer(), la(26));
                    }
                }
                // Six dots at the near end: the place to drag the bar by.
                if born.is_none() {
                    for a in 0..2 {
                        for c in 0..3 {
                            let (along, across) = ((8.0 + a as f32 * 4.5) * sc, (c as f32 - 1.0) * 4.5 * sc);
                            let (gx, gy) = if bar.vertical { (bx + bw / 2.0 + across, by + along) } else { (bx + along, by + bh / 2.0 + across) };
                            fill_circle(&mut pm, gx, gy, 1.3 * sc, layer(), la(110));
                        }
                    }
                }
                let sliding = matches!(self.drag, Drag::Slider);
                let hover = if sliding {
                    Some(Btn::Slider)
                } else if matches!(self.drag, Drag::None) && self.menu.is_none() {
                    self.bar_hit(self.mouse.0, self.mouse.1).0
                } else {
                    None
                };
                let (bs, pad) = (self.cell() as f32, self.ux(5.0) as f32);
                // The halo look: each group of buttons in a hairline outline; the one the pointer
                // is in lights up.
                if self.look.halo && born.is_none() {
                    let mut groups: Vec<(f32, f32)> = Vec::new();
                    let mut cuts: Vec<i32> = bar.seps.clone();
                    cuts.push(i32::MAX);
                    let mut gi = 0;
                    for (_, br) in &bar.items {
                        let a = if bar.vertical { br.t } else { br.l };
                        while a > cuts[gi] {
                            gi += 1;
                        }
                        let (s0, s1) = if bar.vertical { (br.t as f32, br.b as f32) } else { (br.l as f32, br.r as f32) };
                        if groups.len() <= gi {
                            groups.resize(gi + 1, (f32::MAX, f32::MIN));
                        }
                        groups[gi] = (groups[gi].0.min(s0), groups[gi].1.max(s1));
                    }
                    let hov_at = self.hov_at.val();
                    for (s0, s1) in groups.into_iter().filter(|g| g.0 < g.1) {
                        let (x, y, gw, gh) = if bar.vertical { (bx + pad - 2.0, s0 - 2.0, bs + 4.0, s1 - s0 + 4.0) } else { (s0 - 2.0, by + pad - 2.0, s1 - s0 + 4.0, bs + 4.0) };
                        let lit = self.hov_on.val() > 0.05 && hov_at >= s0 && hov_at <= s1;
                        if lit {
                            let hl = if self.hov_red { RED } else { ACCENT };
                            for (wd, a) in [(8.0, 8.0), (4.0, 16.0)] {
                                if let Some(path) = rrect(x, y, gw, gh, 9.0 * sc) {
                                    pm.stroke_path(&path, &paint(hl, (a * self.hov_on.val()) as u8), &tiny_skia::Stroke { width: wd * sc, ..Default::default() }, tiny_skia::Transform::identity(), None);
                                }
                            }
                            stroke_rrect(&mut pm, x, y, gw, gh, 9.0 * sc, 1.0, hl, (200.0 * self.hov_on.val()) as u8);
                        } else {
                            stroke_rrect(&mut pm, x, y, gw, gh, 9.0 * sc, 1.0, layer(), la(46));
                        }
                    }
                }
                // The tool in use: a tile that slides from one tool to the next.
                let on = self.pill_on.val();
                if bar.grow.is_empty() && on > 0.01 && born.is_none() {
                    let at = self.pill.val();
                    let (x, y) = if bar.vertical { (bx + pad, by + at) } else { (bx + at, by + pad) };
                    in_use_tile(&mut pm, x + 1.0, y + 1.0, bs - 2.0, bs - 2.0, 8.0 * sc, on);
                }
                // The button the pointer is on: a tile with a glow that glides after it.
                let hon = self.hov_on.val();
                let lit_btn = if hon > 0.5 { hover.filter(|b| bar.items.iter().any(|(x, _)| x == b)) } else { None };
                if hon > 0.01 && born.is_none() {
                    let at = self.hov_at.val();
                    let (x, y) = if bar.vertical { (bx + pad + 1.0, at - bs / 2.0 + 1.0) } else { (at - bs / 2.0 + 1.0, by + pad + 1.0) };
                    hover_tile(&mut pm, x, y, bs - 2.0, bs - 2.0, 8.0 * sc, hon, self.hov_red, true, sc);
                }
                let lens = |q: f32| if self.look.focus == 3 && focus_on { 1.0 - self.hov_on.val() * 0.2 * (1.0 - radial::focus_alpha((q - self.hov_at.val()) / sc, 40.0, 200.0, 0.0, 1.0)) } else { 1.0 };
                for (n, (b, br)) in bar.items.iter().enumerate() {
                    // (while the bar turns: how large this item is drawn; while it is born: each
                    // pops in after the glass has reached it)
                    let mid = if bar.vertical { ((br.t + br.b) / 2 - r.t) as f32 } else { ((br.l + br.r) / 2 - r.l) as f32 };
                    let g = match born {
                        Some((t, o)) => {
                            if !inside(mid) {
                                continue;
                            }
                            // (going, each shrinks away evenly: a spring run backwards swells first)
                            let x = (t - 0.04 - (mid - o).abs() / long.max(1.0) * 0.16) / 0.2;
                            if going { crate::ui::anim::ease_in_out(x) } else { radial_pop(x) }
                        }
                        None => bar.grow.get(n).copied().unwrap_or(1.0),
                    };
                    let lit = lit_btn == Some(*b);
                    let g = g * if lit { 1.12 } else { 1.0 } * lens(mid + if bar.vertical { r.t } else { r.l } as f32);
                    self.draw_item(&mut pm, *b, *br, g, bar.vertical, if lit_btn.is_some() { None } else { hover }, lit);
                }
                // The far side of the bar goes see-through, by how far along it is from the
                // pointer.
                if let Some(old) = old {
                    let (hold, fall, far) = match self.look.focus {
                        2 => (48.0, 14.0, self.look.far),
                        3 => (40.0, 200.0, self.look.far + (1.0 - self.look.far) * 0.33),
                        _ => (40.0, 200.0, self.look.far),
                    };
                    let (at, s, vert) = (self.hov_at.val(), self.hov_on.val(), bar.vertical);
                    radial::mix_back(&mut pm, &old, fade_box, |x, y| radial::focus_alpha((if vert { y } else { x } - at) / sc, hold, fall, far, s));
                }
                // The row beside it: the variants of the tool in use, the colours, the size.
                // (leaving, it closes as it opened, in the first half of the way)
                let row = self.row_layout().map(|mut row| {
                    row.open *= (1.0 - self.leave_q() * 2.0).clamp(0.0, 1.0);
                    row
                }).filter(|row| row.open > 0.01);
                let beat = self.row_beat.take();
                if let Some(row) = &row {
                    let rr = row.rect;
                    let m = self.ux(26.0);
                    ghost(&mut pm, R { l: rr.l - m, t: rr.t - m, r: rr.r + m, b: rr.b + m }, row.open, |pm| {
                        let bd = glass::backdrop(pm.as_ref().data(), w, h, rr.l, rr.t, rr.w(), rr.h());
                        glass::panel(pm, bd.as_ref(), rr.l as f32, rr.t as f32, rr.w() as f32, rr.h() as f32, 12.0 * sc, sc, 160);
                        for sp in &row.seps {
                            if row.vertical {
                                fill_rect(pm, rr.l as f32 + 11.0 * sc, *sp as f32, rr.w() as f32 - 22.0 * sc, 1.0, layer(), la(26));
                            } else {
                                fill_rect(pm, *sp as f32, rr.t as f32 + 11.0 * sc, 1.0, rr.h() as f32 - 22.0 * sc, layer(), la(26));
                            }
                        }
                        // The button pointed at: the same glowing tile as on the toolbar, gliding.
                        let hon = self.row_hov_on.val();
                        if hon > 0.01 {
                            let at = self.row_hov_at.val();
                            let size = row.items.iter().find(|(_, r)| if row.vertical { (r.t + r.b) as f32 / 2.0 == at } else { (r.l + r.r) as f32 / 2.0 == at }).map(|(_, r)| if row.vertical { r.h() } else { r.w() } as f32).unwrap_or(self.cell() as f32);
                            let across = self.cell() as f32;
                            let (x, y, tw_, th_) = if row.vertical { (rr.l as f32 + 5.0 * sc + 1.0, at - size / 2.0 + 1.0, across - 2.0, size - 2.0) } else { (at - size / 2.0 + 1.0, rr.t as f32 + 5.0 * sc + 1.0, size - 2.0, across - 2.0) };
                            // (red under the seconds of the three in red; not under Whole page's two ways,
                            // nor under Record's sound, which starts nothing)
                            let on = row.items.iter().find(|(_, r)| if row.vertical { (r.t + r.b) as f32 / 2.0 == at } else { (r.l + r.r) as f32 / 2.0 == at }).map(|(b, _)| *b);
                            hover_tile(pm, x, y, tw_, th_, 8.0 * sc, hon, matches!(row.items.first(), Some((Btn::Now, _))) && !matches!(on, Some(Btn::Sound(_))), true, sc);
                        }
                        let n = row.items.len().max(1) as f32;
                        let (mx, my) = self.mouse;
                        for (k, (b, br)) in row.items.iter().enumerate() {
                            // (each pops in as the row opens, one after the other)
                            let g = radial_pop((row.open - k as f32 / n * 0.45) / 0.55);
                            let lit = hon > 0.5 && *b != Btn::Slider && match self.chip_focus.filter(|_| self.row_cmd.is_some()) {
                                Some(kf) => kf == k,
                                None => br.has(mx, my),
                            };
                            // (one of the seconds lit: its glow breathes from the moment it was)
                            if lit && matches!(b, Btn::Now | Btn::Secs(_)) && self.animate && !crate::ui::anim::reduced() {
                                self.row_beat.set(Some(beat.filter(|p| p.0 == k).unwrap_or((k, crate::ui::anim::now()))));
                            }
                            self.draw_item(pm, *b, *br, g * if lit { 1.12 } else { 1.0 }, row.vertical, if lit { None } else { hover }, lit);
                        }
                    });
                }
                // The name of what the pointer is on, in a pill clear of the toolbar and its row.
                if let Some((txt, at)) = self.bar_tip() {
                    let (lx, ly) = self.pill(&mut pm, &txt, at.l, at.t);
                    labels.push((txt, lx, ly, Font::Small, ink()));
                }
            }
            if menu_shows {
                self.draw_ring(&mut pm, &mut labels);
            }
            if let Some(r) = self.ring_hint_rect() {
                let (tx, ty) = self.pill(&mut pm, radial::RING_BACK, r.l, r.t);
                labels.push((radial::RING_BACK.to_string(), tx, ty, Font::Small, ink()));
            }
        }
        // The text so far goes on now, so that the menu covers it (the size label used to show
        // through the menu's first row).
        for (t, x, y, font, rgb) in labels.drain(..) {
            text::draw(frame, w as i32, h as i32, x, y, &t, font, rgb, 255, sc);
        }
        {
            let Some(mut pm) = PixmapMut::from_bytes(frame, w as u32, h as u32) else { return };
            // (the palette and the eyedropper's loupe lie over that text, and write their own)
            self.draw_palette(&mut pm);
            self.draw_dropper(&mut pm);
            // (the open menu, or the one put away fading as it stood)
            let look = match (self.menu, self.menu_fading()) {
                (Some(at), _) => Some((at, self.menu_more, self.menu_cols, 1.0, true)),
                (None, Some((at, out, more, cols))) => Some((at, more, cols, out, false)),
                _ => None,
            };
            if let Some((at, more, cols, out, live)) = look {
                let (r, items) = self.menu_layout_of(at, more, cols);
                // It fades in, its rows arriving one after the other, and a highlight follows
                // the mouse down them.
                let since = self.menu_since.filter(|_| live).map(|s| crate::ui::anim::since(s).as_secs_f32());
                let ease = crate::ui::anim::ease_out;
                let shown = since.map(|t| ease(t / MENU_IN)).unwrap_or(1.0) * out;
                let m = self.px(26.0);
                ghost(&mut pm, R { l: r.l - m, t: r.t - m, r: r.r + m, b: r.b + m }, shown, |pm| {
                    let bd = glass::backdrop(pm.as_ref().data(), w, h, r.l, r.t, r.w(), r.h());
                    glass::panel(pm, bd.as_ref(), r.l as f32, r.t as f32, r.w() as f32, r.h() as f32, 13.0 * sc, sc, 170);
                    let on = self.menu_hl_on.val();
                    let lit_row = if live { self.menu_hot() } else { None };
                    if on > 0.01 {
                        // (in the column of the row that is lit)
                        if let Some((_, first)) = lit_row.and_then(|i| items.get(i)).or(items.first()) {
                            let (x, y, mw, mh) = (first.l as f32, self.menu_hl.val().round(), first.w() as f32, first.h() as f32);
                            for (wd, a) in [(8.0, 8.0), (4.0, 16.0)] {
                                if let Some(path) = rrect(x, y, mw, mh, 8.0 * sc) {
                                    pm.stroke_path(&path, &paint(ACCENT, (a * on) as u8), &tiny_skia::Stroke { width: wd * sc, ..Default::default() }, tiny_skia::Transform::identity(), None);
                                }
                            }
                            fill_rrect(pm, x, y, mw, mh, 8.0 * sc, ACCENT_FILL, (235.0 * on) as u8);
                        }
                    }
                    let body_h = text::measure("Ag", Font::Body, sc).1;
                    let small_h = text::measure("Ag", Font::Small, sc).1;
                    let rows = self.menu_rows_of(more);
                    for (i, (mi, ir)) in items.iter().enumerate() {
                        let (_, label, key) = rows[i];
                        let edge;
                        let label = if *mi == Mi::Private && self.private_hidden() {
                            "Show private details"
                        } else if *mi == Mi::Edge {
                            // (what the edge is now: a pick takes the next)
                            let e = crate::config::get().cut_edge.min(2) as usize;
                            edge = format!("Freeform edge: {}", crate::output::EDGES[e]);
                            &edge
                        } else {
                            label
                        };
                        // (a row with choices of its own says so with a "›" at its end)
                        let key = if self.more_choices_of(more, *mi).is_some() { format!("{}   ›", crate::ui::keys(key)) } else { crate::ui::keys(key) };
                        let able = self.menu_enabled(*mi);
                        let hot = able && lit_row == Some(i);
                        // (each row a moment after the one above it)
                        let k = since.map(|t| ease((t - i as f32 * 0.014) / 0.13)).unwrap_or(1.0);
                        let dy = ((k - 1.0) * 6.0 * sc).round() as i32;
                        if Self::row_sep_of(more, *mi) {
                            fill_rect(pm, (ir.l + self.px(6.0)) as f32, (ir.t - self.px(5.0)) as f32, (ir.w() - self.px(12.0)) as f32, 1.0, layer(), la(22));
                        }
                        let fg = if !able {
                            dimmed()
                        } else if hot {
                            0xffffff
                        } else {
                            ink()
                        };
                        let icon = if *mi == Mi::Private && self.private_hidden() { Icon::Eye } else { mi_icon(*mi) };
                        // (what records is red here too, as its button on the toolbar is)
                        let icon_fg = if able && !hot && matches!(mi, Mi::Delay | Mi::Record | Mi::Gif) { VIDEO } else { fg };
                        draw_icon(pm, icon, (ir.l + self.px(18.0)) as f32, ((ir.t + ir.b) / 2 + dy) as f32, 18.0 * sc, icon_fg);
                        text::draw(pm.data_mut(), w as i32, h as i32, ir.l + self.px(38.0), ir.t + (ir.h() - body_h) / 2 + dy, label, Font::Body, fg, 255, sc);
                        if !key.is_empty() {
                            let kw = text::measure(&key, Font::Small, sc).0;
                            let kc = if !able {
                                dimmed()
                            } else if hot {
                                0xffffff
                            } else {
                                muted()
                            };
                            text::draw(pm.data_mut(), w as i32, h as i32, ir.r - self.px(11.0) - kw, ir.t + (ir.h() - small_h) / 2 + dy, &key, Font::Small, kc, 255, sc);
                        }
                    }
                });
            }
        }

        for (t, x, y, font, rgb) in &labels {
            text::draw(frame, w as i32, h as i32, *x, *y, t, *font, *rgb, 255, sc);
        }
    }
}
#[path = "radial.rs"]
pub mod radial;
#[path = "colors.rs"]
pub mod colors;
#[path = "count.rs"]
pub mod count;
#[path = "laid.rs"]
pub mod laid;
#[path = "backdrop.rs"]
pub mod backdrop;

#[cfg(test)]
#[path = "overlay_tests.rs"]
mod tests;

