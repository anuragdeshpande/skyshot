//! The window of a short list to pick from (how it is drawn: ui/pick.rs). One at a time, at
//! the pointer; a click on a row or Enter picks, Esc or a click anywhere else closes it.

use crate::glass::{self, Layer};
use crate::ui::pick::{self, View, M, W};
use crate::{capture, wide};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::Once;
use tiny_skia::Pixmap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

struct Pick {
    hwnd: HWND,
    layer: Layer,
    bd: Option<Pixmap>,
    s: f32,
    pos: (i32, i32),
    view: View,
    /// Its arrival: it fades in and rises a little, as every window (win/fade.rs; the Mac's
    /// list does the same).
    fade: super::fade::Fade,
    /// What is done with the row picked.
    then: Option<Box<dyn FnOnce(usize)>>,
}

/// Frames while the tile under the pointer moves (`pick::animating`).
const T_FRAME: usize = 2;
const WM_MOUSELEAVE: u32 = 0x02A3;

thread_local! {
    static PICK: RefCell<Option<Pick>> = const { RefCell::new(None) };
}

impl Pick {
    fn render(&mut self) {
        let (lw, lh) = (self.layer.w, self.layer.h);
        pick::draw(self.layer.bytes(), lw, lh, self.s, &self.view, self.bd.as_ref());
        let (a, dy) = self.fade.step(self.hwnd, self.s);
        self.layer.present(self.hwnd, self.pos.0, self.pos.1 + dy, a);
        // (frames while the tile glides or fades, or a press eases back)
        unsafe {
            if pick::animating() {
                SetTimer(self.hwnd, T_FRAME, 15, None);
            } else {
                KillTimer(self.hwnd, T_FRAME);
            }
        }
    }
}

#[allow(dead_code)]
pub fn is_open() -> bool {
    PICK.with(|t| t.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// The list goes (Esc, a click elsewhere, a row picked): it fades out over 110 ms from where it
/// is, taking no clicks, as every window the user closes (win/fade.rs; at once with less
/// motion).
pub fn close() {
    if let Some(t) = PICK.with(|t| t.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        pick::closed();
        unsafe {
            KillTimer(t.hwnd, T_FRAME);
        }
        let a = t.fade.alpha_now();
        super::fade::fade_out(t.hwnd, t.layer, t.pos.0, t.pos.1, a);
    }
}

/// Shows the list at the pointer; `then` is called with the row that was picked (not at all
/// when the list is closed without a pick).
pub fn open(title: &str, rows: &[String], marks: &[bool], then: impl FnOnce(usize) + 'static) {
    close();
    unsafe {
        let mut at: POINT = zeroed();
        GetCursorPos(&mut at);
        let s = crate::scale_at(at.x, at.y);
        let view = View::new(title, rows).with_marks(marks);
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((view.height() + 2.0 * M) * s).round() as i32);
        let (pw, ph, m) = ((W * s).round() as i32, (view.height() * s).round() as i32, (M * s).round() as i32);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        // (under the pointer and to its left, kept on its screen)
        let px = (at.x - pw + (12.0 * s) as i32).clamp(wa.left, (wa.right - pw).max(wa.left));
        let py = (at.y + (10.0 * s) as i32).clamp(wa.top, (wa.bottom - ph).max(wa.top));
        let (x, y) = (px - m, py - m);
        let bd = capture::capture_rect(px, py, pw, ph, false).and_then(|shot| glass::backdrop(&shot.px, shot.w as usize, shot.h as usize, 0, 0, pw, ph));
        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotPick");
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            RegisterClassW(&wc);
        });
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW, class.as_ptr(), std::ptr::null(), WS_POPUP, x, y, ww, wh, null_mut(), null_mut(), hinst, null_mut());
        if hwnd.is_null() {
            return;
        }
        let Some(layer) = Layer::new(ww, wh) else {
            DestroyWindow(hwnd);
            return;
        };
        pick::opened();
        let mut p = Pick { hwnd, layer, bd, s, pos: (x, y), view, then: Some(Box::new(then)), fade: super::fade::Fade::new() };
        p.render();
        PICK.with(|c| *c.borrow_mut() = Some(p));
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
    }
}

/// The row is picked: the list goes, then what was asked for is done.
fn pick_row(i: usize) {
    let then = PICK.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().and_then(|p| p.then.take())));
    close();
    if let Some(f) = then {
        f(i);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (mx, my) = ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32);
    match msg {
        WM_TIMER if wp == super::fade::T_FADE || wp == T_FRAME => {
            PICK.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(p) = g.as_mut().filter(|p| p.hwnd == hwnd) {
                        p.render();
                    }
                }
            });
            return 0;
        }
        WM_MOUSEMOVE => {
            PICK.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(p) = g.as_mut().filter(|p| p.hwnd == hwnd) {
                        // (told when the pointer leaves: its tile then fades)
                        let mut t: TRACKMOUSEEVENT = zeroed();
                        t.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
                        t.dwFlags = TME_LEAVE;
                        t.hwndTrack = hwnd;
                        TrackMouseEvent(&mut t);
                        let h = p.view.row_at(mx as f32 / p.s - M, my as f32 / p.s - M);
                        if h != p.view.hover {
                            p.view.hover = h;
                            p.render();
                        }
                    }
                }
            });
            return 0;
        }
        // A row held down shows so at once; it is picked when let go, as before.
        WM_LBUTTONDOWN | WM_MOUSELEAVE => {
            PICK.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(p) = g.as_mut().filter(|p| p.hwnd == hwnd) {
                        if msg == WM_LBUTTONDOWN {
                            pick::press(p.view.row_at(mx as f32 / p.s - M, my as f32 / p.s - M));
                        } else {
                            pick::release();
                            p.view.hover = None;
                        }
                        p.render();
                    }
                }
            });
            return 0;
        }
        WM_LBUTTONUP => {
            pick::release();
            let row = PICK.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().filter(|p| p.hwnd == hwnd).and_then(|p| p.view.row_at(mx as f32 / p.s - M, my as f32 / p.s - M))));
            if let Some(i) = row {
                pick_row(i);
            }
            return 0;
        }
        WM_KEYDOWN => {
            let row = PICK.with(|c| {
                let mut g = c.try_borrow_mut().ok()?;
                let p = g.as_mut().filter(|p| p.hwnd == hwnd)?;
                match wp as u16 {
                    VK_UP | VK_DOWN => {
                        p.view.step(wp as u16 == VK_DOWN);
                        p.render();
                        None
                    }
                    VK_RETURN => p.view.hover.map(Some),
                    VK_ESCAPE => Some(None),
                    _ => None,
                }
            });
            match row {
                Some(Some(i)) => pick_row(i),
                Some(None) => close(),
                None => {}
            }
            return 0;
        }
        // (another window was clicked: the list goes)
        WM_ACTIVATE if wp & 0xffff == 0 => {
            let ours = PICK.with(|c| c.try_borrow().map(|g| g.as_ref().map(|p| p.hwnd == hwnd).unwrap_or(false)).unwrap_or(false));
            if ours {
                close();
            }
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// Renders the list to a PNG without showing it (`skyshot --selftest-pick out.png`).
pub fn selftest(out: &str) {
    let s = crate::selftest_scale();
    let mut view = View::new("Pin on", &["Office PC".to_string(), "Zoran's MacBook Pro".to_string(), "Studio".to_string()]).with_marks(&[true, false, false]);
    view.hover = Some(1);
    let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((view.height() + 2.0 * M) * s).round() as i32);
    let Some(mut layer) = Layer::new(lw, lh) else { return };
    pick::draw(layer.bytes(), lw, lh, s, &view, None);
    let behind: Vec<u8> = [0x3a, 0x34, 0x2e, 0xff].repeat((lw * lh) as usize);
    crate::selftest_save(out, &behind, layer.bytes(), lw, lh);
}
