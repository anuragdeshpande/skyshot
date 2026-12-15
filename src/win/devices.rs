//! The Devices window on Windows. What it shows is the shared ui/devices.rs; what it does is
//! src/sync. Here: the window, the mouse and keys, and joining on a thread of its own.

use crate::glass::{self, Layer};
use crate::ui::devices::{draw, items, Item, Page, View, H, HEAD, M, W};
use crate::{capture, sync, wide};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::Once;
use std::time::Instant;
use tiny_skia::Pixmap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_MOUSELEAVE: u32 = 0x02A3;
/// Joining is over; wParam is 1 when it worked, lParam a boxed message.
const WM_JOINED: u32 = WM_APP + 1;
/// How joining ended (and what to say), waiting for the main thread.
static JOINED: std::sync::Mutex<Option<(bool, String)>> = std::sync::Mutex::new(None);
/// The timer that keeps the window current (computers, the code's time, the bar).
const T_TICK: usize = 1;
/// Frames while the tile under the pointer glides.
const T_FRAME: usize = 2;

struct Win {
    hwnd: HWND,
    layer: Layer,
    bd: Option<Pixmap>,
    s: f32,
    x: i32,
    y: i32,
    view: View,
    started: Instant,
    tracking: bool,
    /// Where the pointer is on the window while it is there (pixels): what it is on is looked
    /// at again whenever the window is drawn, as the list can change under a still pointer.
    mouse: Option<(i32, i32)>,
    fade: super::fade::Fade,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
}

impl Win {
    /// Frames while something moves (the tile, a switch's knob).
    fn frames(&self) {
        if crate::ui::devices::animating() {
            unsafe { SetTimer(self.hwnd, T_FRAME, 15, None) };
        }
    }

    fn render(&mut self) {
        self.view.sync = sync::view();
        // (out of the group, or on another page, there is no row to rename or take out)
        if !self.view.sync.in_group || self.view.page != Page::Main {
            self.view.editing = None;
            self.view.removing = None;
        }
        // (the computers can come, go or change places under a still pointer: what it is on
        // is what is there now)
        if let Some((mx, my)) = self.mouse {
            self.view.hover = self.item_at(mx, my);
        }
        let (lw, lh) = (self.layer.w, self.layer.h);
        draw(self.layer.bytes(), lw, lh, self.s, &self.view, self.bd.as_ref());
        let (a, dy) = self.fade.step(self.hwnd, self.s);
        self.layer.present(self.hwnd, self.x, self.y + dy, a);
        // (a new page, a row that moves or comes, a hover or a press: frames meanwhile)
        self.frames();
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

    fn go(&mut self, page: Page) {
        self.view.page = page;
        self.view.hover = None;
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

/// Opens the window in the middle of the screen the pointer is on.
pub fn open() {
    if is_open() {
        return;
    }
    // (sharing runs whenever this computer is in a group; opening the window starts it too)
    sync::start();
    unsafe {
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let s = crate::scale_at((wa.left + wa.right) / 2, (wa.top + wa.bottom) / 2);
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
        let (x, y) = ((wa.left + wa.right - ww) / 2, (wa.top + wa.bottom - wh) / 2);
        let bd = capture::capture_rect(x + m, y + m, pw, ph, false).and_then(|shot| glass::backdrop(&shot.px, shot.w as usize, shot.h as usize, 0, 0, pw, ph));

        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotDevices");
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            wc.hIcon = LoadIconW(hinst, 1 as *const u16);
            RegisterClassW(&wc);
        });
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_APPWINDOW, class.as_ptr(), wide("Skyshot Devices").as_ptr(), WS_POPUP, x, y, ww, wh, null_mut(), null_mut(), hinst, null_mut());
        let Some(layer) = (if hwnd.is_null() { None } else { Layer::new(ww, wh) }) else { return };
        let view = View { page: Page::Main, hover: None, sync: sync::view(), typed: String::new(), share_clip: crate::config::get().share_clip, share_pictures: crate::config::get().share_pictures, clip_note: None, error: String::new(), phase: 0.0, editing: None, caret: None, removing: None };
        let mut w = Win { hwnd, layer, bd, s, x, y, view, started: Instant::now(), tracking: false, mouse: None, fade: super::fade::Fade::new() };
        crate::ui::devices::opened();
        w.render();
        WIN.with(|c| *c.borrow_mut() = Some(w));
        SetTimer(hwnd, T_TICK, 500, None);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}

fn close() {
    if let Some(w) = WIN.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        let shows_code = w.view.page == Page::Code;
        if shows_code {
            sync::close_pairing();
        }
        // (a joining still on its way does not join behind a closed window)
        sync::cancel_join();
        if !sync::view().in_group {
            sync::stop();
        }
        unsafe {
            KillTimer(w.hwnd, T_TICK);
            KillTimer(w.hwnd, T_FRAME);
            crate::ui::devices::closed();
        }
        // (it fades out over 110 ms; a pairing code it shows goes at once)
        let a = if shows_code { 0 } else { w.fade.alpha_now() };
        super::fade::fade_out(w.hwnd, w.layer, w.x, w.y, a);
    }
}

/// Digits on the clipboard (a code copied from a message), at most six.
fn clipboard_digits() -> String {
    clipboard_text().chars().filter(|c| c.is_ascii_digit()).take(6).collect()
}

/// The text on the clipboard (its first line, at most 200 characters).
fn clipboard_text() -> String {
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return String::new();
        }
        let h = GetClipboardData(13 /* CF_UNICODETEXT */);
        let mut out = String::new();
        if !h.is_null() {
            let p = GlobalLock(h) as *const u16;
            if !p.is_null() {
                let cap = (GlobalSize(h) / 2).min(4096);
                let mut n = 0;
                while n < cap && *p.add(n) != 0 {
                    n += 1;
                }
                out = String::from_utf16_lossy(std::slice::from_raw_parts(p, n)).lines().next().unwrap_or("").chars().take(200).collect();
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
        out
    }
}

/// What a click or a key asks for; done after the window's state is let go.
enum Act {
    None,
    Close,
    Join(String),
}

/// (on a connection's thread) Another computer took this one out of the group: it has left
/// it, and asks whether to clear the clipboard history here too.
pub fn taken_out(by: String) {
    let who = if by.is_empty() { "Another computer".to_string() } else { by };
    let text = format!("{who} took this computer out of the Skyshot group.\n\nClear the clipboard history on this computer too? Pinned entries stay.");
    let yes = unsafe { MessageBoxW(null_mut(), wide(&text).as_ptr(), wide("Skyshot").as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND) } == IDYES;
    if yes {
        crate::history::clear();
    }
    log_out(yes);
}

fn log_out(cleared: bool) {
    crate::sync::note(if cleared { "Taken out of the group; the clipboard history was cleared" } else { "Taken out of the group" });
}

/// Ends renaming a computer: with `keep`, the typed name is given to it on every computer of
/// the group; else it stays as it was.
fn end_editing(w: &mut Win, keep: bool) {
    w.view.caret = None;
    if let Some((id, typed)) = w.view.editing.take() {
        if keep {
            sync::rename(id.as_deref(), &typed);
        }
    }
    w.render();
}

fn click(w: &mut Win, item: Item) -> Act {
    // (a click anywhere else ends the renaming and keeps the name; a click on the row being
    // renamed leaves it be; a click on another row renames that one next)
    if w.view.editing.is_some() {
        let editing = w.view.editing.as_ref().map(|e| e.0.clone());
        if matches!(item, Item::Name(n) if crate::ui::devices::row_of(&w.view, n).map(|r| r.0) == editing) {
            return Act::None;
        }
        end_editing(w, true);
    }
    match (item, w.view.page) {
        (Item::RemoveYes, _) => {
            match w.view.removing.take().map(|r| r.0) {
                Some(Some(id)) => sync::remove(&id),
                Some(None) => sync::leave(),
                None => {}
            }
            w.render();
        }
        (Item::RemoveNo, _) => {
            w.view.removing = None;
            w.render();
        }
        (Item::Name(n), Page::Main) => {
            w.view.removing = None;
            w.view.editing = crate::ui::devices::row_of(&w.view, n);
            w.view.caret = None;
            w.render();
        }
        (Item::Close, _) => return Act::Close,
        (Item::ShareClip, _) => {
            crate::config::update(|c| c.share_clip = !c.share_clip);
            w.view.share_clip = crate::config::get().share_clip;
            // (off: text from the others is refused here too)
            crate::sync::take_text(w.view.share_clip);
            w.render();
            w.frames();
        }
        (Item::SharePictures, _) => {
            crate::config::update(|c| c.share_pictures = !c.share_pictures);
            w.view.share_pictures = crate::config::get().share_pictures;
            sync::take_pictures(w.view.share_pictures);
            w.render();
            w.frames();
        }
        (Item::Primary, Page::Main) => {
            if sync::open_pairing().is_some() {
                w.go(Page::Code);
            } else {
                w.render();
            }
        }
        (Item::Primary, Page::Code) => {
            sync::close_pairing();
            w.go(Page::Main);
        }
        (Item::Primary, Page::Join) if w.view.typed.len() == 6 => {
            w.view.error.clear();
            w.started = Instant::now();
            w.go(Page::Joining);
            // (its bar travels on the frames, not on the half-second look: smooth)
            if !crate::ui::anim::reduced() {
                unsafe { SetTimer(w.hwnd, T_FRAME, 15, None) };
            }
            return Act::Join(w.view.typed.clone());
        }
        (Item::Secondary, Page::Main) if w.view.sync.in_group => {
            sync::leave();
            w.render();
        }
        (Item::Secondary, Page::Main) => {
            w.view.typed.clear();
            w.view.error.clear();
            w.go(Page::Join);
        }
        (Item::Secondary, Page::Join) => w.go(Page::Main),
        _ => {}
    }
    Act::None
}

fn perform(act: Act) {
    match act {
        Act::None => {}
        Act::Close => close(),
        Act::Join(code) => {
            let Some(hwnd) = WIN.with(|c| c.borrow().as_ref().map(|w| w.hwnd as isize)) else { return };
            std::thread::spawn(move || {
                let r = sync::join(&code);
                let (ok, text) = match r {
                    Ok(n) => (1usize, format!("Joined the group through {n}")),
                    Err(e) => (0, e),
                };
                *JOINED.lock().unwrap_or_else(|e| e.into_inner()) = Some((ok == 1, text));
                unsafe {
                    PostMessageW(hwnd as HWND, WM_JOINED, 0, 0);
                }
            });
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (mx, my) = ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32);
    let act = WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return None };
        let w = g.as_mut().filter(|w| w.hwnd == hwnd)?;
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
                w.mouse = Some((mx, my));
                let h = w.item_at(mx, my);
                if h != w.view.hover {
                    w.view.hover = h;
                    w.render();
                }
                Some(Act::None)
            }
            WM_MOUSELEAVE => {
                w.tracking = false;
                w.mouse = None;
                // (a button held down while the pointer left: given up, it eases back)
                crate::ui::devices::release();
                w.view.hover = None;
                w.render();
                Some(Act::None)
            }
            // A button held down shows so at once; it acts when let go, as before.
            WM_LBUTTONDOWN => {
                crate::ui::devices::press(w.item_at(mx, my));
                w.render();
                Some(Act::None)
            }
            WM_SETCURSOR if (lp & 0xffff) as u32 == HTCLIENT => {
                SetCursor(LoadCursorW(null_mut(), if w.view.hover.is_some() { IDC_HAND } else { IDC_ARROW }));
                Some(Act::None)
            }
            // (a click on an empty spot keeps a name being typed, as on a Mac)
            WM_LBUTTONUP => Some(match {
                crate::ui::devices::release();
                w.item_at(mx, my)
            } {
                // (a click in the name being typed puts the caret there)
                Some(Item::Name(n)) if w.view.editing.is_some() && crate::ui::devices::row_of(&w.view, n).map(|r| r.0) == w.view.editing.as_ref().map(|e| e.0.clone()) => {
                    w.view.caret = Some(crate::ui::devices::caret_at(&w.view, mx as f32 / w.s - M, w.s));
                    w.render();
                    Act::None
                }
                Some(i) => click(w, i),
                None => {
                    if w.view.editing.is_some() {
                        end_editing(w, true);
                    }
                    Act::None
                }
            }),
            // Renaming a computer: letters, Backspace, Ctrl+V; Enter keeps it, Esc does not.
            WM_CHAR if w.view.editing.is_some() => {
                let c = char::from_u32(wp as u32).unwrap_or('\0');
                let at = crate::ui::devices::caret(&w.view);
                if let Some((_, typed)) = w.view.editing.as_mut() {
                    // (typed at the caret: a name of at most 40 characters takes no more)
                    let mut chars: Vec<char> = typed.chars().collect();
                    let mut at = at;
                    if c == '\u{8}' {
                        if at > 0 {
                            chars.remove(at - 1);
                            at -= 1;
                        }
                    } else {
                        let add: Vec<char> = if c == '\u{16}' { clipboard_text().chars().collect() } else if !c.is_control() { vec![c] } else { vec![] };
                        let add: Vec<char> = add.into_iter().take(40usize.saturating_sub(chars.len())).collect();
                        chars.splice(at..at, add.iter().copied());
                        at += add.len();
                    }
                    *typed = chars.into_iter().collect();
                    w.view.caret = Some(at);
                }
                w.render();
                Some(Act::None)
            }
            // A right click on a computer asks whether to take it out of the group.
            WM_RBUTTONUP => {
                if let Some(Item::Name(n)) = w.item_at(mx, my) {
                    if w.view.editing.is_some() {
                        end_editing(w, false);
                    }
                    w.view.removing = crate::ui::devices::row_of(&w.view, n);
                    w.render();
                }
                Some(Act::None)
            }
            WM_KEYDOWN if w.view.removing.is_some() && wp as u16 == VK_ESCAPE => {
                w.view.removing = None;
                w.render();
                Some(Act::None)
            }
            WM_KEYDOWN if w.view.editing.is_some() => {
                let len = w.view.editing.as_ref().map(|e| e.1.chars().count()).unwrap_or(0);
                let at = crate::ui::devices::caret(&w.view);
                match wp as u16 {
                    VK_RETURN => end_editing(w, true),
                    VK_ESCAPE => end_editing(w, false),
                    // (the caret: arrows, Home and End; Delete takes the character after it)
                    VK_LEFT => w.view.caret = Some(at.saturating_sub(1)),
                    VK_RIGHT => w.view.caret = Some((at + 1).min(len)),
                    VK_HOME => w.view.caret = Some(0),
                    VK_END => w.view.caret = Some(len),
                    VK_DELETE if at < len => {
                        if let Some((_, typed)) = w.view.editing.as_mut() {
                            let mut chars: Vec<char> = typed.chars().collect();
                            chars.remove(at);
                            *typed = chars.into_iter().collect();
                        }
                    }
                    _ => {}
                }
                w.render();
                Some(Act::None)
            }
            // Typing the code: digits, Backspace, Ctrl+V; Enter joins; Esc goes back or closes.
            WM_CHAR if w.view.page == Page::Join => {
                let c = char::from_u32(wp as u32).unwrap_or('\0');
                if c.is_ascii_digit() && w.view.typed.len() < 6 {
                    w.view.typed.push(c);
                    w.view.error.clear();
                } else if c == '\u{8}' {
                    w.view.typed.pop();
                } else if c == '\u{16}' {
                    w.view.typed = clipboard_digits();
                }
                w.render();
                Some(Act::None)
            }
            WM_KEYDOWN if w.view.page != Page::Joining => match wp as u16 {
                VK_RETURN => Some(click(w, Item::Primary)),
                VK_ESCAPE if w.view.page == Page::Main => Some(Act::Close),
                VK_ESCAPE => Some(click(w, if w.view.page == Page::Code { Item::Primary } else { Item::Secondary })),
                _ => Some(Act::None),
            },
            WM_MOVE => {
                (w.x, w.y) = (mx, my);
                Some(Act::None)
            }
            // Onto a screen of another scale: drawn anew at it, where Windows puts it.
            super::layer::WM_DPICHANGED | super::layer::WM_DPI_LATER => {
                if let Some((s, layer, x, y)) = super::layer::rescaled(hwnd, wp, lp, w.s, size_at) {
                    w.rescale(s, layer, x, y);
                }
                Some(Act::None)
            }
            WM_TIMER if wp == T_FRAME => {
                let joining = w.view.page == Page::Joining && !crate::ui::anim::reduced();
                if joining {
                    w.view.phase = (w.started.elapsed().as_millis() % 1600) as f32 / 1600.0;
                }
                w.render();
                if !crate::ui::devices::animating() && !joining {
                    KillTimer(hwnd, T_FRAME);
                }
                Some(Act::None)
            }
            WM_TIMER => {
                w.view.phase = (w.started.elapsed().as_millis() % 1600) as f32 / 1600.0;
                // (the code ran out, or someone joined with it: back to the list)
                if w.view.page == Page::Code && sync::view().code.is_none() {
                    w.view.page = Page::Main;
                }
                w.render();
                Some(Act::None)
            }
            WM_JOINED => {
                let Some((ok, text)) = JOINED.lock().unwrap_or_else(|e| e.into_inner()).take() else { return Some(Act::None) };
                if ok {
                    w.view.page = Page::Main;
                } else {
                    w.view.page = Page::Join;
                    w.view.error = text;
                }
                w.render();
                Some(Act::None)
            }
            WM_CLOSE => Some(Act::Close),
            _ => None,
        }
    });
    match act {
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
            if msg == WM_NCHITTEST {
                let top = WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|w| (w.x, w.y, w.s))));
                if let Some((wx, wy, s)) = top {
                    let (x, y) = ((mx - wx) as f32 / s - M, (my - wy) as f32 / s - M);
                    // (the × is a button, not part of the header)
                    if y < HEAD && x < W - 60.0 {
                        return HTCAPTION as LRESULT;
                    }
                }
                return HTCLIENT as LRESULT;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

/// Renders one page of the window to a PNG without showing it (`skyshot --selftest-devices
/// file.png`; `SKYSHOT_DEVICES_PAGE`: 0 outside a group, 1 a group, 2 the code, 3 joining with
/// a wrong code typed, 4 joining under way).
#[allow(unused_unsafe)]
pub fn selftest(path: &str) {
    use crate::sync::{PeerView, View as Sync};
    let n: u32 = std::env::var("SKYSHOT_DEVICES_PAGE").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let peers = vec![PeerView { id: "a1".into(), name: "MacBook".into(), connected: true }, PeerView { id: String::new(), name: "OFFICE-PC".into(), connected: false }];
    let sync = Sync {
        running: true,
        name: "STUDIO-PC".into(),
        in_group: n != 0 && n != 3 && n != 4,
        code: if n == 2 { Some(("482915".into(), 104)) } else { None },
        peers: if n == 1 { peers } else { vec![] },
        note: if n == 1 { "Joined through OFFICE-PC, a very long name".into() } else { String::new() },
    };
    let (page, typed, error) = match n {
        2 => (Page::Code, "", ""),
        3 => (Page::Join, "48291", "The code was not accepted"),
        4 => (Page::Joining, "482915", ""),
        _ => (Page::Main, "", ""),
    };
    let view = View { page, hover: None, sync, typed: typed.into(), share_clip: true, share_pictures: true, clip_note: None, error: error.into(), phase: 0.3, editing: None, caret: None, removing: None };
    // (`SKYSHOT_DEVICES_EDIT`: the second computer being renamed, with what is typed; `SKYSHOT_DEVICES_HOVER`: the pointer on its row)
    let mut view = view;
    view.editing = std::env::var("SKYSHOT_DEVICES_EDIT").ok().map(|t| (Some("a1".into()), t)); view.caret = std::env::var("SKYSHOT_DEVICES_CARET").ok().and_then(|c| c.parse().ok()); if std::env::var_os("SKYSHOT_DEVICES_REMOVE").is_some() { view.removing = Some((Some("a1".into()), "MacBook".into())); }
    if std::env::var_os("SKYSHOT_DEVICES_HOVER").is_some() {
        view.hover = Some(crate::ui::devices::Item::Name(1));
    }
    unsafe {
        let s = crate::selftest_scale();
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
        let Some(shot) = crate::selftest_behind(300, 200, ww, wh) else { return };
        let bd = glass::backdrop(&shot.px, ww as usize, wh as usize, m, m, pw, ph);
        let Some(mut layer) = Layer::new(ww, wh) else { return };
        draw(layer.bytes(), ww, wh, s, &view, bd.as_ref());
        crate::selftest_save(path, &shot.px, layer.bytes(), ww, wh);
    }
}
