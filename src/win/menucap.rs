//! "Skyshot" chosen in the right-click menu of the desktop or a folder: the wait for that menu
//! to be off the screen, and a window that hears the mouse meanwhile.
//!
//! Windows fades the chosen item out for a moment after the click, so the capture has to wait
//! (see `wait_for_menu_gone` in mod.rs). Whoever starts dragging in that moment dragged on the
//! desktop: icons were selected, and the selection frame of the desktop ended up in the picture.
//! So a window that only listens goes over every monitor the moment the command arrives. It
//! shows nothing (one part in 255 of mid grey, which changes no pixel that is not pure black or
//! white, and from Windows 10 2004 on it is left out of captures altogether, as the notes are),
//! takes every press of the mouse, and shows the selection cross, so it is plain that the capture
//! has begun. When the menu is gone the screen is captured and the overlay opens with what the
//! left button did meanwhile (`Carried`): an area begun too early simply goes on.
//!
//! The window is in the Skyshot that captures, not in the `--capture` that the menu starts:
//! that one hands over at once and ends. With no Skyshot running it is the same process.
//! It never takes the keyboard, so the window that was in front looks in front in the picture;
//! Esc is asked after on every tick instead.

use crate::ui::overlay::Carried;
use crate::wide;
use std::cell::RefCell;
use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::Once;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::Graphics::Gdi::{GetStockObject, GRAY_BRUSH};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

struct Catch {
    /// How old the `--capture` that asked was when it asked, ms: the fade began before it.
    age: u64,
    began: std::time::Instant,
    /// Windows fades the chosen item of a menu out (it can be switched off).
    fades: bool,
    /// Where the window's corner is on the screen.
    origin: (i32, i32),
    /// What the left button did so far, in screen pixels.
    press: Option<Carried>,
    ticks: u32,
}

thread_local! {
    static CATCH: RefCell<Option<Catch>> = const { RefCell::new(None) };
}

const T_WAIT: usize = 0x3E7C;
/// How often the wait is looked at, ms.
const TICK_MS: u32 = 10;
/// For how many ticks a menu still on the screen is waited for (a second and a half: a menu
/// of another program may stay open).
const MENU_TICKS: u32 = 150;

/// From which build of Windows a window can be left out of captures (Windows 10 2004). Before
/// it, asking for that blackens the window in the picture instead: there it is not asked for.
pub fn leaves_out_of_captures(build: u32) -> bool {
    build >= 19041
}

pub fn windows_build() -> u32 {
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
    }
    unsafe {
        let mut v: OSVERSIONINFOW = zeroed();
        v.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
        if RtlGetVersion(&mut v) == 0 {
            v.dwBuildNumber
        } else {
            0
        }
    }
}

fn esc_down() -> bool {
    // (either bit: down now, or pressed since it was last asked after)
    unsafe { GetAsyncKeyState(VK_ESCAPE as i32) != 0 }
}

pub fn active() -> bool {
    CATCH.with(|c| c.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// Begins: the listening window goes up at once, and the capture follows when the menu is gone.
/// `age`: how long ago the `--capture` that asked was started, ms.
pub fn start(age: u64) {
    if active() || super::overlay::is_open() || crate::rec::active() || crate::scroll::active() {
        return;
    }
    unsafe {
        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotCatch");
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_CROSS);
            // (mid grey: at one part in 255 it rounds away to nothing)
            wc.hbrBackground = GetStockObject(GRAY_BRUSH);
            RegisterClassW(&wc);
        });
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            std::ptr::null(),
            WS_POPUP,
            x,
            y,
            w,
            h,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        if hwnd.is_null() {
            // (no window to listen with: the capture alone, after the same wait)
            crate::wait_for_menu_gone();
            super::overlay::open_from_menu(None);
            ended();
            return;
        }
        // (not wholly see-through: Windows passes the mouse through a window that is)
        SetLayeredWindowAttributes(hwnd, 0, 1, LWA_ALPHA);
        if leaves_out_of_captures(windows_build()) {
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
        // (an Esc pressed some time before is not this one's)
        GetAsyncKeyState(VK_ESCAPE as i32);
        CATCH.with(|c| *c.borrow_mut() = Some(Catch { age, began: std::time::Instant::now(), fades: crate::menu_fades(), origin: (x, y), press: None, ticks: 0 }));
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(hwnd, T_WAIT, TICK_MS, None);
    }
}

/// The listening window is gone. A Skyshot that was started for this one capture ends when
/// nothing came of it (see the tray window's timer).
fn ended() {
    if crate::oneshot() && !super::overlay::is_open() {
        unsafe {
            SetTimer(crate::tray_hwnd(), 99, 200, None);
        }
    }
}

fn close(hwnd: HWND) {
    CATCH.with(|c| *c.borrow_mut() = None);
    unsafe {
        KillTimer(hwnd, T_WAIT);
        DestroyWindow(hwnd);
    }
    ended();
}

/// One look at the wait; when it is over, the capture and the overlay.
fn tick(hwnd: HWND) {
    if esc_down() {
        close(hwnd);
        return;
    }
    let due = CATCH.with(|c| {
        let mut g = c.borrow_mut();
        let Some(s) = g.as_mut() else { return false };
        s.ticks += 1;
        if s.ticks <= MENU_TICKS && crate::menu_shown() {
            return false;
        }
        crate::menu_wait_left(s.age + s.began.elapsed().as_millis() as u64, s.fades) == 0
    });
    if !due {
        return;
    }
    unsafe {
        KillTimer(hwnd, T_WAIT);
        // What was just taken off the screen is gone from it with the next frame put together:
        // two of them, since the first may have been under way already.
        DwmFlush();
        DwmFlush();
        // What the mouse did up to this moment is taken in first.
        let mut msg: MSG = zeroed();
        while PeekMessageW(&mut msg, hwnd, WM_MOUSEFIRST, WM_MOUSELAST, PM_REMOVE) != 0 {
            DispatchMessageW(&msg);
        }
    }
    if esc_down() {
        close(hwnd);
        return;
    }
    let press = CATCH.with(|c| c.borrow_mut().as_mut().and_then(|s| s.press.take()));
    // The overlay comes up over this window, which goes only then: at no moment does a press
    // reach the desktop. With the button still down the overlay takes the mouse over, so the
    // end of the drag comes to it.
    super::overlay::open_from_menu(press);
    close(hwnd);
}

fn xy(lp: LPARAM) -> (i32, i32) {
    ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // (a point of the window, on the screen; and the state, while it is there)
    let at = |s: &Catch| {
        let (x, y) = xy(lp);
        (x + s.origin.0, y + s.origin.1)
    };
    let with = |f: &dyn Fn(&mut Catch)| {
        CATCH.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                if let Some(s) = g.as_mut() {
                    f(s);
                }
            }
        })
    };
    match msg {
        WM_TIMER if wp == T_WAIT => {
            tick(hwnd);
            0
        }
        // A click does not bring this window to the front: the one that was there stays so.
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_SETCURSOR => {
            let mut p: POINT = zeroed();
            GetCursorPos(&mut p);
            let mut cur = super::overlay::cross_cursor(crate::scale_at(p.x, p.y));
            if cur.is_null() {
                cur = LoadCursorW(null_mut(), IDC_CROSS);
            }
            SetCursor(cur);
            1
        }
        WM_LBUTTONDOWN => {
            let alt = GetKeyState(VK_MENU as i32) < 0;
            let mut first = false;
            CATCH.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(s) = g.as_mut().filter(|s| s.press.is_none()) {
                        let (x, y) = at(s);
                        // (MK_SHIFT, MK_CONTROL: as the overlay's own window reads them)
                        s.press = Some(Carried::press(x, y, wp & 0x4 != 0, wp & 0x8 != 0, alt));
                        first = true;
                    }
                }
            });
            // (the drag is followed wherever it goes, and its end comes here)
            if first {
                SetCapture(hwnd);
            }
            0
        }
        WM_MOUSEMOVE => {
            with(&|s| {
                let (x, y) = at(s);
                if let Some(p) = s.press.as_mut() {
                    p.moved(x, y);
                }
            });
            0
        }
        WM_LBUTTONUP => {
            let mut ended = false;
            CATCH.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(s) = g.as_mut() {
                        let (x, y) = at(s);
                        if let Some(p) = s.press.as_mut().filter(|p| p.held) {
                            p.up(x, y);
                            ended = true;
                        }
                    }
                }
            });
            if ended {
                ReleaseCapture();
            }
            0
        }
        // Another window took the mouse in the middle of the drag: its end never comes, and
        // nothing is carried over. (The overlay taking it over comes after the press was
        // handed on, and finds none here.)
        WM_CAPTURECHANGED if lp as HWND != hwnd => {
            with(&|s| {
                if s.press.map(|p| p.held).unwrap_or(false) {
                    s.press = None;
                }
            });
            0
        }
        // The other buttons and the wheel do nothing, and reach nothing underneath.
        WM_MOUSEFIRST..=WM_MOUSELAST => 0,
        WM_KEYDOWN if wp as u16 == VK_ESCAPE => {
            close(hwnd);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_left_out_of_captures_only_where_windows_can_do_that() {
        // Windows 10 2004 and later, and every Windows 11
        assert!(leaves_out_of_captures(19041) && leaves_out_of_captures(19045) && leaves_out_of_captures(22000) && leaves_out_of_captures(26100));
        // before it the same request would blacken the window in the picture
        assert!(!leaves_out_of_captures(18363) && !leaves_out_of_captures(17763) && !leaves_out_of_captures(0));
        // and this PC tells its build
        assert!(windows_build() > 0);
    }
}
