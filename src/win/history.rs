//! The clipboard history window on Windows. The list is the shared src/history.rs, what the
//! window shows is ui/history.rs; here are the window, the mouse, the wheel and the keys.
//!
//! It opens with its shortcut or from the panel, in the middle of the screen the pointer is
//! on. A click or Enter puts the entry on the clipboard (and, with sharing on, sends it),
//! closes the window and gives the keyboard back to the window that had it. Whether it also
//! pastes there (Ctrl+V is sent to it) is settled as the window opens: only when the user was
//! typing in a text field of that window (`typing_in`); else the click only copies, and the
//! row says "Copied". A right click only copies. Esc, or a click anywhere else, closes it.
//!
//! What is typed goes into the search field at its top (ui/history.rs: the list then shows
//! what has the words, texts by their text and pictures by the words read on them); Backspace
//! takes a letter back, Ctrl+Backspace a word, and Esc empties the field before it closes the
//! window. The arrows and Enter are the list's, as before.
//!
//! Pinned (the pin at its top right; `config.history_pinned`), the window stays open above
//! everything and never takes the keyboard, so a click pastes straight into whatever is being
//! typed in; it is see-through while the pointer is elsewhere and solid under it; it is moved
//! by its header and opens where it was left. Entries have pins of their own (history.rs).
//! A click pastes when the window in front has a text field with the keyboard at that moment,
//! else it only copies (the same rule). A click on its search field gives it the keyboard for
//! the search; a paste gives the keyboard back to where the user was typing first.

use crate::glass::{self, Layer};
use crate::history::Entry;
use crate::ui::anim;
use crate::ui::history::{cleared_any, draw, follow, items, total, Did, Item, View, CLEARED, H, HEAD, M, ROWS, W};
use crate::{capture, config, wide};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::Once;
use std::time::Instant;
use tiny_skia::Pixmap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_MOUSEACTIVATE: u32 = 0x0021;
const WM_EXITSIZEMOVE: u32 = 0x0232;
/// A look a few times a second: what arrived meanwhile, and where the pointer is.
const T_LOOK: usize = 1;
/// The frames of whatever is moving (the window turning solid, the sign of a paste).
const T_FRAME: usize = 2;
/// The window that is not pinned has shown the sign of a click on an entry: it goes now, and
/// pastes (`Hold`).
const T_DONE: usize = 3;
/// How see-through the pinned window is while the pointer is elsewhere (its opacity, 0 to 1).
const IDLE: f32 = 0.5;

struct Win {
    hwnd: HWND,
    layer: Layer,
    bd: Option<Pixmap>,
    s: f32,
    x: i32,
    y: i32,
    view: View,
    /// The window that had the keyboard before: it gets it back (when this one took it).
    before: HWND,
    /// Whether the user was typing in a text field of `before` (`typing_in`, seen as this
    /// window opened, while that window still had its caret): a click pastes there only then,
    /// else it only copies.
    before_types: bool,
    tracking: bool,
    /// Wheel turns not yet a whole row.
    wheel: i32,
    /// The list's change count the window shows.
    seen: u64,
    fade: super::fade::Fade,
    /// How solid the window is, 0 (see-through: pinned, the pointer elsewhere) to 1.
    solid: f32,
    /// The pointer is over the window.
    inside: bool,
    /// The entry that was just pasted, copied, pinned or unpinned, how far its sign has come
    /// (0 to 1 over `signal::CHIP_S`), and what was done.
    flash: Option<((bool, String), f32, Did)>,
    /// The window that is not pinned, after a click on an entry: it stays for the sign of it
    /// and then goes, and pastes (`T_DONE`). Clicks and keys wait meanwhile.
    hold: Option<Hold>,
    last: Instant,
    ticking: bool,
    /// The history as it is searched (ui/history.rs `Found`).
    found: crate::ui::history::Found,
    /// The first half of a letter that Windows sends in two (WM_CHAR).
    high: Option<u16>,
    /// Hidden while a picture of it opens in the capture overlay (`mark_up`): it is not closed
    /// for losing the keyboard then, and comes back when the overlay did not open.
    hidden: bool,
    /// How opaque it was shown last (0 to 255): where its way out starts (`fade::fade_out`).
    shown: u8,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
    /// The window is being opened (see `open_at`).
    static OPENING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
        let (lw, lh) = (self.layer.w, self.layer.h);
        draw(self.layer.bytes(), lw, lh, self.s, &self.view, self.bd.as_ref());
        // (the highlight gliding from row to row, the rows arriving)
        moving |= crate::ui::history::animating();
        let (a, dy) = self.fade.step(self.hwnd, self.s);
        let opacity = IDLE + (1.0 - IDLE) * anim::ease_out(self.solid);
        self.shown = (a as f32 * opacity) as u8;
        self.layer.present(self.hwnd, self.x, self.y + dy, self.shown);
        unsafe {
            if moving && !self.ticking {
                SetTimer(self.hwnd, T_FRAME, 15, None);
                self.ticking = true;
            } else if !moving && self.ticking {
                KillTimer(self.hwnd, T_FRAME);
                self.ticking = false;
            }
        }
    }

    /// The window came onto a screen of another scale (WM_DPICHANGED): laid out, drawn and put
    /// there at that scale, as large to the eye as before, its glass taken again where it now
    /// stands.
    fn rescale(&mut self, s: f32, layer: Layer, x: i32, y: i32) {
        let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
        (self.s, self.layer, self.x, self.y) = (s, layer, x, y);
        self.bd = super::layer::glass_behind(self.hwnd, x + m, y + m, pw, ph).or(self.bd.take());
        self.render();
    }

    fn item_at(&self, mx: i32, my: i32) -> Option<Item> {
        let (x, y) = (mx as f32 / self.s - M, my as f32 / self.s - M);
        items(&self.view).into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }

    /// Works out again what lies under the pointer (the list changed under it).
    fn rehover(&mut self) {
        unsafe {
            let mut pt: POINT = zeroed();
            GetCursorPos(&mut pt);
            self.view.hover = self.item_at(pt.x - self.x, pt.y - self.y);
        }
    }

    fn scroll(&mut self, by: isize) {
        let max = self.view.entries.len().saturating_sub(ROWS) as isize;
        self.view.scroll = (self.view.scroll as isize + by).clamp(0, max) as usize;
        self.render();
    }

    /// Reads the list again, keeping the chosen entry chosen wherever it went, and what is read
    /// at the top of a scrolled list where it is (`take_entries`).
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
}

pub fn is_open() -> bool {
    WIN.with(|w| w.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// The window's size in pixels at a scale.
fn size_at(s: f32) -> (i32, i32) {
    (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32)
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
    open_at(None);
}

fn open_at(at: Option<(i32, i32)>) {
    if is_open() || OPENING.get() {
        return;
    }
    let cfg = config::get();
    let pinned = cfg.history_pinned;
    unsafe {
        let before = GetForegroundWindow();
        // (seen now: the window loses its caret once this one takes the keyboard. Asking may
        // wait on another program a moment, when nothing else here answers, and messages
        // come in meanwhile: the window is not opened twice.)
        OPENING.set(true);
        let before_types = typing_in(before);
        OPENING.set(false);
        // The place: asked for; or, pinned, where it was left; or by the pointer.
        let want = at.or(if pinned { cfg.history_pos.map(|p| (p[0], p[1])) } else { None });
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        if let Some((x, y)) = want {
            pt = POINT { x: x + 100, y: y + 100 };
        }
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let s = crate::scale_at((wa.left + wa.right) / 2, (wa.top + wa.bottom) / 2);
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
        let (x, y) = match want {
            // (kept on its screen: the place may be from another arrangement of screens)
            Some((x, y)) => (x.clamp(wa.left - m, (wa.right - ww + m).max(wa.left - m)), y.clamp(wa.top - m, (wa.bottom - wh + m).max(wa.top - m))),
            None => ((wa.left + wa.right - ww) / 2, (wa.top + wa.bottom - wh) / 2),
        };
        let bd = capture::capture_rect(x + m, y + m, pw, ph, false).and_then(|shot| glass::backdrop(&shot.px, shot.w as usize, shot.h as usize, 0, 0, pw, ph));

        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotHistory");
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            RegisterClassW(&wc);
        });
        // (pinned, it never takes the keyboard: what is being typed in keeps it, and a click
        // here pastes there)
        let ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | if pinned { WS_EX_NOACTIVATE } else { 0 };
        let hwnd = CreateWindowExW(ex, class.as_ptr(), wide("Clipboard history").as_ptr(), WS_POPUP, x, y, ww, wh, null_mut(), null_mut(), hinst, null_mut());
        let Some(layer) = (if hwnd.is_null() { None } else { Layer::new(ww, wh) }) else { return };
        crate::ui::history::opened();
        // (the window that is not pinned has the keyboard, and so has its search field)
        crate::ui::history::set_focus(!pinned);
        // (the list and the change count it is as new as: read as `reload` reads them, so that
        // words read on a picture while the window opens are loaded at its next look)
        let (seen, found) = crate::ui::history::Found::snapshot();
        let view = View { entries: found.shown(), scroll: 0, selected: 0, hover: None, this: "This PC", pinned, flash: None };
        let mut w = Win {
            hwnd,
            layer,
            bd,
            s,
            x,
            y,
            view,
            before,
            before_types,
            tracking: false,
            wheel: 0,
            seen,
            fade: super::fade::Fade::new(),
            solid: 1.0,
            inside: true,
            flash: None,
            hold: None,
            last: Instant::now(),
            ticking: false,
            found,
            high: None,
            hidden: false,
            shown: 0,
        };
        w.render();
        WIN.with(|c| *c.borrow_mut() = Some(w));
        // (a look a few times a second: text from another computer shows while it is open, and
        // the pinned window turns solid under the pointer)
        SetTimer(hwnd, T_LOOK, 120, None);
        if pinned {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
    }
}

/// Closes the window; `back` gives the keyboard back to the window that had it. Returns
/// whether it was pinned (it never had the keyboard then).
fn close(back: bool) -> bool {
    if let Some(w) = WIN.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        // (a paste still waiting for its sign, cut short: the window lost the keyboard (Alt+Tab)
        // or its shortcut closed it. Nothing is pasted where the user went; the entry is on the
        // clipboard, and that is said as a copy says it, after the click that was heard: below)
        let cut = w.hold.is_some_and(|h| h.paste);
        unsafe {
            KillTimer(w.hwnd, T_LOOK);
            KillTimer(w.hwnd, T_FRAME);
            KillTimer(w.hwnd, T_DONE);
            // (it fades out over 110 ms, taking no clicks; at once when it is hidden or with
            // less motion: win/fade.rs)
            super::fade::fade_out(w.hwnd, w.layer, w.x, w.y, w.shown);
            crate::ui::history::closed();
            if back && !w.view.pinned && !w.before.is_null() && IsWindow(w.before) != 0 {
                SetForegroundWindow(w.before);
            }
        }
        if cut && super::signal::may_show() {
            chip_by_pointer(Did::Copied.word());
        }
        return w.view.pinned;
    }
    false
}

/// What a click or a key asks for; done after the window's state is let go.
enum Act {
    None,
    Close,
    /// Onto the clipboard, and pasted where the user was when they were typing in a text field
    /// there (else only copied).
    Paste(Entry),
    /// Onto the clipboard only.
    Copy(Entry),
    /// The window's own pin.
    PinWindow,
    /// A picture, opened in the capture overlay to be marked up again.
    MarkUp(Entry),
    /// A click on the search field of the pinned window: it takes the keyboard for the search.
    Search,
    /// Esc in the pinned window, its search field empty: the keyboard goes back to the window
    /// that had it.
    Back,
    /// The sign of a click was seen: the window goes, and pastes.
    Held(Hold),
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
            // (the pinned entries stay)
            let had = total();
            if !crate::history::clear() {
                crate::notify("Skyshot", "The history could not be cleared. Try again.");
            } else if cleared_any(had, total()) && super::signal::may_show() {
                // (said by the pointer: only that it was done, nothing of what went)
                chip_by_pointer(CLEARED);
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
            match crate::history::pin(pic, &id, !e.pinned) {
                Ok(now) => {
                    // (the other computers of the group hold it pinned, or not, too)
                    crate::sync::pin_changed(&now);
                    // The entry goes to its new place in the list: its row says what was
                    // done, and the list is moved so that it is still in view.
                    w.reload();
                    if let Some(row) = w.view.entries.iter().position(|x| x.id() == (pic, id.clone())) {
                        w.view.selected = row;
                        follow(&mut w.view);
                    }
                    // (not while a capture or a recording is under way: it would be in it)
                    let did = if now.pinned { Did::Pinned } else { Did::Unpinned };
                    if super::signal::may_show() {
                        if !anim::reduced() {
                            w.flash = Some(((pic, id), 0.0, did));
                            w.last = Instant::now();
                        }
                        // (the word by the pointer, as for a copy; with less motion too)
                        chip_by_pointer(did.word());
                    }
                }
                // (why it was not pinned: too many pinned, or the picture not written to the disk)
                Err(why) => {
                    crate::notify("Skyshot", &why.message());
                    w.reload();
                }
            }
            // (another entry lies under the pointer now: the hover is worked out again, so
            // that the next click is on what is seen there)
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

/// Puts an entry on the clipboard (and, with sharing on, sends it; it also goes to the top of
/// the history, or stays in its place when pinned). False when the clipboard did not take it.
fn put(e: &Entry) -> bool {
    if !e.is_image() {
        return super::clip::copy_again(&e.text);
    }
    let png = crate::history::image_png(e);
    let img = png.as_deref().and_then(crate::output::decode_png);
    match (img, png) {
        (Some(img), Some(png)) if crate::output::copy_with_png(crate::tray_hwnd(), &img, Some(&png)) => {
            crate::history::add_image(&img, &png, None);
            super::clip::share_picture(png);
            true
        }
        _ => false,
    }
}

/// Sends Ctrl+V to `target`, the window the user was typing in, once it has the keyboard
/// (a moment, when this window had taken it), and then tells `then` whether the keys went:
/// false when it never got it (another window came in front meanwhile) or Windows did not
/// take the keys; the entry is on the clipboard then and nothing was typed anywhere. The wait
/// never holds the thread that draws (the closed window's fade goes on meanwhile): it looks
/// every 10 ms for up to 300 ms on a timer (`wait_for`). A test run sends keys only when it
/// asks to (`SKYSHOT_HISTORY_KEYS=1`): it must not type into the user's programs.
fn paste_later(target: HWND, then: Box<dyn FnOnce(bool)>) {
    if crate::test_mode() && crate::test_env("SKYSHOT_HISTORY_KEYS").as_deref() != Some("1") {
        then(true);
        return;
    }
    wait_for(target, has_keyboard, send_ctrl_v, then);
}

/// Whether `target` is the window in front, the one the keys go to.
fn has_keyboard(target: HWND) -> bool {
    !target.is_null() && unsafe { GetForegroundWindow() } == target
}

/// Ctrl+V, down and up. True when Windows took all of it.
fn send_ctrl_v() -> bool {
    unsafe {
        let key = |vk: u16, up: bool| {
            let mut i: INPUT = zeroed();
            i.r#type = INPUT_KEYBOARD;
            i.Anonymous.ki = KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 };
            i
        };
        let keys = [key(VK_CONTROL, false), key(0x56 /* V */, false), key(0x56, true), key(VK_CONTROL, true)];
        let sent = SendInput(keys.len() as u32, keys.as_ptr(), size_of::<INPUT>() as i32) as usize;
        if sent > 0 && sent < keys.len() {
            // (Windows took only some of them: whatever went down is let up, so that no key
            // stays held in the program the user is in)
            let up = [key(0x56, true), key(VK_CONTROL, true)];
            SendInput(up.len() as u32, up.as_ptr(), size_of::<INPUT>() as i32);
        }
        sent == keys.len()
    }
}

/// How many looks (10 ms apart) a paste waits for its window: 300 ms, as before.
const LOOKS: u32 = 30;

/// A paste waiting for its window to have the keyboard (`wait_for`).
struct Waiting {
    target: HWND,
    looks: u32,
    there: fn(HWND) -> bool,
    send: fn() -> bool,
    then: Box<dyn FnOnce(bool)>,
    timer: usize,
}

thread_local! {
    static WAITING: RefCell<Option<Waiting>> = const { RefCell::new(None) };
}

/// The keys go (`send`) only once `target` has the keyboard (`there`), never before: looked at
/// now, then every 10 ms on a thread timer, `LOOKS` times at most. `then` hears whether they
/// went. A paste that comes while one still waits settles that one first, unsent: only one
/// Ctrl+V is ever on its way, and never into a window it was not meant for.
fn wait_for(target: HWND, there: fn(HWND) -> bool, send: fn() -> bool, then: Box<dyn FnOnce(bool)>) {
    if let Some(old) = WAITING.with(|w| w.borrow_mut().take()) {
        unsafe { KillTimer(null_mut(), old.timer) };
        (old.then)(false);
    }
    if there(target) {
        then(send());
        return;
    }
    let timer = unsafe { SetTimer(null_mut(), 0, 10, Some(waiting_tick)) };
    WAITING.with(|w| *w.borrow_mut() = Some(Waiting { target, looks: 0, there, send, then, timer }));
}

unsafe extern "system" fn waiting_tick(_: HWND, _: u32, _: usize, _: u32) {
    look_again();
}

/// One more look for the waiting paste: the keys go when its window is there; after the last
/// look it is settled, unsent.
fn look_again() {
    let settled = WAITING.with(|w| {
        let mut g = w.try_borrow_mut().ok()?;
        let x = g.as_mut()?;
        x.looks += 1;
        if (x.there)(x.target) {
            Some(true)
        } else if x.looks >= LOOKS {
            Some(false)
        } else {
            None
        }
    });
    let Some(go) = settled else { return };
    let Some(x) = WAITING.with(|w| w.borrow_mut().take()) else { return };
    unsafe { KillTimer(null_mut(), x.timer) };
    let sent = go && (x.send)();
    (x.then)(sent);
}

// ---------------------------------------------------------------- typing there, or not

/// What was seen of the window the user came from: whether it is none or Skyshot's own,
/// whether its thread has a caret in it, the class of the window in it that has the keyboard,
/// and that window.
struct Seen {
    ours: bool,
    caret: bool,
    focus_class: String,
    focus: HWND,
}

/// Whether the user is typing in a text field of the window seen (then a click pastes there;
/// else it only copies: a wrong "copy only" is better than keys sent to a window with no text
/// field). A caret in it says so (Notepad, Word, WordPad, the edit fields of most programs,
/// File Explorer while a name is typed), and so does the keyboard in an edit control of any
/// kind; only when neither does, the caret a window draws itself and tells of to
/// accessibility tools, as the magnifier follows it (`caret_object`: Chrome, Edge, Firefox,
/// and the programs made of them, which have no caret of Windows' own).
fn types_in(seen: &Seen, caret_object: impl FnOnce(HWND) -> bool) -> bool {
    if seen.ours {
        return false;
    }
    seen.caret || edit_class(&seen.focus_class) || caret_object(seen.focus)
}

/// Whether a window of this class is a field to type in: Windows' own edit and rich edit
/// controls (the new Notepad's too), Scintilla (Notepad++ and many editors), Word's page, and
/// the edit fields of Windows Forms, Delphi and Visual Basic programs.
fn edit_class(class: &str) -> bool {
    let c = class.to_ascii_lowercase();
    c == "edit"
        || c.contains("richedit")
        || c.starts_with("scintilla")
        || c == "_wwg"
        || matches!(c.as_str(), "tedit" | "tmemo" | "thundertextbox" | "thunderrt6textbox")
        || (c.starts_with("windowsforms10.") && c.contains(".edit."))
}

/// Whether the user is typing in a text field of `target` (a window of another program; see
/// `types_in`). Asked at once, without waiting on that program (`GetGUIThreadInfo`); the caret
/// a window draws itself is asked of it only when nothing else told, with a short time limit.
fn typing_in(target: HWND) -> bool {
    let seen = look(target);
    types_in(&seen, caret_object)
}

/// See `Seen`: what Windows knows of the keyboard in `target`'s thread, without asking it.
fn look(target: HWND) -> Seen {
    let none = Seen { ours: true, caret: false, focus_class: String::new(), focus: null_mut() };
    unsafe {
        if target.is_null() || IsWindow(target) == 0 {
            return none;
        }
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(target, &mut pid);
        if tid == 0 || pid == windows_sys::Win32::System::Threading::GetCurrentProcessId() {
            return none;
        }
        let mut gti: GUITHREADINFO = zeroed();
        gti.cbSize = size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(tid, &mut gti) == 0 {
            return Seen { ours: false, ..none };
        }
        // (in that window, not in another one of the same thread)
        let root = GetAncestor(target, GA_ROOT);
        let inside = |h: HWND| !h.is_null() && GetAncestor(h, GA_ROOT) == root;
        let caret = inside(gti.hwndCaret) || (gti.hwndCaret.is_null() && gti.flags & GUI_CARETBLINKING != 0);
        let focus = if inside(gti.hwndFocus) { gti.hwndFocus } else { null_mut() };
        let mut name = [0u16; 128];
        let n = if focus.is_null() { 0 } else { GetClassNameW(focus, name.as_mut_ptr(), name.len() as i32).max(0) as usize };
        Seen { ours: false, caret, focus_class: String::from_utf16_lossy(&name[..n]), focus }
    }
}

/// (at the start, on a thread of its own) Windows' accessibility library, with which
/// `caret_object` asks, loaded, and asked once of the window in front (only asked: what it
/// tells is not used), so that the first opening of the history does not make ready what
/// talking to another program takes: 6 to 13 ms then without this, about 3 with it, and half
/// a millisecond each time after.
pub fn warm() {
    std::thread::spawn(|| unsafe {
        windows_sys::Win32::System::LibraryLoader::LoadLibraryW(wide("oleacc.dll").as_ptr());
        let fg = GetForegroundWindow();
        if !look(fg).ours {
            windows_sys::Win32::System::Com::CoInitializeEx(std::ptr::null(), 0);
            let _ = caret_told(fg);
            windows_sys::Win32::System::Com::CoUninitialize();
        }
    });
}

/// Whether `hwnd` tells of a caret of its own that shows (Microsoft Active Accessibility's
/// caret, which a browser keeps where text is typed in a page, for the magnifier and screen
/// readers). Only a window that answers for its caret itself is asked further; one that is
/// hung, or slow, is not waited on (100 ms at most). About half a millisecond. (Chromium
/// tells of a caret "invisible", at its last place, when no text field has the keyboard: the
/// state is what tells.)
fn caret_object(hwnd: HWND) -> bool {
    const STATE_INVISIBLE: i32 = 0x8000;
    caret_told(hwnd).is_some_and(|(state, [_, _, _, h])| state & STATE_INVISIBLE == 0 && h > 0)
}

/// What `hwnd` tells of its caret, when it answers for it itself: its state (`STATE_SYSTEM_*`)
/// and where it is ([x, y, w, h] on the screen).
fn caret_told(hwnd: HWND) -> Option<(i32, [i32; 4])> {
    use windows::core::{Interface, VARIANT};
    use windows::Win32::UI::Accessibility::{IAccessible, ObjectFromLresult};
    if hwnd.is_null() {
        return None;
    }
    unsafe {
        let mut res: usize = 0;
        let sent = SendMessageTimeoutW(hwnd, WM_GETOBJECT, 0, OBJID_CARET as LPARAM, SMTO_ABORTIFHUNG | SMTO_BLOCK, 100, &mut res);
        if sent == 0 || res == 0 {
            return None;
        }
        let mut p: *mut core::ffi::c_void = null_mut();
        if ObjectFromLresult(windows::Win32::Foundation::LRESULT(res as isize), &IAccessible::IID, windows::Win32::Foundation::WPARAM(0), &mut p).is_err() || p.is_null() {
            return None;
        }
        let acc = IAccessible::from_raw(p);
        let me = VARIANT::from(0i32);
        let state = acc.get_accState(&me).ok().and_then(|v| i32::try_from(&v).ok())?;
        let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
        acc.accLocation(&mut x, &mut y, &mut w, &mut h, &me).ok()?;
        Some((state, [x, y, w, h]))
    }
}

fn perform(act: Act) {
    match act {
        Act::None => {}
        Act::Close => {
            close(true);
        }
        Act::PinWindow => {
            // The other kind of window (one takes the keyboard, the other never does), changed
            // where it stands: nothing is closed, opened or drawn anew.
            let now = !config::get().history_pinned;
            let Some((hwnd, at, before)) = WIN.with(|c| {
                let mut g = c.borrow_mut();
                let w = g.as_mut()?;
                w.view.pinned = now;
                w.inside = true;
                w.last = Instant::now();
                // (its pin's tile pulses once: what was clicked answers, as a row does)
                if super::signal::may_show() {
                    crate::ui::history::window_pinned();
                }
                Some((w.hwnd, (w.x, w.y), w.before))
            }) else {
                return;
            };
            config::update(|c| {
                c.history_pinned = now;
                if now {
                    c.history_pos = Some([at.0, at.1]);
                }
            });
            unsafe {
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                let ex = if now { ex | WS_EX_NOACTIVATE } else { ex & !WS_EX_NOACTIVATE };
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);
                if now {
                    // (pinned, it never has the keyboard: back to the window that had it)
                    if !before.is_null() && IsWindow(before) != 0 {
                        SetForegroundWindow(before);
                    }
                } else {
                    // (unpinned, it has the keyboard like a menu; what had it gets it back
                    // when this window closes)
                    let had = GetForegroundWindow();
                    if had != hwnd {
                        let types = typing_in(had);
                        WIN.with(|c| {
                            if let Some(w) = c.borrow_mut().as_mut() {
                                w.before = had;
                                w.before_types = types;
                            }
                        });
                    }
                    SetForegroundWindow(hwnd);
                }
            }
            WIN.with(|c| {
                if let Some(w) = c.borrow_mut().as_mut() {
                    w.render();
                }
            });
        }
        Act::Search => {
            // (what had the keyboard gets it back at a paste: see `put_and`)
            let Some(hwnd) = WIN.with(|c| c.borrow().as_ref().map(|w| w.hwnd)) else { return };
            unsafe {
                let had = GetForegroundWindow();
                if had != hwnd {
                    // (whether a paste goes there: seen before the keyboard leaves it)
                    let types = typing_in(had);
                    WIN.with(|c| {
                        if let Some(w) = c.borrow_mut().as_mut() {
                            w.before = had;
                            w.before_types = types;
                        }
                    });
                    SetForegroundWindow(hwnd);
                }
            }
        }
        Act::Back => {
            let before = WIN.with(|c| c.borrow().as_ref().map(|w| w.before));
            if let Some(before) = before.filter(|b| !b.is_null()) {
                unsafe {
                    if IsWindow(before) != 0 {
                        SetForegroundWindow(before);
                    }
                }
            }
        }
        Act::MarkUp(e) => {
            // The picture as it is kept, whole; then this window goes (pinned or not: the
            // overlay covers the screen) and the overlay opens on the picture.
            let img = crate::history::image_png(&e).as_deref().and_then(crate::output::decode_png_clear).map(|(img, _)| img);
            let Some(img) = img else {
                crate::notify("Skyshot", "That screenshot could not be opened.");
                return;
            };
            // (the overlay cannot open now: the window stays as it is)
            if crate::overlay::is_open() || crate::rec::active() || crate::scroll::active() {
                crate::notify("Skyshot", "Finish the current capture first, then try again.");
                return;
            }
            mark_up(img, hide_for_overlay, crate::overlay::open_picture, || _ = close(false), show_again);
        }
        Act::Held(hold) => finish(hold),
        Act::Paste(e) => put_and(e, true),
        Act::Copy(e) => put_and(e, false),
    }
}

/// Opens a picture of the history in the capture overlay, to mark it up again: the window is
/// hidden first (`hide`: it must not be in the screen taken behind the overlay), but kept, and
/// closed (`close`) only once the overlay says it opened (`open`). When it did not, the window
/// comes back as it was, its search and its place in the list too, with its "Mark up" there to
/// try again (`back`, which also says what happened). It used to be closed first, and a failed
/// opening left nothing to try again with. True when the overlay opened.
fn mark_up(img: crate::output::Image, hide: impl FnOnce(), open: impl FnOnce(crate::output::Image) -> bool, close: impl FnOnce(), back: impl FnOnce()) -> bool {
    hide();
    if open(img) {
        close();
        true
    } else {
        back();
        false
    }
}

/// See `mark_up`: the window goes off the screen, and off the screen's picture, but stays.
fn hide_for_overlay() {
    let Some(hwnd) = WIN.with(|c| {
        let mut g = c.borrow_mut();
        let w = g.as_mut()?;
        w.hidden = true;
        Some(w.hwnd)
    }) else {
        return;
    };
    unsafe {
        ShowWindow(hwnd, SW_HIDE);
        // (off the screen before the screen is taken: it must not be in the picture)
        windows_sys::Win32::Graphics::Dwm::DwmFlush();
        windows_sys::Win32::Graphics::Dwm::DwmFlush();
    }
}

/// See `mark_up`: the overlay did not open. The window is shown again where it was (with the
/// keyboard, unless it is pinned), and one message says why there is no overlay.
fn show_again() {
    let Some((hwnd, pinned)) = WIN.with(|c| {
        let mut g = c.borrow_mut();
        let w = g.as_mut()?;
        w.hidden = false;
        w.last = Instant::now();
        Some((w.hwnd, w.view.pinned))
    }) else {
        return;
    };
    unsafe {
        if pinned {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
    }
    WIN.with(|c| {
        if let Some(w) = c.borrow_mut().as_mut() {
            w.rehover();
            w.render();
        }
    });
    crate::notify("Skyshot", "That screenshot could not be opened. Try again.");
}

/// Puts the entry on the clipboard and, for a paste, sends Ctrl+V to where the user was: only
/// when they were typing in a text field there (`typing_in`), else it is only copied. The
/// pinned window stays open and its row says what was done; the other kind shows the sign of
/// it on the row first (`hold`), and only then closes and pastes.
fn put_and(e: Entry, paste: bool) {
    // Where the keys go: the window that has the keyboard now (pinned, this one never takes
    // it) or the one that had it before this window opened. Settled at the click, before the
    // clipboard work: a large picture takes a moment, and the user may have gone elsewhere.
    let (pinned, target, types) = WIN.with(|c| match c.borrow().as_ref() {
        // (the pinned window has the keyboard itself while it is searched: the paste goes to
        // the window that had it before, which gets it back below)
        Some(w) if w.view.pinned && unsafe { GetForegroundWindow() } == w.hwnd => (true, w.before, Some(w.before_types)),
        // (pinned, the window in front keeps the keyboard and its caret: seen now, below)
        Some(w) if w.view.pinned => (true, unsafe { GetForegroundWindow() }, None),
        Some(w) => (false, w.before, Some(w.before_types)),
        None => (false, std::ptr::null_mut(), Some(false)),
    });
    let paste = paste && types.unwrap_or_else(|| typing_in(target));
    if !put(&e) {
        crate::notify("Skyshot", if e.is_image() { "That screenshot could not be copied." } else { "The clipboard is in use by another program. Try again." });
        return;
    }
    if !pinned {
        let hold = Hold { paste, target };
        // (the row's pulse, then a wait for it; with nothing to see (its row out of sight,
        // less motion) or while a capture or a recording is under way, it goes at once: no
        // wait with nothing on the screen)
        let shown = super::signal::may_show() && sign(&e, if paste { Did::Pasted } else { Did::Copied });
        // (a copy is done already: "Copied" by the pointer now, in a chip of its own that
        // stays while the window goes. A paste is said only once the keys went: `finish`)
        if !paste && super::signal::may_show() {
            chip_by_pointer(Did::Copied.word());
        }
        click_then(shown, || crate::sound::play(crate::sound::Sound::TextCopied), || wait_for_sign(hold), || finish(hold));
        return;
    }
    crate::sound::play(crate::sound::Sound::TextCopied);
    if paste && !target.is_null() && unsafe { IsWindow(target) != 0 && GetForegroundWindow() != target } {
        // (see above: the searched pinned window gives the keyboard back)
        unsafe {
            SetForegroundWindow(target);
        }
    }
    // (said only once it is known: "Pasted" when the keys went to that window, else "Copied")
    let after = move |pasted: bool| {
        WIN.with(|c| {
            if let Some(w) = c.borrow_mut().as_mut() {
                w.reload();
                w.render();
            }
        });
        if super::signal::may_show() {
            let did = if pasted { Did::Pasted } else { Did::Copied };
            // (the row pulses when it is in sight; the word shows by the pointer either way)
            sign(&e, did);
            chip_by_pointer(did.word());
        }
    };
    if paste {
        paste_later(target, Box::new(after));
    } else {
        after(false);
    }
}

/// The chip of what was done, by the pointer (win/signal.rs `chip_at`).
fn chip_by_pointer(word: &str) {
    // (a test hears what would be said, and shows nothing)
    #[cfg(test)]
    tests::SAID.with(|s| s.borrow_mut().push(word.to_string()));
    #[cfg(not(test))]
    {
        let mut at: POINT = unsafe { zeroed() };
        if unsafe { GetCursorPos(&mut at) } != 0 {
            super::signal::chip_at(word, at.x, at.y);
        }
    }
}

/// What the window that is not pinned still has to do once the sign of a click was seen: where
/// the keys go, when it was a paste.
#[derive(Clone, Copy)]
struct Hold {
    paste: bool,
    target: HWND,
}

/// The order at a click in the window that is not pinned, the entry on the clipboard already:
/// the click is heard, and the row's sign shows (`shown`: it is on the screen now) while the
/// window waits for it (`wait`); only after that does it close and paste (`done`). With no
/// sign to see it does that at once.
fn click_then(shown: bool, click: impl FnOnce(), wait: impl FnOnce(), done: impl FnOnce()) {
    click();
    if shown {
        wait();
    } else {
        done();
    }
}

/// The wait (`T_DONE`, `signal::HOLD_S`): the window keeps what is left to do, and takes no
/// clicks or keys meanwhile.
fn wait_for_sign(hold: Hold) {
    let hwnd = WIN.with(|c| {
        let mut g = c.borrow_mut();
        let w = g.as_mut()?;
        w.hold = Some(hold);
        Some(w.hwnd)
    });
    match hwnd {
        Some(hwnd) => unsafe {
            SetTimer(hwnd, T_DONE, (crate::ui::signal::HOLD_S * 1000.0) as u32, None);
        },
        None => finish(hold),
    }
}

/// What is left after the sign (`held`), and then, for a paste, its word by the pointer: only
/// now is it known whether the keys went ("Pasted") or the entry is only on the clipboard
/// ("Copied"). (A copy said its word at the click.)
fn finish(hold: Hold) {
    held(hold, || _ = close(true), paste_later, nowhere, move |did: Did| {
        if hold.paste && super::signal::may_show() {
            chip_by_pointer(did.word());
        }
    });
}

/// After the sign: the window closes, giving the keyboard back to the window the user was
/// typing in (`close`); for a paste, Ctrl+V goes there (`keys`). When it could not go there,
/// the entry is on the clipboard and a note says so (`nowhere`). What was done goes to `said`
/// once known (the keys wait for their window without holding the thread: `paste_later`):
/// `Pasted` only when the keys went.
fn held<'a>(hold: Hold, close: impl FnOnce(), keys: impl FnOnce(HWND, Box<dyn FnOnce(bool) + 'a>), nowhere: impl FnOnce() + 'a, said: impl FnOnce(Did) + 'a) {
    close();
    if !hold.paste {
        said(Did::Copied);
        return;
    }
    keys(
        hold.target,
        Box::new(move |went| {
            if went {
                said(Did::Pasted);
            } else {
                nowhere();
                said(Did::Copied);
            }
        }),
    );
}

/// Nowhere to paste: the entry is on the clipboard, to be pasted by hand.
fn nowhere() {
    crate::notify("Copied to the clipboard", "Press Ctrl+V to paste it.");
}

/// The row of an entry pulses for what was done with it (ui/signal.rs; its word is in a chip
/// by the pointer). False when there is nothing to see: no window, no such row, its row
/// scrolled out of sight, or less motion (no pulse then).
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
        // (its frames: the first a moment from now)
        if !w.ticking {
            unsafe { SetTimer(w.hwnd, T_FRAME, 15, None) };
            w.ticking = true;
        }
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

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (mx, my) = ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32);
    let act = WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return None };
        let w = g.as_mut().filter(|w| w.hwnd == hwnd)?;
        // (showing the sign of a click before it goes: no other click or key is taken)
        if w.hold.is_some() && matches!(msg, WM_LBUTTONUP | WM_RBUTTONUP | WM_KEYDOWN | WM_CHAR | WM_MOUSEWHEEL) {
            return Some(Act::None);
        }
        match msg {
            WM_MOUSEMOVE => {
                if !w.tracking {
                    let mut t: TRACKMOUSEEVENT = zeroed();
                    t.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
                    t.dwFlags = TME_LEAVE;
                    t.hwndTrack = hwnd;
                    TrackMouseEvent(&mut t);
                    w.tracking = true;
                }
                let h = w.item_at(mx, my);
                if h != w.view.hover {
                    w.view.hover = h;
                    if let Some(Item::Row(i)) = h {
                        w.view.selected = i;
                    }
                    w.render();
                }
                Some(Act::None)
            }
            WM_MOUSELEAVE => {
                w.tracking = false;
                if w.view.hover.take().is_some() {
                    w.render();
                }
                Some(Act::None)
            }
            WM_SETCURSOR if (lp & 0xffff) as u32 == HTCLIENT => {
                let cursor = match w.view.hover {
                    Some(Item::Search) => IDC_IBEAM,
                    Some(_) => IDC_HAND,
                    None => IDC_ARROW,
                };
                SetCursor(LoadCursorW(null_mut(), cursor));
                Some(Act::None)
            }
            // A click pastes; a right click only copies.
            WM_LBUTTONUP | WM_RBUTTONUP => Some(w.item_at(mx, my).map(|i| click(w, i, msg == WM_RBUTTONUP)).unwrap_or(Act::None)),
            WM_MOUSEWHEEL => {
                w.wheel += ((wp >> 16) & 0xffff) as i16 as i32;
                while w.wheel.abs() >= 120 {
                    let by = if w.wheel > 0 { -1 } else { 1 };
                    w.wheel -= w.wheel.signum() * 120;
                    w.scroll(by);
                }
                Some(Act::None)
            }
            // What is typed goes into the search field: a letter to its end, Backspace takes
            // one back (with Ctrl, which Windows sends as 0x7F, a word).
            WM_CHAR if crate::ui::history::SEARCH => {
                let unit = wp as u16;
                let changed = match unit {
                    0x08 => crate::ui::history::erase(false),
                    0x7F => crate::ui::history::erase(true),
                    0xD800..=0xDBFF => {
                        w.high = Some(unit);
                        false
                    }
                    _ => {
                        let pair = [w.high.take().unwrap_or(0), unit];
                        let c = if (0xDC00..=0xDFFF).contains(&unit) { char::decode_utf16(pair).next().and_then(Result::ok) } else { char::from_u32(unit as u32) };
                        c.is_some_and(crate::ui::history::type_char)
                    }
                };
                if changed {
                    w.search();
                }
                Some(Act::None)
            }
            // Up and Down choose, Enter pastes, Esc empties the search field and then closes
            // (the pinned window has keys only while its search field has the keyboard).
            WM_KEYDOWN => match wp as u16 {
                VK_DOWN | VK_UP if !w.view.entries.is_empty() => {
                    let n = w.view.entries.len();
                    w.view.selected = if wp as u16 == VK_DOWN { (w.view.selected + 1).min(n - 1) } else { w.view.selected.saturating_sub(1) };
                    w.view.hover = None;
                    follow(&mut w.view);
                    w.render();
                    Some(Act::None)
                }
                VK_RETURN => Some(click(w, Item::Row(w.view.selected), false)),
                VK_ESCAPE if crate::ui::history::escape() => {
                    w.search();
                    Some(Act::None)
                }
                // (the pinned window stays open: Esc gives the keyboard back)
                VK_ESCAPE if w.view.pinned => Some(Act::Back),
                VK_ESCAPE => Some(Act::Close),
                _ => Some(Act::None),
            },
            WM_TIMER if wp == T_DONE => {
                KillTimer(hwnd, T_DONE);
                Some(w.hold.take().map(Act::Held).unwrap_or(Act::None))
            }
            WM_TIMER if wp == super::fade::T_FADE || wp == T_FRAME => {
                w.render();
                Some(Act::None)
            }
            WM_TIMER => {
                let mut again = false;
                // (not while it shows the sign of a click before it goes: the entry stays in
                // its row under its sign, and does not jump to the top)
                if crate::history::changes() != w.seen && w.hold.is_none() {
                    w.reload();
                    if w.view.hover.is_some() {
                        w.rehover();
                    }
                    again = true;
                }
                // (pinned: solid under the pointer, see-through when it is elsewhere)
                if w.view.pinned {
                    let mut pt: POINT = zeroed();
                    GetCursorPos(&mut pt);
                    let m = (M * w.s) as i32;
                    let inside = pt.x >= w.x + m && pt.x < w.x + w.layer.w - m && pt.y >= w.y + m && pt.y < w.y + w.layer.h - m;
                    if inside != w.inside {
                        w.inside = inside;
                        w.last = Instant::now();
                        again = true;
                    }
                }
                if again {
                    w.render();
                }
                Some(Act::None)
            }
            // The window can be moved by its header; pinned, it remembers where it was put.
            WM_MOVE => {
                (w.x, w.y) = (mx, my);
                Some(Act::None)
            }
            WM_EXITSIZEMOVE => {
                if w.view.pinned {
                    let (x, y) = (w.x, w.y);
                    config::update(|c| c.history_pos = Some([x, y]));
                }
                Some(Act::None)
            }
            // Onto a screen of another scale: drawn anew at it, where Windows puts it.
            super::layer::WM_DPICHANGED | super::layer::WM_DPI_LATER => {
                if let Some((s, layer, x, y)) = super::layer::rescaled(hwnd, wp, lp, w.s, size_at) {
                    w.rescale(s, layer, x, y);
                }
                Some(Act::None)
            }
            // (clicked somewhere else: the window goes, as a menu would; a pinned one stays)
            // (not while it is hidden for a picture opening in the overlay: see `mark_up`)
            WM_ACTIVATE if (wp & 0xffff) as u32 == WA_INACTIVE && !w.view.pinned && !w.hidden => Some(Act::Close),
            // (the search field shows whether the window has the keyboard; Windows then does
            // its own part)
            WM_ACTIVATE => {
                if crate::ui::history::set_focus((wp & 0xffff) as u32 != WA_INACTIVE) {
                    w.render();
                }
                None
            }
            WM_CLOSE => Some(Act::Close),
            _ => None,
        }
    });
    match act {
        // (a window that lost the keyboard to another one does not take it back)
        Some(Act::Close) if msg == WM_ACTIVATE => {
            close(false);
            0
        }
        Some(a) => {
            perform(a);
            0
        }
        None => {
            // (it came while the window was busy: taken when it is free)
            if msg == super::layer::WM_DPICHANGED || msg == super::layer::WM_DPI_LATER {
                super::layer::dpi_later(hwnd, msg, wp);
                return 0;
            }
            // (a click on the pinned window does not give it the keyboard)
            if msg == WM_MOUSEACTIVATE && config::get().history_pinned {
                return 3; // MA_NOACTIVATE
            }
            if msg == WM_NCHITTEST {
                let at = WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|w| (w.x, w.y, w.s))));
                if let Some((wx, wy, s)) = at {
                    let (x, y) = ((mx - wx) as f32 / s - M, (my - wy) as f32 / s - M);
                    if (0.0..HEAD).contains(&y) && (0.0..W - 96.0).contains(&x) {
                        return HTCAPTION as LRESULT;
                    }
                }
                return HTCLIENT as LRESULT;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

/// Renders the window to a PNG without showing it (`skyshot --selftest-history file.png`; with
/// `SKYSHOT_HISTORY_EMPTY` set, the empty list), with made-up entries. `SKYSHOT_HISTORY_PINNED`
/// shows the window as pinned, with the sign of a paste on its second row.
/// `SKYSHOT_HISTORY_SEARCH=words` shows it searched for those words, its field with the keyboard.
#[allow(unused_unsafe)]
pub fn selftest(path: &str) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let entries = if std::env::var_os("SKYSHOT_HISTORY_EMPTY").is_some() {
        vec![]
    } else {
        vec![
            Entry { text: "IBAN DE00 0000 0000 0000 0000 00".into(), at: now - 500_000, pinned: true, pin_at: now - 100, ..Default::default() },
            Entry { text: "Meeting moved to Thursday at 10".into(), at: now - 20, from: String::new(), ..Default::default() },
            Entry { text: "https://github.com/zoranmod/skyshot/releases".into(), at: now - 300, from: "MacBook Pro".into(), ..Default::default() },
            Entry { text: "Dear Ana,\nthanks for the note. The plan čćžšđ is attached.".into(), at: now - 4000, from: String::new(), ..Default::default() },
            Entry { text: "cargo build --release".into(), at: now - 90_000, from: "OFFICE-PC".into(), ..Default::default() },
        ]
    };
    // (`SKYSHOT_HISTORY_MARKUP=row|pen`: two of the rows are pictures, and the pointer is on
    // the first of them, or on its "Mark up")
    let markup = std::env::var("SKYSHOT_HISTORY_MARKUP").ok();
    let mut entries = entries;
    if markup.is_some() {
        for (i, size) in [(1usize, (1920, 1080)), (3, (640, 400))] {
            if let Some(e) = entries.get_mut(i) {
                (e.text, e.image, e.size) = (String::new(), format!("made-up-{i}"), size);
            }
        }
    }
    // (searched: the made-up pictures have made-up words on them, and the rows are those that
    // have the words typed)
    let search = std::env::var("SKYSHOT_HISTORY_SEARCH").ok();
    if let Some(q) = &search {
        for (e, words) in entries.iter_mut().filter(|e| e.is_image()).zip(["Račun 2026-118 · Šišanje i brijanje · ukupno 24,00 EUR", "Thursday plan: meeting notes, budget, release"]) {
            e.words = Some(words.into());
        }
        crate::ui::history::set_query(q);
        crate::ui::history::set_focus(true);
        entries = crate::ui::history::Found::of(entries).shown();
    }
    let pinned = std::env::var_os("SKYSHOT_HISTORY_PINNED").is_some();
    // (the pills count these made-up rows, not what this computer's history holds)
    crate::ui::history::count_shown();
    let view = View { entries, scroll: 0, selected: if search.is_some() { 0 } else if markup.is_some() { 1 } else { 2 }, hover: match markup.as_deref() {
        _ if search.is_some() => None,
        Some("pen") => Some(Item::RowEdit(1)),
        Some(_) => Some(Item::Row(1)),
        None if pinned => None,
        None => Some(Item::Row(2)),
    }, this: "This PC", pinned, flash: pinned.then_some((1, 0.2, Did::Pasted)) };
    unsafe {
        let s = crate::selftest_scale();
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
        let Some(shot) = crate::selftest_behind(300, 100, ww, wh) else { return };
        let bd = glass::backdrop(&shot.px, ww as usize, wh as usize, m, m, pw, ph);
        let Some(mut layer) = Layer::new(ww, wh) else { return };
        draw(layer.bytes(), ww, wh, s, &view, bd.as_ref());
        // (`SKYSHOT_BENCH=file`: how long a frame of scrolling takes to draw, on average)
        if let Some(f) = crate::test_env("SKYSHOT_BENCH") {
            let mut v = view;
            v.entries = (0..50).map(|i| Entry { text: format!("Entry number {i} with some text"), at: now - i * 60, ..Default::default() }).collect();
            let t0 = std::time::Instant::now();
            for k in 0..40 {
                v.scroll = k % 40;
                draw(layer.bytes(), ww, wh, s, &v, bd.as_ref());
            }
            let scrolled = t0.elapsed().as_secs_f64() * 1000.0 / 40.0;
            // (and a search typed letter by letter into a history of a thousand entries, every
            // fourth a picture with words on it: each letter filters the list and draws it)
            let all: Vec<Entry> = (0..1000u64)
                .map(|i| match i % 4 {
                    3 => Entry { image: format!("made-up-{i}"), size: (1920, 1080), words: Some(format!("Screen {i}: meeting notes for Thursday, budget čćžšđ and the release plan")), at: now - i * 60, ..Default::default() },
                    _ => Entry { text: format!("Entry number {i}: the meeting was moved to Thursday at {}\nsecond line of {i}", i % 12), at: now - i * 60, ..Default::default() },
                })
                .collect();
            let found = crate::ui::history::Found::of(all);
            let was = crate::ui::history::query();
            crate::ui::history::set_query("");
            let (mut worst, mut sum, mut n) = (0.0f64, 0.0f64, 0);
            for round in 0..5 {
                for c in "thursday meeting 11".chars() {
                    let t0 = anim::now();
                    crate::ui::history::type_char(c);
                    v.entries = found.shown();
                    (v.scroll, v.selected) = (0, 0);
                    draw(layer.bytes(), ww, wh, s, &v, bd.as_ref());
                    let ms = anim::since(t0).as_secs_f64() * 1000.0;
                    // (the first round makes what is made once: the entries as they are searched)
                    if round > 0 {
                        (worst, sum, n) = (worst.max(ms), sum + ms, n + 1);
                    }
                }
                crate::ui::history::set_query("");
            }
            crate::ui::history::set_query(&was);
            let _ = std::fs::write(f, format!("{:.2} ms per frame at scale {s}\nsearch of 1000 entries: {:.2} ms a letter on average, {:.2} ms at worst, at scale {s}", scrolled, sum / n as f64, worst));
        }
        crate::selftest_save(path, &shot.px, layer.bytes(), ww, wh);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// The words said by the pointer (`chip_by_pointer`), heard instead of shown.
        pub static SAID: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    /// Onto a screen of another scale the window is drawn anew at it, as large to the eye, its
    /// glass taken again for its new size; back, it is as it was. (Its window hidden, never shown.)
    #[test]
    fn the_history_is_drawn_anew_on_a_screen_of_another_scale() {
        use super::super::layer::WM_DPICHANGED;
        unsafe {
            let hinst = GetModuleHandleW(null_mut());
            let class = wide("SkyshotHistory");
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            let (w1, h1) = size_at(1.0);
            let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.as_ptr(), null_mut(), WS_POPUP, 100, 100, w1, h1, null_mut(), null_mut(), hinst, null_mut());
            assert!(!hwnd.is_null());
            let view = View { entries: Vec::new(), scroll: 0, selected: 0, hover: None, this: "This PC", pinned: true, flash: None };
            let (seen, found) = crate::ui::history::Found::snapshot();
            let mut w = Win { hwnd, layer: Layer::new(w1, h1).unwrap(), bd: None, s: 1.0, x: 100, y: 100, view, before: null_mut(), before_types: false, tracking: false, wheel: 0, seen, fade: super::super::fade::Fade::done(), solid: 1.0, inside: true, flash: None, hold: None, last: Instant::now(), ticking: false, found, high: None, hidden: false, shown: 0 };
            w.render();
            WIN.with(|c| *c.borrow_mut() = Some(w));
            let state = || WIN.with(|c| c.borrow().as_ref().map(|w| (w.s, w.layer.w, w.layer.h, w.bd.as_ref().map(|b| (b.width(), b.height())))).unwrap());
            let sug = RECT { left: 100, top: 100, right: 100 + 2 * w1, bottom: 100 + 2 * h1 };
            SendMessageW(hwnd, WM_DPICHANGED, 192 | (192 << 16), &sug as *const RECT as LPARAM);
            let (s, lw, lh, bd) = state();
            assert_eq!((s, (lw, lh)), (2.0, size_at(2.0)));
            assert!((lw - 2 * w1).abs() <= 1 && (lh - 2 * h1).abs() <= 1);
            assert_eq!(bd, Some((((W * 2.0) as u32).div_ceil(4), ((H * 2.0) as u32).div_ceil(4))));
            let back = RECT { left: 100, top: 100, right: 100 + w1, bottom: 100 + h1 };
            SendMessageW(hwnd, WM_DPICHANGED, 96 | (96 << 16), &back as *const RECT as LPARAM);
            assert_eq!(state().0, 1.0);
            assert_eq!((state().1, state().2), (w1, h1));
            if let Some(w) = WIN.with(|c| c.borrow_mut().take()) {
                KillTimer(w.hwnd, T_FRAME);
                DestroyWindow(w.hwnd);
            }
        }
    }

    /// What `mark_up` did, in order, with an overlay that opens or does not.
    fn steps(opens: bool) -> (bool, Vec<&'static str>) {
        let did = RefCell::new(Vec::new());
        let img = crate::output::Image { w: 4, h: 4, px: vec![200; 4 * 4 * 4] };
        let opened = mark_up(
            img,
            || did.borrow_mut().push("hide"),
            |img| {
                // (the picture reaches the overlay whole)
                assert_eq!((img.w, img.h), (4, 4));
                did.borrow_mut().push("open");
                opens
            },
            || did.borrow_mut().push("close"),
            || did.borrow_mut().push("back"),
        );
        (opened, did.into_inner())
    }

    #[test]
    fn the_history_window_goes_only_once_the_overlay_opened() {
        // (opened: hidden before the screen is taken, closed after)
        assert_eq!(steps(true), (true, vec!["hide", "open", "close"]));
        // (not opened: the window is never closed, and comes back for another try)
        assert_eq!(steps(false), (false, vec!["hide", "open", "back"]));
    }

    /// Whether a click pastes or only copies, for the windows users come from most (made-up
    /// looks at them: nothing is asked of a real program, no key is sent).
    #[test]
    fn a_click_pastes_only_where_the_user_was_typing() {
        let seen = |ours: bool, caret: bool, class: &str| Seen { ours, caret, focus_class: class.into(), focus: null_mut() };
        let asked = std::cell::Cell::new(0);
        let object = |answer: bool| {
            let asked = &asked;
            move |_: HWND| {
                asked.set(asked.get() + 1);
                answer
            }
        };
        for (what, s, obj, want) in [
            ("Notepad, Windows 10", seen(false, true, "Edit"), false, true),
            ("Notepad, Windows 11", seen(false, true, "RichEditD2DPT"), false, true),
            ("Notepad, its caret not made yet", seen(false, false, "RichEditD2DPT"), false, true),
            ("Word", seen(false, true, "_WwG"), false, true),
            ("Notepad++", seen(false, false, "Scintilla"), false, true),
            ("a Windows Forms field", seen(false, false, "WindowsForms10.EDIT.app.0.141b42a_r6_ad1"), false, true),
            ("File Explorer, a name being typed", seen(false, true, "Edit"), false, true),
            ("a text box in Chrome or Edge", seen(false, false, "Chrome_RenderWidgetHostHWND"), true, true),
            ("a page in Chrome, no text box", seen(false, false, "Chrome_RenderWidgetHostHWND"), false, false),
            ("the desktop", seen(false, false, "SysListView32"), false, false),
            ("File Explorer, nothing chosen", seen(false, false, "DirectUIHWND"), false, false),
            ("a window with nothing in it that has the keyboard", seen(false, false, ""), false, false),
        ] {
            assert_eq!(types_in(&s, object(obj)), want, "{what}");
        }
        // (what Windows knows answers first: the program is asked of its caret only when
        // nothing else told)
        asked.set(0);
        assert!(types_in(&seen(false, true, "Chrome_RenderWidgetHostHWND"), object(true)));
        assert!(types_in(&seen(false, false, "Edit"), object(true)));
        assert_eq!(asked.get(), 0);
        // (none, or Skyshot's own: never, and nothing is asked)
        assert!(!types_in(&seen(true, true, "Edit"), object(true)));
        assert_eq!(asked.get(), 0);
        for c in ["Edit", "RICHEDIT50W", "RichEdit20W", "TRichEdit", "Scintilla", "TMemo", "ThunderRT6TextBox"] {
            assert!(edit_class(c), "{c}");
        }
        for c in ["", "Button", "ComboBox", "SysListView32", "SysTreeView32", "DirectUIHWND", "Chrome_WidgetWin_1", "WindowsForms10.BUTTON.app.0.1", "ConsoleWindowClass"] {
            assert!(!edit_class(c), "{c}");
        }
        // (none, and a window of Skyshot's own, even an edit field: only copied)
        assert!(!typing_in(null_mut()));
        unsafe {
            let edit = CreateWindowExW(0, wide("Edit").as_ptr(), null_mut(), WS_POPUP, 0, 0, 100, 20, null_mut(), null_mut(), GetModuleHandleW(null_mut()), null_mut());
            assert!(!edit.is_null());
            assert!(look(edit).ours && !typing_in(edit));
            DestroyWindow(edit);
        }
    }

    /// (by hand: `cargo test --release typing_in_the_window_in_front -- --ignored --nocapture`)
    /// What is seen of the window in front, and how long it took. It only asks: no key is
    /// sent, nothing is copied.
    #[test]
    #[ignore]
    fn typing_in_the_window_in_front() {
        warm();
        std::thread::sleep(std::time::Duration::from_secs(3));
        unsafe {
            windows_sys::Win32::System::Com::CoInitializeEx(std::ptr::null(), 2);
            let fg = GetForegroundWindow();
            for _ in 0..3 {
                let t = Instant::now();
                let seen = look(fg);
                let cheap = t.elapsed();
                let told = caret_told(if seen.focus.is_null() { fg } else { seen.focus });
                println!("caret {}, focus {:?}, caret object {told:?}; {:?} then {:?} in all; a click {}", seen.caret, seen.focus_class, cheap, t.elapsed(), if typing_in(fg) { "pastes" } else { "copies" });
            }
        }
    }

    /// The order of a click in the window that is not pinned: the click is heard and the row
    /// shows its sign first; the window closes, and pastes, only after the wait for the sign.
    #[test]
    fn the_history_shows_the_sign_first_and_closes_and_pastes_after() {
        let did = RefCell::new(Vec::new());
        // the sign is seen: the click, then the wait; nothing is closed or pasted yet
        click_then(true, || did.borrow_mut().push("click"), || did.borrow_mut().push("wait"), || did.borrow_mut().push("done"));
        assert_eq!(did.take(), vec!["click", "wait"]);
        // no sign to see (a capture under way, the row not in the list): at once
        click_then(false, || did.borrow_mut().push("click"), || did.borrow_mut().push("wait"), || did.borrow_mut().push("done"));
        assert_eq!(did.take(), vec!["click", "done"]);
        // after the wait: closed first (the keyboard back where the user was), then the keys
        let target = 0x7fff_fff5usize as HWND;
        for (paste, keys_go, want, says) in [
            (true, true, vec!["close", "keys"], Did::Pasted),
            // (the keys could not go there: the note that says Ctrl+V pastes it, and the
            // word is "Copied", never "Pasted")
            (true, false, vec!["close", "keys", "nowhere"], Did::Copied),
            // (a right click only copies: no keys, no note)
            (false, true, vec!["close"], Did::Copied),
        ] {
            let said = std::cell::Cell::new(None);
            held(
                Hold { paste, target },
                || did.borrow_mut().push("close"),
                |to, then| {
                    assert_eq!(to, target, "the keys go to the window the user was in");
                    did.borrow_mut().push("keys");
                    then(keys_go)
                },
                || did.borrow_mut().push("nowhere"),
                |d| said.set(Some(d)),
            );
            assert_eq!(did.take(), want);
            assert_eq!(said.get(), Some(says), "paste {paste}, keys went {keys_go}");
        }
        // (the window waits less than the sign lasts, and long enough to see its pulse)
        assert!(crate::ui::signal::HOLD_S >= 0.3 && crate::ui::signal::HOLD_S < crate::ui::signal::CHIP_S);
    }

    /// The window that is not pinned, hidden (never shown), with twelve entries in it.
    fn hidden_window() -> (HWND, Vec<Entry>) {
        unsafe {
            let hinst = GetModuleHandleW(null_mut());
            let class = wide("SkyshotHistory");
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            let (w1, h1) = size_at(1.0);
            let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.as_ptr(), null_mut(), WS_POPUP, 100, 100, w1, h1, null_mut(), null_mut(), hinst, null_mut());
            assert!(!hwnd.is_null());
            let entries: Vec<Entry> = (0..12).map(|i| Entry { text: format!("entry {i}"), at: 1000 - i, ..Default::default() }).collect();
            let view = View { entries: entries.clone(), scroll: 0, selected: 0, hover: None, this: "This PC", pinned: false, flash: None };
            let (seen, found) = crate::ui::history::Found::snapshot();
            let mut w = Win { hwnd, layer: Layer::new(w1, h1).unwrap(), bd: None, s: 1.0, x: 100, y: 100, view, before: null_mut(), before_types: false, tracking: false, wheel: 0, seen, fade: super::super::fade::Fade::done(), solid: 1.0, inside: true, flash: None, hold: None, last: Instant::now(), ticking: false, found, high: None, hidden: false, shown: 0 };
            w.render();
            WIN.with(|c| *c.borrow_mut() = Some(w));
            (hwnd, entries)
        }
    }

    /// The window itself (hidden, never shown): the row's sign shows, the window stays and
    /// takes no other click while it does, and goes at the end of the wait.
    #[test]
    fn the_history_window_stays_for_the_sign_and_then_goes() {
        unsafe {
            let (hwnd, entries) = hidden_window();
            let picked = entries[1].clone();
            // (a row scrolled out of sight: nothing to see, so no wait for it)
            let below = entries[ROWS + 2].clone();
            // (an entry that is not in the list has no row to show it on)
            assert!(!sign(&Entry { text: "elsewhere".into(), ..Default::default() }, Did::Copied));
            assert!(!sign(&below, Did::Copied));
            assert!(sign(&picked, Did::Copied));
            wait_for_sign(Hold { paste: false, target: null_mut() });
            let state = || WIN.with(|c| c.borrow().as_ref().map(|w| (w.flash.as_ref().map(|f| (f.0.clone(), f.2)), w.hold.is_some())));
            assert_eq!(state(), Some((Some((picked.id(), Did::Copied)), true)));
            // a click on another row meanwhile does nothing: the window is still there, the same
            let at = |row: usize| {
                let r = items(&WIN.with(|c| c.borrow().as_ref().unwrap().view.clone())).into_iter().find(|(i, _)| *i == Item::Row(row)).unwrap().1;
                (((r[0] + M + 5.0) as isize) | (((r[1] + M + 5.0) as isize) << 16)) as LPARAM
            };
            SendMessageW(hwnd, WM_LBUTTONUP, 0, at(2));
            SendMessageW(hwnd, WM_KEYDOWN, VK_ESCAPE as WPARAM, 0);
            assert!(is_open());
            assert_eq!(state(), Some((Some((picked.id(), Did::Copied)), true)));
            // the wait is over: it goes
            SendMessageW(hwnd, WM_TIMER, T_DONE, 0);
            assert!(!is_open());
            assert_eq!(IsWindow(hwnd), 0);
        }
    }

    /// A paste cut short while the window waits for its sign (Alt+Tab takes the keyboard, or
    /// its shortcut closes it): nothing is pasted anywhere, and since the entry is on the
    /// clipboard the pointer says "Copied", as a copy does, after the click that was heard. A
    /// copy cut short says nothing more: it said "Copied" at the click.
    #[test]
    fn a_paste_cut_short_during_the_wait_says_copied() {
        unsafe {
            for (paste, says) in [(true, vec!["Copied".to_string()]), (false, vec![])] {
                let (hwnd, entries) = hidden_window();
                SAID.with(|s| s.borrow_mut().clear());
                assert!(sign(&entries[1], if paste { Did::Pasted } else { Did::Copied }));
                wait_for_sign(Hold { paste, target: 0x7fff_fff5usize as HWND });
                assert!(SAID.with(|s| s.borrow().is_empty()), "nothing said while it waits");
                // another window takes the keyboard before the wait is over
                SendMessageW(hwnd, WM_ACTIVATE, WA_INACTIVE as WPARAM, 0);
                assert!(!is_open());
                assert_eq!(IsWindow(hwnd), 0);
                assert_eq!(SAID.with(|s| s.take()), says, "paste {paste}");
                // (the wait's timer went with the window: nothing pastes later)
                assert!(WAITING.with(|w| w.borrow().is_none()));
            }
        }
    }

    thread_local! {
        static THERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        static SENT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    fn fake_there(_: HWND) -> bool {
        THERE.get()
    }
    fn fake_send() -> bool {
        SENT.set(SENT.get() + 1);
        true
    }

    /// A paste waits for its window without holding the thread that draws the closed window's
    /// fade: it returns at once, the keys go only once the window has the keyboard, and never
    /// after the 30 looks (300 ms). A second paste settles the first, unsent: one Ctrl+V at most.
    /// (No key is sent: the window and the keys are made up.)
    #[test]
    fn a_paste_waits_for_its_window_without_holding_the_thread() {
        let target = 0x7fff_fff7usize as HWND;
        let got = std::rc::Rc::new(std::cell::Cell::new(None));
        let tell = |g: &std::rc::Rc<std::cell::Cell<Option<bool>>>| {
            let g = g.clone();
            Box::new(move |sent: bool| g.set(Some(sent))) as Box<dyn FnOnce(bool)>
        };
        THERE.set(false);
        SENT.set(0);
        let t = std::time::Instant::now();
        wait_for(target, fake_there, fake_send, tell(&got));
        assert!(t.elapsed().as_millis() < 5, "returned at once");
        assert_eq!((got.get(), SENT.get()), (None, 0), "no keys before the window is there");
        look_again();
        assert_eq!((got.get(), SENT.get()), (None, 0));
        THERE.set(true);
        look_again();
        assert_eq!((got.get(), SENT.get()), (Some(true), 1), "the keys go once it has the keyboard");
        look_again();
        assert_eq!(SENT.get(), 1, "once");
        // never there: settled unsent after the last look
        THERE.set(false);
        got.set(None);
        wait_for(target, fake_there, fake_send, tell(&got));
        for _ in 0..LOOKS - 1 {
            look_again();
        }
        assert_eq!(got.get(), None);
        look_again();
        assert_eq!((got.get(), SENT.get()), (Some(false), 1));
        // a second paste while one waits: the first is settled unsent
        let first = std::rc::Rc::new(std::cell::Cell::new(None));
        wait_for(target, fake_there, fake_send, tell(&first));
        got.set(None);
        THERE.set(true);
        wait_for(target, fake_there, fake_send, tell(&got));
        assert_eq!((first.get(), got.get(), SENT.get()), (Some(false), Some(true), 2));
        assert!(WAITING.with(|w| w.borrow().is_none()));
        assert_eq!(LOOKS * 10, 300);
    }
}
