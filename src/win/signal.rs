//! The sign that something was done (ui/signal.rs: a pulse, a chip with a word, the quiet
//! click) on Windows: when it may show, how it goes before the screen is taken, the small
//! chip near the corner that says text came from another computer of the group, and the chip
//! by the pointer that says Copy text copied the words (`chip_at`).
//!
//! It is never in a screenshot or a recording: none is shown while a capture or a recording
//! is under way (`may_show`), every one still showing goes before the screen is taken
//! (`hush`), and the chip's own window is kept out of captures (where Windows will not keep
//! it out, it is not shown at all).

use crate::glass::Layer;
use crate::ui::signal::{self, CHIP_H};
use crate::wide;
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::Once;
use std::time::Instant;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Whether a sign may show now: not while the capture overlay is open, a recording or a
/// scrolling capture runs (it would be in the picture).
pub fn may_show() -> bool {
    !(super::rec::active() || super::scroll::active() || super::overlay::is_open())
}

/// (main thread, before the screen is taken) Every sign that still shows goes at once, and the
/// screen is put together without it.
pub fn hush() {
    let mut any = super::history::hush();
    any |= super::pin::hush();
    any |= close_chip();
    // (a note is kept out of captures by Windows; where it is not, it goes too)
    any |= super::toast::hush();
    if any {
        unsafe {
            windows_sys::Win32::Graphics::Dwm::DwmFlush();
            windows_sys::Win32::Graphics::Dwm::DwmFlush();
        }
    }
}

/// The chip near the corner: its window, its picture, where it stands, what it says, and
/// since when.
struct ChipWin {
    hwnd: HWND,
    layer: Layer,
    pos: (i32, i32),
    /// The chip's middle in the window, in pixels.
    mid: (f32, f32),
    word: String,
    /// How long it stays, in seconds (`signal::CHIP_S`, or `NOTICE_S` near the corner).
    total: f32,
    s: f32,
    at: Instant,
}

thread_local! {
    static CHIP: RefCell<Option<ChipWin>> = const { RefCell::new(None) };
}

/// Shows a chip with `word` ("Text from MacBook Pro") near the bottom right corner of the
/// screen the pointer is on, where the capture's card stands; it shows and fades by itself
/// (`signal::CHIP_S`). Nothing when a sign may not show, or Windows will not keep its window
/// out of captures.
pub fn chip_near_corner(word: &str) {
    close_chip();
    if !may_show() {
        return;
    }
    unsafe {
        let mut at: POINT = zeroed();
        GetCursorPos(&mut at);
        let s = crate::scale_at(at.x, at.y);
        let wa = work_area(at);
        let (cw, _) = signal::chip_size(word, s);
        let edge = crate::ui::thumb::EDGE * s;
        let (cx, cy) = (wa.right as f32 - edge - cw * s / 2.0, wa.bottom as f32 - edge - CHIP_H * s / 2.0);
        show_chip(word, cx, cy, s, signal::NOTICE_S);
    }
}

/// Shows a chip with `word` ("Copied") for something done at (x, y) on the screen, in
/// pixels: just above that point (`signal::chip_above`), on its screen. As the chip near the
/// corner, it shows and fades by itself, takes no clicks and is never in a capture.
pub fn chip_at(word: &str, x: i32, y: i32) {
    close_chip();
    if !may_show() {
        return;
    }
    let s = crate::scale_at(x, y);
    let wa = work_area(POINT { x, y });
    let area = [wa.left as f32, wa.top as f32, (wa.right - wa.left) as f32, (wa.bottom - wa.top) as f32];
    let (cx, cy) = signal::chip_by(word, x as f32, y as f32, area, s);
    show_chip(word, cx, cy, s, signal::CHIP_S);
}

/// The work area (the screen without the taskbar) of the screen a point is on.
fn work_area(at: POINT) -> RECT {
    unsafe {
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut mi);
        mi.rcWork
    }
}

/// The chip's window, its middle at (cx, cy) on the screen in pixels, at scale `s`.
fn show_chip(word: &str, cx: f32, cy: f32, s: f32, total: f32) {
    unsafe {
        let [bx, by, bw, bh] = signal::chip_bounds(word, cx, cy, s);
        let (x, y, w, h) = (bx.floor() as i32, by.floor() as i32, bw.ceil() as i32 + 2, bh.ceil() as i32 + 2);
        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotSignal");
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
        });
        // (it takes no clicks: they go through it to whatever lies under it)
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, class.as_ptr(), null_mut(), WS_POPUP, x, y, w, h, null_mut(), null_mut(), hinst, null_mut());
        if hwnd.is_null() {
            return;
        }
        if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) == 0 {
            DestroyWindow(hwnd);
            return;
        }
        let Some(layer) = Layer::new(w, h) else {
            DestroyWindow(hwnd);
            return;
        };
        let mut c = ChipWin { hwnd, layer, pos: (x, y), mid: (cx - x as f32, cy - y as f32), word: word.to_string(), total, s, at: crate::ui::anim::now() };
        c.frame();
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(hwnd, 1, 15, None);
        CHIP.with(|g| *g.borrow_mut() = Some(c));
    }
}

impl ChipWin {
    /// Draws the chip as it is now and shows it; false once it is over.
    fn frame(&mut self) -> bool {
        let t = signal::stretched(crate::ui::anim::since(self.at).as_secs_f32(), self.total);
        let (lw, lh) = (self.layer.w, self.layer.h);
        let buf = self.layer.bytes();
        buf.fill(0);
        signal::draw_chip(buf, lw, lh, self.mid.0, self.mid.1, &self.word, self.s, t);
        self.layer.present(self.hwnd, self.pos.0, self.pos.1, 255);
        signal::busy(t)
    }
}

/// Takes the chip away; true when there was one.
fn close_chip() -> bool {
    let Some(c) = CHIP.with(|g| g.try_borrow_mut().ok().and_then(|mut g| g.take())) else { return false };
    unsafe {
        KillTimer(c.hwnd, 1);
        DestroyWindow(c.hwnd);
    }
    true
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => 3, // MA_NOACTIVATE
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_TIMER => {
            let over = CHIP.with(|g| {
                let Ok(mut g) = g.try_borrow_mut() else { return false };
                match g.as_mut().filter(|c| c.hwnd == hwnd) {
                    Some(c) => !c.frame(),
                    None => false,
                }
            });
            if over {
                close_chip();
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// What the chip says for text that came from another computer.
pub fn text_from(name: &str) -> String {
    if name.trim().is_empty() {
        "Text from another computer".to_string()
    } else {
        format!("Text from {}", name.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_chip_says_where_the_text_came_from() {
        assert_eq!(text_from("MacBook Pro"), "Text from MacBook Pro");
        assert_eq!(text_from(""), "Text from another computer");
        // (nothing to take away when there is none)
        assert!(!close_chip());
    }
}
