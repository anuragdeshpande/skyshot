//! The clipboard history window on a Mac. What it shows is the shared ui/history.rs; the list
//! is src/history.rs. Here: the window, the mouse and keys, and putting an entry back on the
//! pasteboard.
//!
//! It opens with its shortcut or from the panel, in the middle of the screen the pointer is
//! on. A click or Return puts the entry on the pasteboard (and, with sharing on, sends it),
//! closes the window, gives the keyboard back to the app that had it and pastes there (Cmd+V is
//! sent to it, which needs Accessibility). A right click only copies. Esc, or a click anywhere
//! else, closes it.
//!
//! Pinned (the pin at its top right; `config.history_pinned`), the window stays open above
//! everything and is a panel that a click does not bring Skyshot forward with, so the app being
//! typed in keeps its keyboard and a click pastes straight into it. It is see-through while the
//! pointer is elsewhere and solid under it; it is moved by its header and opens where it was
//! left. Entries have pins of their own (history.rs).
//!
//! What is typed goes into the search field at its top (ui/history.rs: the list then shows what
//! has the words, texts by their text and pictures by the words read on them, src/history.rs
//! `read_pictures`); Delete takes a letter back, Option+Delete a word, Cmd+Delete all of it, and
//! Esc empties the field before it closes the window. The arrows and Return are the list's, as
//! before. The pinned window takes the keyboard only for its search, when its field is clicked
//! (without bringing Skyshot forward), and gives it back at a paste or at Esc.
//!
//! "Mark up" on a picture's row (or a right click on it) opens the picture in the capture
//! overlay (markup.rs): the window steps aside meanwhile and goes once the overlay is open.

use super::capture;
use super::ffi::*;
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT, NONACTIVATING};
use crate::config;
use crate::glass;
use crate::history::Entry;
use crate::ui::anim;
use crate::ui::history::{draw, follow, items, Did, Item, View, H, HEAD, M, ROWS, W};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2_foundation::NSString;
use objc2::{class, msg_send};
use objc2_foundation::{NSPoint, NSRect};
use std::cell::{Cell, RefCell};
use std::time::Instant;
use tiny_skia::Pixmap;

/// How see-through the pinned window is while the pointer is elsewhere (its opacity, 0 to 1).
const IDLE: f32 = 0.5;
/// The time of a frame while something moves (seconds).
const FRAME: f32 = 0.015;

struct Win {
    surface: Surface,
    bd: Option<Pixmap>,
    s: f32,
    view: View,
    /// The app that was in front, to hand the keyboard back to (where the text is pasted).
    before: Option<Retained<AnyObject>>,
    /// Whether the user was typing in a text field of that app when the window opened (asked
    /// before this window takes the keyboard): a click then pastes there, else only copies.
    before_types: bool,
    /// What the wheel has moved since the last row.
    wheel: f64,
    /// The history's change count when the list was last read (see `tick`).
    seen: u64,
    /// The window is being moved by its header: where the pointer and the window's corner
    /// were when the button went down (points; the pointer from the top of the screen).
    drag: Option<((f64, f64), NSPoint)>,
    /// How solid the window is, 0 (see-through: pinned, the pointer elsewhere) to 1.
    solid: f32,
    /// The pointer is over the window.
    inside: bool,
    /// The entry that was just pasted (true) or copied, and how far the sign of it has faded.
    flash: Option<((bool, String), f32, Did)>,
    /// The window that is not pinned, after a click on an entry: it stays for the sign of it
    /// (`signal::HOLD_S`) and then goes, and pastes (`held`). Clicks and keys wait meanwhile.
    hold: Option<Hold>,
    last: Instant,
    ticking: bool,
    /// The history as it is searched (ui/history.rs `Found`).
    found: crate::ui::history::Found,
    /// Stepped aside while a picture of it opens in the capture overlay (`Act::MarkUp`): it is
    /// not closed for losing the keyboard then, and comes back when the overlay did not open.
    hidden: bool,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
    /// Said once in this run: a click copies, but pasting needs Accessibility.
    static TOLD: Cell<bool> = const { Cell::new(false) };
    /// How many times the window was drawn (for the tests).
    static DRAWN: Cell<u32> = const { Cell::new(0) };
}

impl Win {
    /// Moves what is moving, draws, and shows. Asks for frames while anything still moves.
    fn render(&mut self) {
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        let mut moving = anim::approach(&mut self.solid, if self.view.pinned && !self.inside { 0.0 } else { 1.0 }, dt, 0.16);
        // (the sign of what was done: a pulse and a chip, ui/signal.rs; with less motion the
        // chip still shows, and fades)
        // (only for as long as the pulse lasts: the word is in a chip of its own window)
        if let Some((id, p, did)) = self.flash.take() {
            let p = p + dt / crate::ui::signal::CHIP_S;
            if !crate::ui::history::flash_over(p) {
                self.flash = Some((id, p, did));
                moving = true;
            }
        }
        // (the sign follows its entry, wherever that went in the list)
        self.view.flash = self.flash.as_ref().and_then(|(id, p, pasted)| self.view.entries.iter().position(|e| e.id() == *id).map(|row| (row, *p, *pasted)));
        DRAWN.with(|d| d.set(d.get() + 1));
        let (lw, lh) = (self.surface.w, self.surface.h);
        draw(&mut self.surface.buf, lw, lh, self.s, &self.view, self.bd.as_ref());
        self.surface.invalidate(None);
        // (the highlight gliding from row to row, the rows arriving)
        moving |= crate::ui::history::animating();
        if self.view.pinned {
            let a = IDLE + (1.0 - IDLE) * anim::ease_out(self.solid);
            unsafe {
                let _: () = msg_send![&*self.surface.win, setAlphaValue: a as f64];
            }
        }
        if moving && !self.ticking {
            super::start_timer(super::Timer::HistoryFrame, FRAME as f64);
            self.ticking = true;
        } else if !moving && self.ticking {
            super::stop_timer(super::Timer::HistoryFrame);
            self.ticking = false;
        }
    }

    fn item_at(&self, mx: i32, my: i32) -> Option<Item> {
        let (x, y) = (mx as f32 / self.s - M, my as f32 / self.s - M);
        items(&self.view).into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }

    /// Moves the list by some rows. It is drawn at once if the last frame is a frame's time
    /// old, otherwise on the next frame: a trackpad sends many small movements, and each is not
    /// drawn on its own.
    fn scroll(&mut self, by: isize) {
        let max = self.view.entries.len().saturating_sub(ROWS) as isize;
        let to = (self.view.scroll as isize + by).clamp(0, max) as usize;
        if to == self.view.scroll {
            return;
        }
        self.view.scroll = to;
        if self.ticking {
            return;
        }
        if self.last.elapsed().as_secs_f32() >= FRAME {
            self.render();
        } else {
            super::start_timer(super::Timer::HistoryFrame, FRAME as f64);
            self.ticking = true;
        }
    }

    /// Reads the list again, keeping the chosen entry chosen wherever it went. (The change
    /// count is read before the list: words read on a picture meanwhile show at the next look.)
    /// The list as it is now: the chosen entry stays chosen and, in a scrolled list, the entry
    /// at the top where it is; a new one rises in (`take_entries`, as on Windows).
    fn reload(&mut self) {
        (self.seen, self.found) = crate::ui::history::Found::snapshot();
        crate::ui::history::take_entries(&mut self.view, self.found.shown());
    }

    /// The search field changed: the list shows what has its words now, from the top.
    fn search(&mut self) {
        self.view.entries = self.found.shown();
        (self.view.selected, self.view.scroll) = (0, 0);
        // (another row, or none, lies under the pointer now)
        if self.view.hover.is_some() {
            self.rehover();
        }
        self.render();
    }

    /// The window's top left corner, shadow room included (points, from the top-left of the
    /// main screen).
    fn corner(&self) -> (f64, f64) {
        let f: NSRect = unsafe { msg_send![&*self.surface.win, frame] };
        let main_h = capture::screens().first().map(|s| s.h).unwrap_or(0.0);
        (f.origin.x, main_h - (f.origin.y + f.size.height))
    }

    /// Whether the pointer is over the window's card (not its shadow room).
    /// What is under the pointer now, worked out again (after the list changed under it).
    fn rehover(&mut self) {
        let (x, y) = self.corner();
        let (mx, my) = capture::mouse();
        let s = self.s as f64;
        self.view.hover = if self.pointer_inside() { self.item_at(((mx - x) * s) as i32, ((my - y) * s) as i32) } else { None };
    }

    fn pointer_inside(&self) -> bool {
        let (x, y) = self.corner();
        let (mx, my) = capture::mouse();
        let m = M as f64;
        mx >= x + m && mx < x + m + W as f64 && my >= y + m && my < y + m + H as f64
    }
}

pub fn is_open() -> bool {
    WIN.with(|w| w.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// The shortcut: opens the window, or closes it when it is open.
pub fn toggle() {
    if is_open() {
        close(false);
    } else {
        open();
    }
}

/// Opens the window: pinned, where it was left; otherwise in the middle of the screen the
/// pointer is on.
pub fn open() {
    // (the history is off and holds nothing: there is nothing to show, and a note says why, as
    // on Windows)
    if !crate::history::on() && crate::history::summary().is_empty() && !is_open() {
        crate::notify("Clipboard history is off", "Turn it on in Settings > General.");
        return;
    }
    open_at(None);
}

/// `at`: the window's top left corner, shadow room included (points).
fn open_at(at: Option<(f64, f64)>) {
    crate::ui::anim::set_reduced(super::settings::reduce_motion());
    if is_open() {
        return;
    }
    let cfg = config::get();
    let pinned = cfg.history_pinned;
    let m = M as f64;
    let want = at.or(if pinned { cfg.history_pos.map(|p| (p[0] as f64, p[1] as f64)) } else { None });
    let (mx, my) = match want {
        Some((x, y)) => (x + m + 100.0, y + m + 100.0),
        None => capture::mouse(),
    };
    let Some(screen) = capture::screen_at(mx, my) else { return };
    let (vx, vy, vw, vh) = screen.visible;
    // (the card's top left; kept on its screen: the place may be from another arrangement)
    let (x, y) = match want {
        Some((x, y)) => ((x + m).clamp(vx, (vx + vw - W as f64).max(vx)), (y + m).clamp(vy, (vy + vh - H as f64).max(vy))),
        None => (vx + (vw - W as f64) / 2.0, vy + (vh - H as f64) / 2.0),
    };
    let s = screen.scale as f32;
    let (pw, ph) = ((W * s) as i32, (H * s) as i32);
    let bd = capture::allowed()
        .then(|| capture::capture_points(x, y, W as f64, H as f64))
        .flatten()
        .and_then(|(bw, bh, px)| glass::backdrop(&px, bw as usize, bh as usize, 0, 0, pw, ph));
    // (pinned, it is a panel that never takes the keyboard nor brings Skyshot forward)
    let style = if pinned { NONACTIVATING } else { 0 };
    let Some(surface) = Surface::new_styled(Kind::History, x - m, y - m, W as f64 + 2.0 * m, H as f64 + 2.0 * m, screen.scale, LEVEL_FLOAT, !pinned, false, style) else { return };
    let before: Option<Retained<AnyObject>> = unsafe {
        let ws: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        msg_send![&*ws, frontmostApplication]
    };
    // (settled now, while that app still has its text field focused: see `types_in`)
    let before_types = before.as_ref().map(|a| types_in(unsafe { msg_send![&**a, processIdentifier] })).unwrap_or(false);
    crate::ui::history::opened();
    // (the window that is not pinned has the keyboard, and so has its search field)
    crate::ui::history::set_focus(!pinned);
    // (the list and the change count it is as new as, read as `reload` reads them)
    let (seen, found) = crate::ui::history::Found::snapshot();
    let view = View { entries: found.shown(), scroll: 0, selected: 0, hover: None, this: "This Mac", pinned, flash: None };
    let mut w = Win { surface, bd, s, view, before, before_types, wheel: 0.0, seen, drag: None, solid: 1.0, inside: true, flash: None, hold: None, last: Instant::now(), ticking: false, found, hidden: false };
    w.render();
    WIN.with(|c| *c.borrow_mut() = Some(w));
    WIN.with(|c| {
        if let Some(w) = c.borrow().as_ref() {
            w.surface.appear(!pinned);
        }
    });
    // (a look a few times a second: what arrived meanwhile, and where the pointer is)
    super::start_timer(super::Timer::History, 0.12);
}

/// While the window is open: what was copied meanwhile (here or on another computer) shows at
/// once, the chosen entry staying chosen; and the pinned window turns solid under the pointer.
pub fn tick() {
    WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return };
        let Some(w) = g.as_mut() else { return };
        let mut again = false;
        // (not while it shows the sign of a click before it goes: the entry stays in its row
        // under its sign, and does not jump to the top)
        if crate::history::changes() != w.seen && w.hold.is_none() {
            w.reload();
            w.rehover();
            again = true;
            super::log(&format!("history window: {} entries now", w.view.entries.len()));
        }
        if w.view.pinned {
            let inside = w.pointer_inside();
            if inside != w.inside {
                w.inside = inside;
                w.last = Instant::now();
                again = true;
            }
        }
        if again {
            w.render();
        }
    });
}

/// The frames of whatever is moving (the window turning solid, the sign of a paste).
pub fn frame() {
    WIN.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            match g.as_mut() {
                Some(w) => w.render(),
                None => super::stop_timer(super::Timer::HistoryFrame),
            }
        }
    });
}

/// Closes the window; `back` hands the keyboard back to the app that had it, so that Cmd+V
/// pastes there at once.
fn close(back: bool) {
    super::stop_timer(super::Timer::History);
    super::stop_timer(super::Timer::HistoryFrame);
    if let Some(mut w) = WIN.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        // (closed while it waited after a click (it lost the keyboard): nothing is pasted, but
        // the entry is on the pasteboard, and that is said, as on Windows)
        if w.hold.take().is_some() && super::signal::may_show() {
            crate::sound::play(crate::sound::Sound::TextCopied);
            super::signal::chip_by_pointer(Did::Copied.word());
        }
        // (its short way out, also after the hold of a click: fade.rs)
        super::fade::fade_out(w.surface);
        crate::ui::history::closed();
        if back && !w.view.pinned {
            if let Some(app) = &w.before {
                let _: bool = unsafe { msg_send![&**app, activateWithOptions: 0usize] };
            }
        }
    }
}

/// What a click or a key asks for; done after the window's state is let go.
enum Act {
    None,
    Close,
    /// Onto the pasteboard, and pasted where the user was.
    Paste(Entry),
    /// Onto the pasteboard only.
    Copy(Entry),
    /// The window's own pin.
    PinWindow,
    /// A picture, opened in the capture overlay to be marked up again.
    MarkUp(Entry),
    /// A click on the search field of the pinned window: it takes the keyboard for the search.
    Search,
    /// Esc in the pinned window, its search field empty: the keyboard goes back to the app
    /// that had it.
    Back,
}

fn click(w: &mut Win, item: Item, right: bool) -> Act {
    match item {
        // (a pill: the list shows text, screenshots or both)
        Item::Show(picture) if !right => {
            crate::ui::history::toggle_show(picture);
            w.reload();
            w.view.scroll = 0;
            w.render();
            Act::None
        }
        // (the search field: the window that is not pinned has the keyboard already)
        Item::Search if !right && w.view.pinned => Act::Search,
        Item::Erase if !right => {
            crate::ui::history::escape();
            w.search();
            Act::None
        }
        Item::Close if !right => Act::Close,
        Item::Pin if !right => Act::PinWindow,
        Item::Clear if !right => {
            // (the pinned entries stay; a list that could not be written is left as it was)
            let had = crate::ui::history::total();
            if !crate::history::clear() {
                crate::notify("Skyshot", "The history could not be cleared. Try again.");
            } else if crate::ui::history::cleared_any(had, crate::ui::history::total()) && super::signal::may_show() {
                // (said by the pointer: only that it was done, nothing of what went)
                super::signal::chip_by_pointer(crate::ui::history::CLEARED);
            }
            w.reload();
            w.view.scroll = 0;
            // (other rows lie under the pointer now)
            w.rehover();
            w.render();
            Act::None
        }
        Item::RowPin(i) if !right => {
            let Some(e) = w.view.entries.get(i).cloned() else { return Act::None };
            let (pic, id) = e.id();
            let done = match crate::history::pin(pic, &id, !e.pinned) {
                // (the other computers of the group hold it pinned, or not, too)
                Ok(now) => {
                    crate::sync::pin_changed(&now);
                    true
                }
                // (why it was not pinned: too many pinned, or the picture not written to disk)
                Err(why) => {
                    crate::notify("Skyshot", &why.message());
                    false
                }
            };
            // The entry moves (pinned ones stand first): it is chosen where it went, kept in
            // view, and its row says what was done; what is under the pointer is worked out
            // again, so a second click there is not on another entry's pin unawares.
            w.reload();
            if done {
                let key = e.id();
                if let Some(row) = w.view.entries.iter().position(|x| x.id() == key) {
                    w.view.selected = row;
                    crate::ui::history::follow(&mut w.view);
                }
                // (not while a capture or a recording is under way: it would be in it; the pulse
                // not with less motion, the word by the pointer even so)
                let did = if e.pinned { Did::Unpinned } else { Did::Pinned };
                if super::signal::may_show() {
                    if !anim::reduced() {
                        w.flash = Some((key, 0.0, did));
                        w.last = Instant::now();
                    }
                    super::signal::chip_by_pointer(did.word());
                }
            }
            w.rehover();
            w.render();
            Act::None
        }
        // ("Mark up" on a picture's row; a right click anywhere on that row does the same)
        Item::RowEdit(i) => w.view.entries.get(i).cloned().map(Act::MarkUp).unwrap_or(Act::None),
        Item::Row(i) => match w.view.entries.get(i).cloned() {
            Some(e) if right && crate::ui::history::marks_up(&e) => Act::MarkUp(e),
            Some(e) if right => Act::Copy(e),
            Some(e) => Act::Paste(e),
            None => Act::None,
        },
        _ => Act::None,
    }
}

/// Puts an entry on the pasteboard (and, with sharing on, sends it; it also goes to the top of
/// the history, or stays in its place when pinned). False when the pasteboard did not take it.
fn put(e: &Entry) -> bool {
    if e.is_image() {
        super::clip::copy_image_again(e)
    } else {
        super::clip::copy_again(&e.text)
    }
}

/// Sends Cmd+V to the app in front, `after` seconds from now (once it has the keyboard back,
/// when this window had taken it). That needs Accessibility; without it the entry is only
/// copied, and that is said once. A test run sends keys only when it asks to
/// (`SKYSHOT_HISTORY_KEYS=1`): it must not type into the user's apps.
/// Whether Cmd+V can be sent at all (without Accessibility it cannot; that is said once).
fn can_send_keys() -> bool {
    // (the Mac App Store build never pastes: that needs Accessibility, which a sandboxed app
    // cannot have. A click copies, and the history says so)
    if cfg!(feature = "appstore") {
        return false;
    }
    if super::test_mode() && super::test_env("SKYSHOT_HISTORY_KEYS").as_deref() != Some("1") {
        return true;
    }
    if !unsafe { AXIsProcessTrusted() } {
        if !TOLD.with(|t| t.replace(true)) {
            crate::notify("Copied: paste it with Cmd+V", "To paste with a click, allow Skyshot under Privacy & Security > Accessibility");
        }
        return false;
    }
    true
}

/// Whether the app `pid` has a text field focused, where Cmd+V would paste: its focused
/// element (asked through Accessibility, 0.1 s at most) is a text field, text area, combo box
/// or search field, or editable (web text fields included). False when unsure: without the
/// Accessibility permission, when the app does not answer, or for nothing focused.
/// For the live test: what Accessibility says of the app's focus (its error codes and role).
pub fn focus_said(pid: i32) -> String {
    unsafe {
        let app = AXUIElementCreateApplication(pid);
        if app.is_null() {
            return "no app element".into();
        }
        AXUIElementSetMessagingTimeout(app, 0.5);
        let mut out = String::new();
        for name in ["AXFocusedUIElement", "AXFocusedWindow"] {
            let a = NSString::from_str(name);
            let mut v: Ref = std::ptr::null();
            let e = AXUIElementCopyAttributeValue(app, Retained::as_ptr(&a) as Ref, &mut v);
            out += &format!("{name}: error {e}");
            if e == 0 && !v.is_null() {
                let r = NSString::from_str("AXRole");
                let mut role: Ref = std::ptr::null();
                if AXUIElementCopyAttributeValue(v, Retained::as_ptr(&r) as Ref, &mut role) == 0 && !role.is_null() {
                    let s = role as *const NSString;
                    out += &format!(" role {}", (*s));
                    CFRelease(role);
                }
                CFRelease(v);
            }
            out += "; ";
        }
        CFRelease(app);
        out
    }
}

pub fn types_in(pid: i32) -> bool {
    if pid <= 0 || !unsafe { AXIsProcessTrusted() } {
        return false;
    }
    unsafe {
        let attr = |name: &str| NSString::from_str(name);
        let app = AXUIElementCreateApplication(pid);
        if app.is_null() {
            return false;
        }
        AXUIElementSetMessagingTimeout(app, 0.1);
        let mut focused: Ref = std::ptr::null();
        let a = attr("AXFocusedUIElement");
        let ok = AXUIElementCopyAttributeValue(app, Retained::as_ptr(&a) as Ref, &mut focused) == 0 && !focused.is_null();
        CFRelease(app);
        if !ok {
            return false;
        }
        AXUIElementSetMessagingTimeout(focused, 0.1);
        let copy = |name: &str| -> Option<Retained<AnyObject>> {
            let a = attr(name);
            let mut v: Ref = std::ptr::null();
            (AXUIElementCopyAttributeValue(focused, Retained::as_ptr(&a) as Ref, &mut v) == 0 && !v.is_null()).then(|| Retained::from_raw(v as *mut AnyObject)).flatten()
        };
        let role = copy("AXRole").map(|r| {
            let s: *const NSString = Retained::as_ptr(&r) as *const NSString;
            (*s).to_string()
        });
        let mut typing = matches!(role.as_deref(), Some("AXTextField" | "AXTextArea" | "AXComboBox" | "AXSearchField"));
        if !typing {
            // (editable: a web page's text box, a field of a program drawn by itself)
            typing = copy("AXEditable").map(|v| -> bool { msg_send![&*v, boolValue] }).unwrap_or(false);
        }
        if !typing {
            let mut settable = 0u8;
            let v = attr("AXValue");
            let value_settable = AXUIElementIsAttributeSettable(focused, Retained::as_ptr(&v) as Ref, &mut settable) == 0 && settable != 0;
            typing = value_settable && copy("AXSelectedTextRange").is_some();
        }
        CFRelease(focused);
        typing
    }
}

/// `SKYSHOT_TYPES_TEST=1`: a window of the test's own with a text field in it is put in front,
/// the field focused, and `types_in` asked of Skyshot itself (it must say typing); then the
/// window itself is focused, with no field (it must say not). The log says ("types test: ...")
/// whether Accessibility is allowed, and each answer. Nothing of any other app is touched.
pub fn types_test() {
    let me = std::process::id() as i32;
    super::log(&format!("types test: Accessibility allowed {}", unsafe { AXIsProcessTrusted() }));
    unsafe {
        let mtm = objc2::MainThreadMarker::new().expect("main thread");
        let _ = mtm;
        let frame = objc2_foundation::NSRect::new(objc2_foundation::NSPoint::new(200.0, 200.0), objc2_foundation::NSSize::new(320.0, 120.0));
        let win: Allocated<AnyObject> = msg_send![class!(NSWindow), alloc];
        // (titled, closable)
        let win: Retained<AnyObject> = msg_send![win, initWithContentRect: frame, styleMask: 3usize, backing: 2usize, defer: false];
        let _: () = msg_send![&*win, setReleasedWhenClosed: false];
        let field_frame = objc2_foundation::NSRect::new(objc2_foundation::NSPoint::new(20.0, 40.0), objc2_foundation::NSSize::new(280.0, 24.0));
        let field: Allocated<AnyObject> = msg_send![class!(NSTextField), alloc];
        let field: Retained<AnyObject> = msg_send![field, initWithFrame: field_frame];
        let content: Retained<AnyObject> = msg_send![&*win, contentView];
        let _: () = msg_send![&*content, addSubview: &*field];
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![&*app, activateIgnoringOtherApps: true];
        let _: () = msg_send![&*win, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
        let _: bool = msg_send![&*win, makeFirstResponder: &*field];
        let keep = (win, field);
        // (asked from a thread of its own: this app's main thread is what answers it)
        let ask = move |what: &'static str| {
            std::thread::spawn(move || super::log(&format!("types test: {what}: typing {} ({})", types_in(me), focus_said(me))));
        };
        super::later(0.6, move || {
            ask("a text field focused");
            let again = keep.clone();
            super::later(0.4, move || {
                let keep = again;
                let (win, _field) = &keep;
                let _: bool = msg_send![&**win, makeFirstResponder: std::ptr::null::<AnyObject>()];
                ask("no field focused");
            });
            super::later(1.0, move || {
                let (win, _f) = &keep;
                let _: () = msg_send![&**win, close];
                super::log("types test: done");
                super::later(0.3, super::quit);
            });
        });
    }
}

/// The process id of the app in front (0 when none is).
fn front_pid() -> i32 {
    unsafe {
        let ws: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        let app: Option<Retained<AnyObject>> = msg_send![&*ws, frontmostApplication];
        app.map(|a| msg_send![&*a, processIdentifier]).unwrap_or(0)
    }
}

/// `expect`: the app the keys are meant for. When another one is in front by then, nothing is
/// sent (it would paste into the wrong place): the entry stays copied, and that is said.
/// The number of the latest paste asked for: a paste waiting to send its keys goes only if it
/// is still the latest, and the pasteboard still holds what it put there.
static PASTE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn paste_keys(after: f64, expect: i32, id: (bool, String)) {
    let seq = PASTE_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let board = super::clip::pasteboard_changes();
    super::later(after, move || unsafe {
        if PASTE_SEQ.load(std::sync::atomic::Ordering::SeqCst) != seq || super::clip::pasteboard_changes() != board {
            // (a newer paste, or something else copied meanwhile: this one is not sent)
            super::log("history: a paste overtaken by a newer one, or by another copy: not sent");
            said(&id, Did::Copied);
            return;
        }
        if front_pid() != expect {
            super::log("history: the app in front changed: nothing pasted, only copied");
            if !said(&id, Did::Copied) {
                crate::notify("Copied: paste it with Cmd+V", "Another app came to the front, so nothing was pasted.");
            }
            return;
        }
        if super::test_mode() && super::test_env("SKYSHOT_HISTORY_KEYS").as_deref() != Some("1") {
            super::log("history: Cmd+V would be sent now (a test sends no keys)");
            said(&id, Did::Pasted);
            return;
        }
        // (V is key 9; the Command flag goes with both its press and its release. Both are
        // made before either is sent: never a press without its release.)
        let down = CGEventCreateKeyboardEvent(std::ptr::null(), 9, true);
        let up = CGEventCreateKeyboardEvent(std::ptr::null(), 9, false);
        if down.is_null() || up.is_null() {
            for e in [down, up] {
                if !e.is_null() {
                    CFRelease(e);
                }
            }
            if !said(&id, Did::Copied) {
                crate::notify("Copied: paste it with Cmd+V", "The keys could not be sent, so nothing was pasted.");
            }
            return;
        }
        for e in [down, up] {
            CGEventSetFlags(e, 0x0010_0000);
            CGEventPost(0, e);
            CFRelease(e);
        }
        said(&id, Did::Pasted);
    });
}

/// The pinned window's row of that entry says what was done (false when there is no such
/// window to say it).
/// Also, for either window, the word of what was done by the pointer: only now is it known
/// whether the keys went ("Pasted") or the entry is only on the pasteboard ("Copied").
fn said(id: &(bool, String), did: Did) -> bool {
    let pinned = WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return false };
        let Some(w) = g.as_mut() else { return false };
        if !w.view.pinned {
            return false;
        }
        // (asked again now: a result that comes after a recording began must not pulse)
        let row = w.view.entries.iter().position(|x| x.id() == *id);
        if super::signal::may_show() && !anim::reduced() && row.is_some_and(|r| crate::ui::history::row_in_view(&w.view, r)) {
            w.flash = Some((id.clone(), 0.0, did));
            w.last = Instant::now();
            w.render();
        }
        super::log(&format!("history: the row says {}", did.word()));
        true
    });
    if super::signal::may_show() {
        super::signal::chip_by_pointer(did.word());
    }
    pinned
}

fn perform(act: Act) {
    match act {
        Act::None => {}
        Act::Close => close(true),
        Act::PinWindow => {
            // The other kind of window (one takes the keyboard, the other never does), turned
            // into in place: no closing, no fading in, no rows arriving again.
            let at = WIN.with(|c| c.borrow().as_ref().map(|w| w.corner()));
            let now = !config::get().history_pinned;
            config::update(|c| {
                c.history_pinned = now;
                if let (true, Some((x, y))) = (now, at) {
                    c.history_pos = Some([x.round() as i32, y.round() as i32]);
                }
            });
            let in_place = WIN.with(|c| c.borrow().as_ref().map(|w| w.surface.set_kind(!now)).unwrap_or(false));
            if !in_place {
                // (this macOS cannot turn a window into the other kind: a new one is made)
                close(!now);
                open_at(at);
                return;
            }
            WIN.with(|c| {
                let Ok(mut g) = c.try_borrow_mut() else { return };
                let Some(w) = g.as_mut() else { return };
                w.view.pinned = now;
                // (its pin's tile pulses once: what was clicked answers, as a row does)
                if super::signal::may_show() {
                    crate::ui::history::window_pinned();
                }
                // (pinned, it has the keyboard only while its search field is clicked)
                crate::ui::history::set_focus(!now);
                if now {
                    // (the keyboard goes back to the app that had it: pasting goes there)
                    w.inside = w.pointer_inside();
                    if let Some(app) = &w.before {
                        let _: bool = unsafe { msg_send![&**app, activateWithOptions: 0usize] };
                    }
                } else {
                    // (it takes the keyboard; the app in front now is the one to paste into)
                    w.before = unsafe {
                        let ws: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
                        msg_send![&*ws, frontmostApplication]
                    };
                    w.before_types = w.before.as_ref().map(|a| types_in(unsafe { msg_send![&**a, processIdentifier] })).unwrap_or(false);
                    w.solid = 1.0;
                    unsafe {
                        let _: () = msg_send![&*w.surface.win, setAlphaValue: 1.0f64];
                    }
                    w.surface.show(true);
                }
                w.last = Instant::now();
                w.render();
            });
        }
        Act::Search => {
            // (the pinned panel takes the keys without bringing Skyshot forward: the app in front
            // stays the one a paste goes to)
            WIN.with(|c| {
                let Ok(mut g) = c.try_borrow_mut() else { return };
                let Some(w) = g.as_mut() else { return };
                w.surface.take_keys(true);
                if crate::ui::history::set_focus(true) {
                    w.render();
                }
            });
        }
        Act::Back => give_keys_back(),
        Act::MarkUp(e) => {
            // The picture as it is kept, whole, see-through pixels and all.
            let img = crate::history::image_png(&e).as_deref().and_then(crate::output::decode_png_clear).map(|(img, _)| img);
            let Some(img) = img else {
                crate::notify("Skyshot", "That screenshot could not be opened.");
                return;
            };
            // (the overlay cannot open now: the window stays as it is, and nothing flickers)
            if let Err(why) = super::overlay::can_open() {
                crate::notify("Skyshot", why.words());
                return;
            }
            // (unpinned, this window has the keyboard: when the overlay closes, it goes back to
            // the app that had it before this window opened)
            let hand_back = WIN.with(|c| c.borrow().as_ref().filter(|w| !w.view.pinned).and_then(|w| w.before.clone()));
            match super::markup::mark_up(img, hide_for_overlay, super::overlay::try_open_picture, || close(false), |_| show_again()) {
                Ok(()) => super::overlay::give_keys_back_to(hand_back),
                Err(why) => crate::notify("Skyshot", why.words()),
            }
        }
        Act::Paste(e) => put_and(e, true),
        Act::Copy(e) => put_and(e, false),
    }
}

/// See `Act::MarkUp`: the window goes off the screen, and out of the screen's picture, but
/// stays. (Its losing the keyboard meanwhile is not taken for a click elsewhere: `hidden`.)
fn hide_for_overlay() {
    WIN.with(|c| {
        if let Some(w) = c.borrow_mut().as_mut() {
            w.hidden = true;
        }
        // (held only to be read: what macOS says while the window goes finds it busy, and is
        // let pass)
        if let Some(w) = c.borrow().as_ref() {
            super::markup::step_aside(&w.surface);
        }
    });
}

/// See `Act::MarkUp`: the overlay did not open. The window is back where it was, as it was
/// (its search, its place in the list), with the keyboard unless it is pinned; the caller says
/// why, once.
fn show_again() {
    WIN.with(|c| {
        if let Some(w) = c.borrow().as_ref() {
            super::markup::step_back(&w.surface, !w.view.pinned, false);
        }
        if let Some(w) = c.borrow_mut().as_mut() {
            w.hidden = false;
            w.last = Instant::now();
            w.rehover();
            w.render();
        }
    });
}

/// The pinned window gives the keyboard it took for its search back to the app in front.
fn give_keys_back() {
    WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return };
        let Some(w) = g.as_mut().filter(|w| w.view.pinned) else { return };
        w.surface.give_keys_back();
        if crate::ui::history::set_focus(false) {
            w.render();
        }
    });
}

/// Puts the entry on the pasteboard and, for a paste, sends Cmd+V to where the user was. The
/// pinned window stays open and its row says what was done; the other kind closes.
fn put_and(e: Entry, paste: bool) {
    // The keys go to the app that was in front at the click: the one before this window took
    // the keyboard, or, beside the pinned window that never takes it, the one in front now.
    // (taken before the clipboard work, which takes a while for a large picture)
    let expect = WIN.with(|c| {
        let g = c.borrow();
        let w = g.as_ref()?;
        if w.view.pinned {
            Some(front_pid())
        } else {
            w.before.as_ref().map(|a| unsafe { msg_send![&**a, processIdentifier] })
        }
    });
    // (a test can ask for another app to seem in front by then: `SKYSHOT_HISTORY_OTHER_FRONT=1`)
    let expect = if super::test_env("SKYSHOT_HISTORY_OTHER_FRONT").is_some() { Some(-1) } else { expect };
    let expect = expect.filter(|&p| p != 0 && p != std::process::id() as i32);
    // It pastes only where the user was typing (a text field focused there): settled as the
    // window opened, or for the pinned window by the app in front at the click; else a click
    // only copies, says "Copied", and sends nothing (owner's choice, as on Windows).
    let typing = WIN.with(|c| c.borrow().as_ref().map(|w| if w.view.pinned { expect.map(types_in).unwrap_or(false) } else { w.before_types })).unwrap_or(false);
    let typing = typing || super::test_env("SKYSHOT_HISTORY_TYPING").is_some();
    let paste = paste && typing;
    // (the pinned window searched has the keyboard: it goes back first, for Cmd+V to land there)
    give_keys_back();
    if !put(&e) {
        crate::notify("Skyshot", if e.is_image() { "That screenshot could not be copied." } else { "That could not be copied. Try again." });
        return;
    }
    // (with no app known to paste into, nothing is sent: it is only copied, and that is said)
    let keys = paste && expect.is_some() && can_send_keys();
    let pinned = WIN.with(|c| {
        let mut g = c.borrow_mut();
        let Some(w) = g.as_mut() else { return false };
        if w.view.pinned {
            w.reload();
            // (the row says "Pasted" only once the keys were sent: see `paste_keys`)
            if !keys {
                if super::signal::may_show() {
                    if !anim::reduced() {
                        w.flash = Some((e.id(), 0.0, Did::Copied));
                        w.last = Instant::now();
                    }
                    super::signal::chip_by_pointer(Did::Copied.word());
                }
            }
            w.render();
        }
        w.view.pinned
    });
    // (the quiet click of the sign that something was done, ui/signal.rs)
    crate::sound::play(crate::sound::Sound::TextCopied);
    let hold = Hold { paste, keys, expect, id: e.id() };
    if !pinned {
        // The row shows the sign first, the window waiting for it; only then does it close
        // and paste (as on Windows, win/history.rs `click_then`). With nothing to show it on,
        // or while a capture or a recording is under way, at once.
        let shown = super::signal::may_show() && sign(&e, if paste { Did::Pasted } else { Did::Copied });
        // (a copy is done already: "Copied" by the pointer now, in a chip of its own that stays
        // while the window goes. A paste says its word only once the keys went: `said`, from
        // `paste_keys`)
        if !(paste && keys) && super::signal::may_show() {
            super::signal::chip_by_pointer(Did::Copied.word());
        }
        if shown {
            wait_for_sign(hold);
        } else {
            held(hold);
        }
        return;
    }
    if let (true, Some(pid)) = (keys, expect) {
        paste_keys(0.03, pid, e.id());
    }
}

/// What the window that is not pinned still has to do once the sign of a click was seen.
#[derive(Clone)]
struct Hold {
    paste: bool,
    /// Whether Cmd+V can be sent (`can_send_keys`), to `expect`.
    keys: bool,
    expect: Option<i32>,
    id: (bool, String),
}

/// The wait (`signal::HOLD_S`): the window keeps what is left to do, and takes no clicks or
/// keys meanwhile.
fn wait_for_sign(hold: Hold) {
    let kept = WIN.with(|c| {
        let mut g = c.borrow_mut();
        let Some(w) = g.as_mut() else { return false };
        w.hold = Some(hold.clone());
        true
    });
    if !kept {
        return held(hold);
    }
    super::later(crate::ui::signal::HOLD_S as f64, || {
        let hold = WIN.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().and_then(|w| w.hold.take())));
        if let Some(h) = hold {
            held(h);
        }
    });
}

/// After the sign: the window closes, giving the keyboard back to the app the user was typing
/// in; for a paste, Cmd+V goes there. When it could not, the entry is on the pasteboard and a
/// note says so.
fn held(hold: Hold) {
    close(true);
    if hold.paste && !hold.keys && hold.expect.is_none() {
        crate::notify("Copied: paste it with Cmd+V", "Skyshot could not tell where to paste it.");
    }
    if let (true, Some(pid)) = (hold.keys, hold.expect) {
        // (the app that had the keyboard needs a moment to have it back)
        paste_keys(0.15, pid, hold.id);
    }
}

/// The row of an entry pulses for what was done with it (ui/signal.rs). (Its word is in a chip
/// by the pointer: `put_and`, `said`.) False when there is nothing to
/// see: no window, no such row, its row scrolled out of sight, or less motion (no pulse then):
/// the window then goes at once, with no wait.
fn sign(e: &Entry, did: Did) -> bool {
    if anim::reduced() {
        return false;
    }
    WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return false };
        let Some(w) = g.as_mut() else { return false };
        let id = e.id();
        if !w.view.entries.iter().position(|x| x.id() == id).is_some_and(|row| crate::ui::history::row_in_view(&w.view, row)) {
            return false;
        }
        w.flash = Some((id, 0.0, did));
        w.last = Instant::now();
        w.render();
        true
    })
}

/// (before the screen is taken) The sign of what was done goes at once: it is never in a
/// screenshot. True when there was one.
pub fn hush() -> bool {
    WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return false };
        let pin = crate::ui::history::hush_pin();
        let Some(w) = g.as_mut().filter(|w| w.flash.is_some() || pin) else { return false };
        w.flash = None;
        w.render();
        true
    })
}

/// For the live test: the sign on a row (its entry's words, how far it has come, what was
/// done), and whether the window waits before it goes.
pub fn test_sign() -> Option<(Option<(f32, Did)>, bool)> {
    WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|w| (w.flash.as_ref().map(|f| (f.1, f.2)), w.hold.is_some()))))
}

pub fn event(ev: Ev) {
    let act = WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return Act::None };
        let Some(w) = g.as_mut() else { return Act::None };
        // (showing the sign of a click before it goes: no other click or key is taken)
        if w.hold.is_some() && matches!(ev, Ev::MouseUp(..) | Ev::RightUp(..) | Ev::MouseDown(..) | Ev::Key(_) | Ev::Wheel(..)) {
            return Act::None;
        }
        match ev {
            Ev::Draw(dirty) => {
                w.surface.blit(dirty);
                Act::None
            }
            // (moved to a screen with another scaling: drawn anew at it, its glass too)
            Ev::Rescale(k) => {
                if w.surface.rescale(k) {
                    w.s = k as f32;
                    w.bd = w.surface.glass_behind(M as f64, W as f64, H as f64);
                    w.render();
                }
                Act::None
            }
            // The header moves the window (its pin and × excepted), as a title bar would.
            Ev::MouseDown(x, y) => {
                let (dx, dy) = (x as f32 / w.s - M, y as f32 / w.s - M);
                if (0.0..HEAD).contains(&dy) && (0.0..W - 96.0).contains(&dx) {
                    let frame: NSRect = unsafe { msg_send![&*w.surface.win, frame] };
                    w.drag = Some((capture::mouse(), frame.origin));
                }
                Act::None
            }
            Ev::MouseMove(_, _) if w.drag.is_some() => {
                if let Some(((mx, my), o)) = w.drag {
                    let (nx, ny) = capture::mouse();
                    // (AppKit counts upwards, the pointer downwards)
                    let to = NSPoint::new(o.x + (nx - mx), o.y - (ny - my));
                    unsafe {
                        let _: () = msg_send![&*w.surface.win, setFrameOrigin: to];
                    }
                }
                Act::None
            }
            Ev::MouseUp(_, _) if w.drag.is_some() => {
                w.drag = None;
                let (x, y) = w.corner();
                // (pinned, it opens where it was put)
                if w.view.pinned {
                    config::update(|c| c.history_pos = Some([x.round() as i32, y.round() as i32]));
                }
                super::log(&format!("history window moved to {x:.0}, {y:.0}"));
                Act::None
            }
            Ev::MouseMove(x, y) => {
                let h = w.item_at(x, y);
                if h != w.view.hover {
                    w.view.hover = h;
                    if let Some(Item::Row(i)) = h {
                        w.view.selected = i;
                    }
                    w.render();
                }
                Act::None
            }
            Ev::Exited => {
                if w.view.hover.take().is_some() {
                    w.render();
                }
                Act::None
            }
            // A click pastes; a right click only copies.
            Ev::MouseUp(x, y) => w.item_at(x, y).map(|i| click(w, i, false)).unwrap_or(Act::None),
            Ev::RightUp(x, y) => w.item_at(x, y).map(|i| click(w, i, true)).unwrap_or(Act::None),
            Ev::Wheel(dy, precise) => {
                w.wheel += if precise { dy / 20.0 } else { dy.signum() };
                let rows = w.wheel.trunc();
                if rows != 0.0 {
                    w.wheel -= rows;
                    w.scroll(-rows as isize);
                }
                Act::None
            }
            // Up and Down choose, Return pastes, Esc empties the search field and then closes;
            // what else is typed goes into the search field (the pinned window has keys only
            // while its search field has the keyboard).
            Ev::Key(k) => match k.code {
                125 | 126 if !w.view.entries.is_empty() => {
                    let n = w.view.entries.len();
                    w.view.selected = if k.code == 125 { (w.view.selected + 1).min(n - 1) } else { w.view.selected.saturating_sub(1) };
                    w.view.hover = None;
                    follow(&mut w.view);
                    w.render();
                    Act::None
                }
                36 | 76 => click(w, Item::Row(w.view.selected), false),
                53 if crate::ui::history::escape() => {
                    w.search();
                    Act::None
                }
                // (the pinned window stays open: Esc gives the keyboard back)
                53 if w.view.pinned => Act::Back,
                53 => Act::Close,
                _ if crate::ui::history::SEARCH => {
                    if typed(&k) {
                        w.search();
                    }
                    Act::None
                }
                _ => Act::None,
            },
            // (clicked somewhere else: the window goes, as a menu would; a pinned one stays,
            // its search field without the keyboard now; and not while it stepped aside for a
            // picture opening in the overlay)
            Ev::ResignKey if !w.view.pinned && !w.hidden => Act::Close,
            Ev::ResignKey if w.view.pinned => {
                w.surface.take_keys(false);
                if crate::ui::history::set_focus(false) {
                    w.render();
                }
                Act::None
            }
            _ => Act::None,
        }
    });
    perform(act);
}

/// A key for the search field: Delete takes back a letter (with Option a word, with Cmd all
/// of it); a key that types something adds it. True when the field changed. (The other keys,
/// the arrows, Tab and those with Cmd or Ctrl held, type nothing here.)
fn typed(k: &super::surface::KeyEv) -> bool {
    match k.code {
        // (Delete, the key left of the Backspace's place on a Mac's keyboard)
        51 if k.cmd => crate::ui::history::escape(),
        51 => crate::ui::history::erase(k.opt),
        _ if k.cmd || k.ctrl => false,
        _ => {
            let mut changed = false;
            // (AppKit gives the keys that type nothing, the arrows, F1 and so on, letters of
            // their own in this range: they are not text)
            for c in k.chars.chars().filter(|c| !('\u{f700}'..='\u{f8ff}').contains(c)) {
                changed |= crate::ui::history::type_char(c);
            }
            changed
        }
    }
}

/// For the tests: `SKYSHOT_HISTORY_TEST=folder` opens the window, saves a picture of the
/// screen, goes one entry down (`SKYSHOT_HISTORY_PICK=n`: to entry n) and clicks it (a test
/// sends no Cmd+V unless `SKYSHOT_HISTORY_KEYS=1`). `SKYSHOT_HISTORY_IMAGE=file.png` first adds
/// that PNG as a copied screenshot; a picture copied back is written as `pasted.png` from the
/// (test) pasteboard. `SKYSHOT_HISTORY_CLEAR=1` clicks Clear all (Clear unpinned) instead; `SKYSHOT_HISTORY_STAY`
/// only opens it; `SKYSHOT_HISTORY_PIN_ROW=n` pins entry n and `SKYSHOT_HISTORY_PIN_WINDOW=1`
/// pins the window, before the rest.
pub fn test_drive(dir: std::path::PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    if let Some(png) = super::test_env("SKYSHOT_HISTORY_IMAGE").and_then(|p| std::fs::read(p).ok()) {
        if let Some(img) = crate::output::decode_png(&png) {
            crate::history::add_image(&img, &png, None);
            super::log(&format!("history test: added a {} x {} screenshot", img.w, img.h));
        }
    }
    open();
    super::later(1.0, move || {
        super::log(&format!("history test: drawn {} times in the first second; still moving {}", DRAWN.with(|d| d.get()), crate::ui::history::animating()));
        // (`SKYSHOT_HISTORY_PILLS=1`: Text off, then Pictures off (refused: the last one on
        // stays on), then Text on again: what the list shows each time)
        if super::test_env("SKYSHOT_HISTORY_PILLS").is_some() {
            let what = || WIN.with(|c| c.borrow().as_ref().map(|w| format!("{} text, {} pictures", w.view.entries.iter().filter(|e| e.image.is_empty()).count(), w.view.entries.iter().filter(|e| !e.image.is_empty()).count())).unwrap_or_default());
            super::log(&format!("history test: pills, at first {}", what()));
            for (picture, said) in [(false, "Text"), (true, "Pictures"), (false, "Text")] {
                WIN.with(|c| {
                    if let Some(w) = c.borrow_mut().as_mut() {
                        let _ = click(w, Item::Show(picture), false);
                    }
                });
                let cfg = crate::config::get();
                super::log(&format!("history test: a click on {said}: text {}, pictures {}; the list {}", cfg.history_text, cfg.history_pictures, what()));
            }
        }
        if let Some(n) = super::test_env("SKYSHOT_HISTORY_PIN_ROW").and_then(|n| n.parse::<usize>().ok()) {
            WIN.with(|c| {
                if let Some(w) = c.borrow_mut().as_mut() {
                    let _ = click(w, Item::RowPin(n), false);
                }
            });
            let e = crate::history::entries();
            super::log(&format!("history test: pinned row {n}; the first entry now {:?}, pinned {}", e.first().map(|e| e.text.clone()), e.first().map(|e| e.pinned).unwrap_or(false)));
            // (a pin refused: what the corner card says)
            super::log(&format!("history test: the card says {:?}", super::toast::test_state().map(|t| (t.0, t.1))));
            WIN.with(|c| {
                if let Some(w) = c.borrow().as_ref() {
                    let chosen = w.view.entries.get(w.view.selected).map(|e| (e.text.clone(), e.pinned));
                    super::log(&format!("history test: chosen now {chosen:?}; the row says {:?}; under the still pointer now {:?}", w.flash.as_ref().map(|f| f.2.word()), w.view.hover));
                }
            });
        }
        if let Some(how) = super::test_env("SKYSHOT_HISTORY_PIN_WINDOW") {
            // (`=2`: pinned, and a moment later unpinned again)
            let win = || WIN.with(|c| c.borrow().as_ref().map(|w| Retained::as_ptr(&w.surface.win) as usize).unwrap_or(0));
            let first = win();
            let drawn = DRAWN.with(|d| d.get());
            perform(Act::PinWindow);
            super::log(&format!("history test: window pinned {}; the same window {}; drawn {} more", config::get().history_pinned, win() == first, DRAWN.with(|d| d.get()) - drawn));
            let key = || WIN.with(|c| c.borrow().as_ref().map(|w| unsafe { msg_send![&*w.surface.win, isKeyWindow] }).unwrap_or(false));
            super::later(0.4, move || {
                super::log(&format!("history test: pinned, it has the keyboard: {}", key()));
                if how == "2" {
                    perform(Act::PinWindow);
                    super::later(0.4, move || super::log(&format!("history test: unpinned {}; the same window {}; it has the keyboard: {}", !config::get().history_pinned, win() == first, key())));
                }
            });
        }
        let shoot = |dir: &std::path::Path, name: &str| {
            if let Some(s) = capture::screens().first() {
                if let Some((w, h, px)) = capture::capture_points(s.x, s.y, s.w, s.h) {
                    let img = crate::output::Image { w: w as u32, h: h as u32, px };
                    let _ = std::fs::write(dir.join(name), crate::output::encode_png(&img).unwrap_or_default());
                }
            }
        };
        shoot(&dir, "history.png");
        // (and once what was just done has reached the screen: `later.png`)
        let d2 = dir.clone();
        super::later(0.3, move || shoot(&d2, "later.png"));
        if super::test_env("SKYSHOT_HISTORY_CLEAR").is_some() {
            WIN.with(|c| {
                if let Some(w) = c.borrow_mut().as_mut() {
                    let _ = click(w, Item::Clear, false);
                }
            });
            super::log(&format!("history test: cleared; entries now {}", crate::history::entries().len()));
            return;
        }
        if super::test_env("SKYSHOT_HISTORY_STAY").is_some() {
            return;
        }
        // (`SKYSHOT_HISTORY_TWICE=1`, with the window pinned: two entries pasted one right
        // after the other; only the second may be sent)
        if super::test_env("SKYSHOT_HISTORY_TWICE").is_some() {
            let e = crate::history::entries();
            if let (Some(a), Some(b)) = (e.first().cloned(), e.get(1).cloned()) {
                perform(Act::Paste(a));
                perform(Act::Paste(b));
            }
            return;
        }
        // (`SKYSHOT_HISTORY_SCROLL=1`: a trackpad's stream of small movements, one every 4 ms
        // for a second, down and then back up; `=fast`: a quick flick, 15 movements of three
        // rows each down and 15 up. The log says how often the window was drawn.)
        if let Some(how) = super::test_env("SKYSHOT_HISTORY_SCROLL") {
            DRAWN.with(|d| d.set(0));
            let (n, by) = if how == "fast" { (30u32, 60.0) } else { (250, 3.0) };
            for i in 0..n {
                let dy = if i < n / 2 { -by } else { by };
                super::later(i as f64 * 0.004, move || {
                    event(Ev::Wheel(dy, true));
                    if i == n / 2 - 1 {
                        let at = WIN.with(|c| c.borrow().as_ref().map(|w| w.view.scroll).unwrap_or(0));
                        super::log(&format!("history test: halfway, scrolled to row {at}"));
                    }
                });
            }
            super::later(1.5, move || {
                let at = WIN.with(|c| c.borrow().as_ref().map(|w| (w.view.scroll, w.view.entries.len())).unwrap_or((0, 0)));
                super::log(&format!("history test: {n} movements, drawn {} times; back at row {} of {}", DRAWN.with(|d| d.get()), at.0, at.1));
            });
            return;
        }
        let act = WIN.with(|c| {
            let mut g = c.borrow_mut();
            let w = g.as_mut()?;
            let pick = super::test_env("SKYSHOT_HISTORY_PICK").and_then(|n| n.parse().ok()).unwrap_or(1);
            w.view.selected = pick.min(w.view.entries.len().saturating_sub(1));
            Some(click(w, Item::Row(w.view.selected), false))
        });
        let Some(Act::Paste(e)) = act else { return };
        let pinned = config::get().history_pinned;
        perform(Act::Paste(e.clone()));
        if e.is_image() {
            let back = super::clip::test_png();
            let first = crate::history::entries().iter().find(|f| !f.pinned).map(|f| f.image == e.image).unwrap_or(false);
            super::log(&format!("history test: picture copied again; on the pasteboard: {} bytes; at the top: {first}", back.as_ref().map(|b| b.len()).unwrap_or(0)));
            if let Some(b) = back {
                let _ = std::fs::write(dir.join("pasted.png"), b);
            }
        } else {
            super::log(&format!("history test: copied again {:?}", e.text));
        }
        super::log(&format!("history test: after the click the window is open: {} (pinned {pinned})", is_open()));
    });
}

/// For the live tests (markup.rs): whether the window has the keyboard.
pub fn test_focus() -> bool {
    WIN.with(|c| c.borrow().as_ref().map(|w| unsafe { msg_send![&*w.surface.win, isKeyWindow] }).unwrap_or(false))
}

/// For the live tests: the rows the list shows, a picture as "picture", a text by its start.
pub fn test_rows() -> Vec<String> {
    WIN.with(|c| c.borrow().as_ref().map(|w| w.view.entries.iter().map(|e| if e.is_image() { "picture".to_string() } else { e.text.chars().take(24).collect() }).collect()).unwrap_or_default())
}

/// For the live tests: a key as macOS sends it to the window (`code`, what it types).
pub fn test_key(code: u16, chars: &str) {
    event(Ev::Key(super::surface::KeyEv { code, chars: chars.into(), plain: chars.into(), cmd: false, shift: false, ctrl: false, opt: false }));
}

/// The same with Option held.
pub fn test_key_opt(code: u16) {
    event(Ev::Key(super::surface::KeyEv { code, chars: "\u{7f}".into(), plain: "\u{7f}".into(), cmd: false, shift: false, ctrl: false, opt: true }));
}

/// For the live tests: a click on "Mark up" of the first picture in the list, as the mouse
/// gives it. False when the list has no picture.
pub fn test_mark_up() -> bool {
    let act = WIN.with(|c| {
        let mut g = c.borrow_mut();
        let w = g.as_mut()?;
        let i = w.view.entries.iter().position(|e| e.is_image())?;
        Some(click(w, Item::RowEdit(i), false))
    });
    match act {
        Some(a) => {
            perform(a);
            true
        }
        None => false,
    }
}

/// For the live tests: whether the window is on the screen now.
pub fn test_shown() -> bool {
    WIN.with(|c| c.borrow().as_ref().map(|w| unsafe { msg_send![&*w.surface.win, isVisible] }).unwrap_or(false))
}

/// For the live tests: the window closes.
pub fn test_close() {
    close(false);
}

/// For the live test: the window's buffer (px), its scale, and whether it has its glass.
pub fn test_size() -> Option<(i32, i32, f32, bool)> {
    WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|w| (w.surface.w, w.surface.h, w.s, w.bd.is_some()))))
}
