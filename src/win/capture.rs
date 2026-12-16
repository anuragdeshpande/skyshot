//! Screen capture into a plain pixel buffer.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub use crate::output::Shot;

/// Draws the mouse pointer into `dc`, whose origin is (ox, oy) on the screen.
pub unsafe fn draw_cursor(dc: HDC, ox: i32, oy: i32) {
    let mut ci: CURSORINFO = zeroed();
    ci.cbSize = size_of::<CURSORINFO>() as u32;
    if GetCursorInfo(&mut ci) == 0 || ci.flags & CURSOR_SHOWING == 0 {
        return;
    }
    let mut ii: ICONINFO = zeroed();
    if GetIconInfo(ci.hCursor, &mut ii) == 0 {
        return;
    }
    DrawIconEx(
        dc,
        ci.ptScreenPos.x - ox - ii.xHotspot as i32,
        ci.ptScreenPos.y - oy - ii.yHotspot as i32,
        ci.hCursor,
        0,
        0,
        0,
        null_mut(),
        DI_NORMAL,
    );
    if !ii.hbmMask.is_null() {
        DeleteObject(ii.hbmMask);
    }
    if !ii.hbmColor.is_null() {
        DeleteObject(ii.hbmColor);
    }
}

/// A still picture of the screen is taken with `take`: a corner card that Windows would not keep
/// out of captures steps aside first (thumb.rs `step_aside`) and comes back after, however
/// `take` ends. Every still goes through here (`capture`): the overlay, Capture again, a window,
/// the whole screen to a file; so that a card is in none of them (the audit's C05: the quick
/// ones took the screen with the card on it).
pub fn still<T>(take: impl FnOnce() -> T) -> T {
    struct Back(bool);
    impl Drop for Back {
        fn drop(&mut self) {
            if self.0 {
                super::thumb::step_back();
            }
        }
    }
    let _back = Back(super::thumb::step_aside());
    take()
}

/// Every monitor in one picture. (In test mode `SKYSHOT_SELFTEST_SCREEN=file.png`, a made-up
/// picture, stands in for the screen: for pictures of the overlay that are published.)
pub fn capture(with_cursor: bool) -> Option<Shot> {
    // (the sign of something just done is never in the picture: ui/signal.rs)
    super::signal::hush();
    still(|| screen(with_cursor))
}

fn screen(with_cursor: bool) -> Option<Shot> {
    // (a made-up screen asked for but not readable, a wrong path or a broken file: nothing at
    // all, never the real screen in its place)
    if let Some(f) = crate::test_env("SKYSHOT_SELFTEST_SCREEN") {
        crate::glass::wake_helpers();
        let img = std::fs::read(f).ok().and_then(|d| crate::output::decode_png(&d))?;
        let (x, y) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN)) };
        return Some(Shot { x, y, w: img.w as i32, h: img.h as i32, px: img.px });
    }
    unsafe {
        capture_rect(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
            with_cursor,
        )
    }
}

pub fn capture_rect(x: i32, y: i32, w: i32, h: i32, with_cursor: bool) -> Option<Shot> {
    if w <= 0 || h <= 0 {
        return None;
    }
    // (a window is about to be drawn over what is taken: the helpers that draw its rows start
    // meanwhile, should they have ended at rest)
    crate::glass::wake_helpers();
    // (a window still on its way out is never in it: not in a screenshot, nor in the glass
    // of the window that opens as it goes)
    // (nor the control of a page put together, fading as its card comes: scroll.rs)
    // (on another thread, a Whole page's, the windows going are not this thread's to hush:
    // Windows leaves each out of captures, and the screen is put together once more in case
    // one only just started to go: fade.rs)
    if super::fade::hush() | super::scroll::hush_tail() | super::fade::elsewhere() {
        unsafe {
            windows_sys::Win32::Graphics::Dwm::DwmFlush();
            windows_sys::Win32::Graphics::Dwm::DwmFlush();
        }
    }
    unsafe {
        let screen = GetDC(null_mut());
        let mem = CreateCompatibleDC(screen);
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = null_mut();
        let dib = CreateDIBSection(mem, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if dib.is_null() || bits.is_null() {
            DeleteDC(mem);
            ReleaseDC(null_mut(), screen);
            return None;
        }
        let old = SelectObject(mem, dib);
        // (the screen may be gone for a moment: a display changing, a locked session. Then
        // there is no picture, not a black one)
        let got = BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT) != 0;
        if got && with_cursor {
            draw_cursor(mem, x, y);
        }
        GdiFlush();
        let n = w as usize * h as usize * 4;
        let px = if got { std::slice::from_raw_parts(bits as *const u8, n).to_vec() } else { Vec::new() };

        SelectObject(mem, old);
        DeleteObject(dib);
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);
        if !got {
            return None;
        }
        Some(Shot { x, y, w, h, px })
    }
}
