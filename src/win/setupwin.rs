//! The installer's window: Skyshot's own, in the look of the tray panel, instead of two plain
//! message boxes. It asks (install, update or remove), shows that it is working while Windows
//! asks for permission and the files are written, and says when it is done.
//!
//! The work itself is in setup.rs and what the window shows is the shared ui/setup.rs; this
//! is only the window.

use super::setup;
use crate::glass::{self, Layer};
pub use crate::ui::setup::Mode;
use crate::ui::setup::{draw, items, Item, Page, View, H, HEAD, M, W};
use crate::{capture, output, wide};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::Once;
use tiny_skia::Pixmap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use std::time::Instant;
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_MOUSELEAVE: u32 = 0x02A3;
/// The administrator's part has ended; wParam is 0 (done), 1 (failed) or 2 (permission declined).
const WM_WORK_DONE: u32 = WM_APP + 1;

/// How the window was left.
pub enum Outcome {
    Cancelled,
    /// Installed; whether Skyshot is to start with Windows.
    Installed { autostart: bool },
    /// Removing was confirmed.
    Remove,
}

struct Win {
    hwnd: HWND,
    layer: Layer,
    bd: Option<Pixmap>,
    s: f32,
    x: i32,
    y: i32,
    view: View,
    tracking: bool,
    /// Since when the administrator's part runs: its bar starts at the same place each time.
    working: Instant,
    /// Its arrival: it fades in and rises a little, as the update window does (win/fade.rs).
    fade: super::fade::Fade,
}

/// The timer of the switch's knob and the outcome's check (`ui::setup::animating`).
const T_MOVE: usize = 2;

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
    static OUTCOME: RefCell<Option<Outcome>> = const { RefCell::new(None) };
}

/// The window's size in pixels at a scale.
fn size_at(s: f32) -> (i32, i32) {
    (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32)
}

impl Win {
    fn render(&mut self) {
        let (lw, lh) = (self.layer.w, self.layer.h);
        draw(self.layer.bytes(), lw, lh, self.s, &self.view, self.bd.as_ref(), &setup::program_dir().to_string_lossy());
        if !self.hwnd.is_null() {
            let (a, dy) = self.fade.step(self.hwnd, self.s);
            self.layer.present(self.hwnd, self.x, self.y + dy, a);
            // (frames while the switch's knob slides or the outcome's check pops)
            unsafe {
                if crate::ui::setup::animating() {
                    SetTimer(self.hwnd, T_MOVE, 15, None);
                } else {
                    KillTimer(self.hwnd, T_MOVE);
                }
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

    /// The item under a point of the window, in pixels.
    fn item_at(&self, mx: i32, my: i32) -> Option<Item> {
        let (x, y) = (mx as f32 / self.s - M, my as f32 / self.s - M);
        items(&self.view).into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }
}

/// Starts the administrator's part on a thread of its own: Windows' prompt and the copying
/// take as long as they take, and the window keeps drawing meanwhile.
fn start_work(w: &mut Win) {
    w.view.page = Page::Working;
    w.view.hover = None;
    w.working = Instant::now();
    w.render();
    let hwnd = w.hwnd as isize;
    // (frames for the travelling bar; with less motion it stands still: none)
    if !crate::ui::anim::reduced() {
        unsafe { SetTimer(w.hwnd, 1, 30, None) };
    }
    std::thread::spawn(move || {
        let code = match setup::install_admin() {
            Some(0) => 0,
            Some(c) => {
                // (3: a recording was still being written; the page says that)
                crate::ui::setup::BUSY.store(c == 3, std::sync::atomic::Ordering::SeqCst);
                1
            }
            None => 2,
        };
        unsafe {
            PostMessageW(hwnd as HWND, WM_WORK_DONE, code, 0);
        }
    });
}

fn click(w: &mut Win, item: Item) -> bool {
    match (item, w.view.mode, w.view.page) {
        (Item::Toggle, _, _) => {
            w.view.autostart = !w.view.autostart;
            w.render();
        }
        (Item::Primary, Mode::Install, Page::Ask | Page::Failed) => start_work(w),
        (Item::Primary, Mode::Remove, Page::Ask) => {
            OUTCOME.with(|o| *o.borrow_mut() = Some(Outcome::Remove));
            return true;
        }
        _ => return true,
    }
    false
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (mx, my) = ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32);
    // Some(true) closes the window; None leaves the message to Windows.
    let done = WIN.with(|c| {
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
                let h = w.item_at(mx, my);
                if h != w.view.hover {
                    w.view.hover = h;
                    w.render();
                }
                Some(false)
            }
            WM_MOUSELEAVE => {
                w.tracking = false;
                if w.view.hover.take().is_some() {
                    w.render();
                }
                Some(false)
            }
            WM_SETCURSOR if (lp & 0xffff) as u32 == HTCLIENT => {
                SetCursor(LoadCursorW(null_mut(), if w.view.hover.is_some() { IDC_HAND } else { IDC_ARROW }));
                Some(false)
            }
            WM_LBUTTONUP => Some(w.item_at(mx, my).map(|i| click(w, i)).unwrap_or(false)),
            WM_KEYDOWN if w.view.page != Page::Working => match wp as u16 {
                VK_RETURN => Some(click(w, Item::Primary)),
                VK_ESCAPE => Some(true),
                _ => Some(false),
            },
            // The window can be moved by its header.
            WM_MOVE => {
                (w.x, w.y) = (mx, my);
                Some(false)
            }
            // Onto a screen of another scale: drawn anew at it, where Windows puts it.
            super::layer::WM_DPICHANGED | super::layer::WM_DPI_LATER => {
                if let Some((s, layer, x, y)) = super::layer::rescaled(hwnd, wp, lp, w.s, size_at) {
                    w.rescale(s, layer, x, y);
                }
                Some(false)
            }
            WM_TIMER => {
                if wp == 1 {
                    w.view.phase = (w.working.elapsed().as_millis() % 1600) as f32 / 1600.0;
                }
                w.render();
                Some(false)
            }
            WM_WORK_DONE => {
                KillTimer(hwnd, 1);
                w.view.page = match wp {
                    0 => Page::Done,
                    1 => Page::Failed,
                    _ => Page::Ask,
                };
                w.render();
                SetForegroundWindow(hwnd);
                Some(false)
            }
            // (not while the files are being written)
            WM_CLOSE => Some(w.view.page != Page::Working),
            _ => None,
        }
    });
    match done {
        Some(true) => {
            if let Some(w) = WIN.with(|c| c.borrow_mut().take()) {
                // Left on the page that says it is done: it is installed, however the window
                // was closed.
                if w.view.page == Page::Done {
                    OUTCOME.with(|o| *o.borrow_mut() = Some(Outcome::Installed { autostart: w.view.autostart }));
                }
                // (it fades out over 110 ms from where it is, taking no clicks, as every
                // window the user closes and as the Mac's installer: win/fade.rs; the loop
                // below runs until it is gone)
                KillTimer(w.hwnd, 1);
                KillTimer(w.hwnd, T_MOVE);
                let a = w.fade.alpha_now();
                super::fade::fade_out(w.hwnd, w.layer, w.x, w.y, a);
            }
            0
        }
        Some(false) => 0,
        None => {
            // (it came while the window was busy: taken when it is free)
            if msg == super::layer::WM_DPICHANGED || msg == super::layer::WM_DPI_LATER {
                super::layer::dpi_later(hwnd, msg, wp);
                return 0;
            }
            if msg == WM_NCHITTEST {
                // The header moves the window; the rest is the window's own.
                let top = WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|w| (w.y, w.s)))).map(|(y, s)| ((my - y) as f32 / s - M) < HEAD);
                return if top == Some(true) { HTCAPTION as LRESULT } else { HTCLIENT as LRESULT };
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

/// Shows the window and stays until it is closed. `autostart` is how the "Start with Windows"
/// switch stands at first; `now` skips the page that asks and starts the work at once.
pub fn run(mode: Mode, autostart: bool, now: bool) -> Outcome {
    unsafe {
        // In the middle of the screen the pointer is on.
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
        let bd = capture::capture_rect(x + m, y + m, pw, ph, false)
            .and_then(|shot| glass::backdrop(&shot.px, shot.w as usize, shot.h as usize, 0, 0, pw, ph));

        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotSetup");
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            // (the exe's own icon, for the taskbar)
            wc.hIcon = LoadIconW(hinst, 1 as *const u16);
            RegisterClassW(&wc);
        });
        let title = if mode == Mode::Install { "Skyshot Setup" } else { "Remove Skyshot" };
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_APPWINDOW, class.as_ptr(), wide(title).as_ptr(), WS_POPUP, x, y, ww, wh, null_mut(), null_mut(), hinst, null_mut());
        let Some(layer) = (if hwnd.is_null() { None } else { Layer::new(ww, wh) }) else { return Outcome::Cancelled };
        let update = setup::program_dir().join("skyshot.exe").exists();
        let view = View { mode, page: Page::Ask, update, autostart, hover: None, phase: 0.0 };
        crate::ui::setup::closed();
        let mut w = Win { hwnd, layer, bd, s, x, y, view, tracking: false, working: Instant::now(), fade: super::fade::Fade::new() };
        w.render();
        OUTCOME.with(|o| *o.borrow_mut() = None);
        WIN.with(|c| *c.borrow_mut() = Some(w));
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        if now {
            WIN.with(|c| {
                if let Some(w) = c.borrow_mut().as_mut() {
                    start_work(w);
                }
            });
        }

        let mut msg: MSG = zeroed();
        // (and on while the closed window fades out)
        while (WIN.with(|c| c.borrow().is_some()) || super::fade::lingering()) && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    OUTCOME.with(|o| o.borrow_mut().take()).unwrap_or(Outcome::Cancelled)
}

/// Renders one page of the window to a PNG without showing it
/// (`skyshot --selftest-setup file.png`; `SKYSHOT_SETUP_PAGE` picks the page: 0 install,
/// 1 working, 2 done, 3 failed, 4 remove, 5 update).
pub fn selftest(path: &str) {
    let n: u32 = std::env::var("SKYSHOT_SETUP_PAGE").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let (mode, page, update) = match n {
        1 => (Mode::Install, Page::Working, false),
        2 => (Mode::Install, Page::Done, false),
        3 => (Mode::Install, Page::Failed, false),
        4 => (Mode::Remove, Page::Ask, false),
        5 => (Mode::Install, Page::Ask, true),
        _ => (Mode::Install, Page::Ask, false),
    };
    unsafe {
        let s = GetDpiForSystem() as f32 / 96.0;
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
        let Some(shot) = crate::selftest_behind(300, 200, ww, wh) else { return };
        let bd = glass::backdrop(&shot.px, ww as usize, wh as usize, m, m, pw, ph);
        let Some(mut layer) = Layer::new(ww, wh) else { return };
        let view = View { mode, page, update, autostart: true, hover: if n == 0 { Some(Item::Primary) } else { None }, phase: 0.3 };
        draw(layer.bytes(), ww, wh, s, &view, bd.as_ref(), &setup::program_dir().to_string_lossy());
        // Over the screen behind it, as it would look.
        let mut px = shot.px.clone();
        for (d, sp) in px.chunks_exact_mut(4).zip(layer.bytes().chunks_exact(4)) {
            let inv = 255 - sp[3] as u32;
            for i in 0..3 {
                d[i] = (sp[i] as u32 + d[i] as u32 * inv / 255).min(255) as u8;
            }
        }
        let img = output::Image { w: ww as u32, h: wh as u32, px };
        if let Some(d) = output::encode_png(&img) {
            let _ = std::fs::write(path, d);
        }
    }
}
