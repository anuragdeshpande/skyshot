//! The window of the tray icon's right-click panel (what is on it: ui/panel.rs).

use crate::draw::set_theme;
use crate::glass::{self, Layer};
use crate::ui::panel::{self, capturing, folder, layout, Item, CAPTURING, M, W};
use crate::{capture, config, output, overlay, wide};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::Once;
use tiny_skia::Pixmap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::Sleep;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
const WM_MOUSELEAVE: u32 = 0x02A3;

struct Flyout {
    hwnd: HWND,
    layer: Layer,
    bd: Option<Pixmap>,
    scale: f32,
    hover: Option<Item>,
    x: i32,
    y: i32,
    tracking: bool,
    fade: super::fade::Fade,
}

thread_local! {
    static FLY: RefCell<Option<Flyout>> = const { RefCell::new(None) };
}

/// The timer that asks for frames while something on the panel moves.
const T_MOVE: usize = 8;

pub fn is_open() -> bool {
    FLY.with(|f| f.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

pub fn open() {
    if is_open() {
        return;
    }
    unsafe {
        // Sized for the monitor it opens on.
        let mut at: POINT = zeroed();
        GetCursorPos(&mut at);
        let s = crate::scale_at(at.x, at.y);
        let (_, ph) = layout(s);
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((ph + 2.0 * M) * s).round() as i32);
        let (pw, php, m) = ((W * s) as i32, (ph * s) as i32, (M * s).round() as i32);

        // Above the pointer, inside the work area of its monitor.
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let edge = (10.0 * s) as i32;
        let px = (pt.x - pw / 2).min(wa.right - edge - pw).max(wa.left + edge);
        let py = (pt.y - (12.0 * s) as i32 - php).min(wa.bottom - edge - php).max(wa.top + edge);
        let (x, y) = (px - m, py - m);

        let bd = capture::capture_rect(px, py, pw, php, false)
            .and_then(|shot| glass::backdrop(&shot.px, shot.w as usize, shot.h as usize, 0, 0, pw, php));

        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotFlyout");
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            RegisterClassW(&wc);
        });
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide("Skyshot").as_ptr(),
            WS_POPUP,
            x,
            y,
            ww,
            wh,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        if hwnd.is_null() {
            return;
        }
        let Some(layer) = Layer::new(ww, wh) else {
            DestroyWindow(hwnd);
            return;
        };
        let mut f = Flyout { hwnd, layer, bd, scale: s, hover: None, x, y, tracking: false, fade: super::fade::Fade::new() };
        panel::opened();
        f.render();
        FLY.with(|c| *c.borrow_mut() = Some(f));
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}

/// Renders the panel to a PNG without showing it (`skyshot --selftest-menu file.png`).
#[allow(unused_unsafe)]
pub fn selftest(path: &str) {
    // (a test may show the panel while an update look is under way)
    if crate::test_env("SKYSHOT_SELFTEST_CHECKING").is_some() {
        crate::update::begin();
    }
    unsafe {
        let s = crate::selftest_scale();
        let (_, ph) = layout(s);
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((ph + 2.0 * M) * s).round() as i32);
        let (pw, php, m) = ((W * s) as i32, (ph * s) as i32, (M * s).round() as i32);
        let (x, y) = (300, 200);
        let Some(shot) = crate::selftest_behind(x, y, ww, wh) else { return };
        let bd = glass::backdrop(&shot.px, ww as usize, wh as usize, m, m, pw, php);
        let Some(layer) = Layer::new(ww, wh) else { return };
        let mut f = Flyout { hwnd: null_mut(), layer, bd, scale: s, hover: Some(Item::Act(0)), x, y, tracking: false, fade: super::fade::Fade::done() };
        f.render();
        // Over the screen behind it, as it would look.
        crate::selftest_save(path, &shot.px, f.layer.bytes(), ww, wh);
    }
}

/// Stops waiting for a new shortcut and puts the hotkeys back.
pub fn end_capture() {
    if CAPTURING.with(|c| c.take()).is_some() {
        crate::register_hotkeys();
    }
}

/// Closes the panel at once: a row was clicked, and what it asked for follows (a capture
/// must not wait for it, nor find it on the screen).
pub fn close() {
    close_with(false);
}

/// The panel is dismissed (Esc, or a click beside it): it fades out over 110 ms, taking no
/// clicks (win/fade.rs); never in a capture that follows.
fn dismiss() {
    close_with(true);
}

fn close_with(fade: bool) {
    end_capture();
    panel::closed();
    if let Some(f) = FLY.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        unsafe { KillTimer(f.hwnd, T_MOVE) };
        let a = if fade { f.fade.alpha_now() } else { 0 };
        super::fade::fade_out(f.hwnd, f.layer, f.x, f.y, a);
    }
}

thread_local! {
    /// When the panel last closed because another window took the keyboard from it.
    static LOST: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// Whether the panel is open, or has this very moment closed because the keyboard was taken
/// from it: a press on the tray icon does that, just before the icon's message comes. (A
/// panel closed in any other way, a click beside it or one of its rows, does not count: the
/// next click on the icon opens it again at once.)
pub fn open_or_just_lost() -> bool {
    is_open() || LOST.with(|c| c.get()).map(|t| t.elapsed().as_millis() < 150).unwrap_or(false)
}

/// Draws the panel again, when it is open (an update look has ended).
pub fn refresh() {
    rerender();
}

fn rerender() {
    FLY.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(f) = g.as_mut() {
                f.render();
            }
        }
    });
}

enum Act {
    None,
    Close,
    Click(Item),
    /// New keys for the shortcut that was waiting.
    SetKey(config::Hotkey),
    CancelKey,
}

pub fn set_key(h: config::Hotkey) {
    let Some(i) = CAPTURING.with(|c| c.take()) else { return };
    let old = config::hotkeys()[i];
    config::set_hotkey(i, h);
    if !crate::register_hotkeys() {
        config::set_hotkey(i, old);
        crate::register_hotkeys();
        crate::notify("Skyshot", "That shortcut is already in use. The old one stays.");
    }
    rerender();
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let act = FLY.with(|c| match c.try_borrow_mut() {
        Ok(mut g) => g.as_mut().filter(|f| f.hwnd == hwnd).map(|f| f.handle(msg, wp, lp)),
        Err(_) => None,
    });
    match act {
        Some(Some(a)) => {
            match a {
                Act::None => {}
                Act::Close => {
                    if msg == WM_ACTIVATE && is_open() {
                        LOST.with(|c| c.set(Some(std::time::Instant::now())));
                    }
                    dismiss()
                }
                Act::Click(item) => click(item),
                Act::SetKey(h) => set_key(h),
                Act::CancelKey => {
                    end_capture();
                    rerender();
                }
            }
            0
        }
        // (it came while the panel was busy: taken when it is free)
        _ if msg == super::layer::WM_DPICHANGED || msg == super::layer::WM_DPI_LATER => {
            super::layer::dpi_later(hwnd, msg, wp);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn click(item: Item) {
    unsafe {
        match item {
            Item::Act(crate::ui::panel::ACT_HISTORY) => {
                close();
                crate::open_history();
            }
            Item::Act(i) => {
                use crate::ui::panel::*;
                close();
                Sleep(170); // let the panel leave the screen before it is captured
                match i {
                    ACT_AREA => overlay::open(false),
                    ACT_FULL => crate::full_save(),
                    ACT_TEXT => overlay::open_text(),
                    ACT_FREE => overlay::open_free(),
                    _ => overlay::open(true),
                }
            }
            Item::Theme(i) => {
                config::update(|c| c.theme = i as u8);
                set_theme(i as u8);
                rerender();
            }
            Item::Toggle(i) => {
                match i {
                    0 => config::update(|c| c.capture_cursor = !c.capture_cursor),
                    1 => config::update(|c| c.toasts = !c.toasts),
                    2 => config::update(|c| c.keep_selection = !c.keep_selection),
                    3 => config::update(|c| c.ask_save = !c.ask_save),
                    4 => config::update(|c| c.check_updates = !c.check_updates),
                    _ => crate::set_autostart(!crate::autostart_on()),
                }
                rerender();
            }
            Item::CheckNow => {
                // (the panel stays open: its update row shows the look and then the answer)
                crate::check_updates(true);
                FLY.with(|c| {
                    if let Some(f) = c.borrow().as_ref() {
                        SetTimer(f.hwnd, 7, 40, None);
                    }
                });
                rerender();
            }
            Item::Quit => {
                close();
                DestroyWindow(crate::tray_hwnd());
            }
            Item::Install => {
                close();
                crate::install();
            }
            Item::Uninstall => {
                close();
                crate::uninstall();
            }
            Item::Key(i) => {
                // The hotkeys are off while waiting, so the keys reach this panel.
                end_capture();
                crate::unregister_hotkeys();
                CAPTURING.with(|c| c.set(Some(i)));
                rerender();
            }
            Item::Folder(i) => {
                close();
                let d = wide(&folder(i).to_string_lossy());
                ShellExecuteW(null_mut(), wide("open").as_ptr(), d.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
            }
            Item::Devices => {
                close();
                super::devices::open();
            }
            Item::Settings => {
                close();
                super::settings::open(None);
            }
            Item::Change(i) => {
                close();
                let title = if i == 0 { "Folder for screenshots" } else { "Folder for recordings" };
                if let Some(p) = output::pick_folder(title, &folder(i)) {
                    // Not inside Skyshot's own folders: removing Skyshot removes those, and
                    // the captures are promised to stay.
                    let inside = |root: std::path::PathBuf| {
                        let (a, b) = (p.to_string_lossy().to_lowercase(), root.to_string_lossy().to_lowercase());
                        !b.is_empty() && (a == b || a.starts_with(&(b.trim_end_matches('\\').to_string() + "\\")))
                    };
                    if inside(super::setup::program_dir()) || inside(config::dir()) {
                        crate::notify("Choose another folder", "That one belongs to Skyshot itself and goes when Skyshot is removed.");
                    } else {
                        let p = p.to_string_lossy().into_owned();
                        config::update(|c| if i == 0 { c.shots_dir = p } else { c.videos_dir = p });
                    }
                }
            }
        }
    }
}

/// The panel's size in pixels at a scale.
fn size_at(s: f32) -> (i32, i32) {
    let (_, ph) = layout(s);
    (((W + 2.0 * M) * s).round() as i32, ((ph + 2.0 * M) * s).round() as i32)
}

impl Flyout {
    fn item_at(&self, mx: i32, my: i32) -> Option<Item> {
        panel::item_at(self.scale, mx, my)
    }

    /// The panel came onto a screen of another scale (WM_DPICHANGED; the scaling changed while
    /// it was open): laid out, drawn and put there at that scale, its glass taken again.
    fn rescale(&mut self, s: f32, layer: Layer, x: i32, y: i32) {
        let (_, ph) = layout(s);
        let (pw, php, m) = ((W * s) as i32, (ph * s) as i32, (M * s).round() as i32);
        (self.scale, self.layer, self.x, self.y) = (s, layer, x, y);
        self.bd = super::layer::glass_behind(self.hwnd, x + m, y + m, pw, php).or(self.bd.take());
        self.render();
    }

    fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<Act> {
        unsafe {
            match msg {
                WM_MOUSEMOVE => {
                    if !self.tracking {
                        let mut t: TRACKMOUSEEVENT = zeroed();
                        t.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
                        t.dwFlags = TME_LEAVE;
                        t.hwndTrack = self.hwnd;
                        TrackMouseEvent(&mut t);
                        self.tracking = true;
                    }
                    let h = self.item_at((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32);
                    if h != self.hover {
                        self.hover = h;
                        self.render();
                    }
                    Some(Act::None)
                }
                WM_MOUSELEAVE => {
                    self.tracking = false;
                    // (a button held down while the pointer left: given up, it eases back)
                    panel::release();
                    if self.hover.is_some() {
                        self.hover = None;
                        self.render();
                    }
                    Some(Act::None)
                }
                WM_SETCURSOR => {
                    let id = if self.hover.is_some() { IDC_HAND } else { IDC_ARROW };
                    SetCursor(LoadCursorW(null_mut(), id));
                    Some(Act::None)
                }
                // A row or button held down shows so at once (it acts when let go, as before).
                WM_LBUTTONDOWN => {
                    let (mx, my) = ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32);
                    panel::press(self.item_at(mx, my));
                    self.render();
                    Some(Act::None)
                }
                WM_LBUTTONUP | WM_RBUTTONUP => {
                    let (mx, my) = ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32);
                    if msg == WM_LBUTTONUP {
                        panel::release();
                        self.render();
                    }
                    // The window is larger than the panel, by the room for its shadow, and
                    // that room lies over the tray icon the panel was opened from: a click
                    // there never reaches the icon. It is a click beside the panel, and
                    // closes it (so a second click on the icon closes the panel).
                    let m = (M * self.scale) as i32;
                    let beside = mx < m || my < m || mx >= self.layer.w - m || my >= self.layer.h - m;
                    if beside {
                        Some(Act::Close)
                    } else if msg == WM_LBUTTONUP {
                        Some(self.item_at(mx, my).map(Act::Click).unwrap_or(Act::None))
                    } else {
                        Some(Act::None)
                    }
                }
                // Waiting for a shortcut: the first key that is not a modifier, with the
                // modifiers held. Print Screen only ever sends a key-up.
                WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP if capturing().is_some() => {
                    let vk = wp as u32;
                    let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
                    let modifier = matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5);
                    if up != (vk == 0x2C) || modifier {
                        Some(Act::None)
                    } else if vk == VK_ESCAPE as u32 {
                        Some(Act::CancelKey)
                    } else if vk == VK_BACK as u32 || vk == VK_DELETE as u32 {
                        // (Backspace or Delete: the shortcut is cleared and takes no key)
                        Some(Act::SetKey(config::Hotkey::NONE))
                    } else {
                        let down = |k: u16| GetKeyState(k as i32) < 0;
                        let mut mods = 0;
                        if down(VK_MENU) {
                            mods |= 1;
                        }
                        if down(VK_CONTROL) {
                            mods |= 2;
                        }
                        if down(VK_SHIFT) {
                            mods |= 4;
                        }
                        if down(VK_LWIN) || down(VK_RWIN) {
                            mods |= 8;
                        }
                        Some(Act::SetKey(config::Hotkey { mods, vk }))
                    }
                }
                WM_KEYDOWN if wp as u16 == VK_ESCAPE => Some(Act::Close),
                WM_ACTIVATE if (wp & 0xffff) as u32 == WA_INACTIVE => Some(Act::Close),
                // (the turning mark while an update look is under way)
                WM_TIMER if wp == super::fade::T_FADE => {
                    self.render();
                    Some(Act::None)
                }
                // (a frame of what moves on the panel: the highlight, the rows arriving)
                WM_TIMER if wp == T_MOVE => {
                    self.render();
                    Some(Act::None)
                }
                super::layer::WM_DPICHANGED | super::layer::WM_DPI_LATER => {
                    if let Some((s, layer, x, y)) = super::layer::rescaled(self.hwnd, wp, lp, self.scale, size_at) {
                        self.rescale(s, layer, x, y);
                    }
                    Some(Act::None)
                }
                WM_TIMER if wp == 7 => {
                    if !crate::update::checking() {
                        KillTimer(self.hwnd, 7);
                    }
                    self.render();
                    Some(Act::None)
                }
                _ => None,
            }
        }
    }
    fn render(&mut self) {
        let (lw, lh) = (self.layer.w, self.layer.h);
        panel::render(self.layer.bytes(), lw, lh, self.scale, self.hover, self.bd.as_ref());
        if !self.hwnd.is_null() {
            let (a, dy) = self.fade.step(self.hwnd, self.scale);
            self.layer.present(self.hwnd, self.x, self.y + dy, a);
            // (frames for as long as something on the panel moves)
            unsafe {
                if panel::animating() {
                    SetTimer(self.hwnd, T_MOVE, 15, None);
                } else {
                    KillTimer(self.hwnd, T_MOVE);
                }
            }
        }
    }
}
