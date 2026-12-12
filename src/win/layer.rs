//! The surface a see-through window shows on Windows.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{HWND, POINT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

/// A premultiplied BGRA surface for a layered (per-pixel alpha) window.
pub struct Layer {
    dc: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pub w: i32,
    pub h: i32,
}

impl Layer {
    pub fn new(w: i32, h: i32) -> Option<Layer> {
        // (its bytes are counted in 32 bits below: more than that is refused, not wrapped)
        if w <= 0 || h <= 0 || (w as i64) * (h as i64) * 4 > i32::MAX as i64 {
            return None;
        }
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut bi: BITMAPINFO = zeroed();
            bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let mut bits: *mut c_void = null_mut();
            let dib = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if dib.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, dib);
            Some(Layer { dc, dib, old, bits: bits as *mut u8, w, h })
        }
    }

    pub fn bytes(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize) }
    }

    /// Shows the surface as the window's content, with the window at (x, y) on the screen.
    /// `alpha` fades the whole surface (255 = as drawn).
    pub fn present(&self, hwnd: HWND, x: i32, y: i32, alpha: u8) {
        self.present_part(hwnd, x, y, self.w, self.h, alpha)
    }

    /// The same with the window only as large as the surface's top left w x h pixels (a
    /// window that changes its size every frame keeps one surface, as large as it ever gets).
    pub fn present_part(&self, hwnd: HWND, x: i32, y: i32, w: i32, h: i32, alpha: u8) {
        unsafe {
            GdiFlush();
            let dst = POINT { x, y };
            let size = SIZE { cx: w.clamp(1, self.w), cy: h.clamp(1, self.h) };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: 1 };
            UpdateLayeredWindow(hwnd, null_mut(), &dst, &size, self.dc, &src, 0, &blend, ULW_ALPHA);
        }
    }
}

impl Layer {
    /// Shows `w` columns of the surface, from column `from`, as the whole of the window, with
    /// the window at (x, y): a picture that slides out from under an edge is shown so, a little
    /// more of it each frame, without being drawn again.
    pub fn present_slice(&self, hwnd: HWND, x: i32, y: i32, from: i32, w: i32, alpha: u8) {
        unsafe {
            GdiFlush();
            let dst = POINT { x, y };
            let size = SIZE { cx: w.clamp(1, self.w), cy: self.h };
            let src = POINT { x: from.clamp(0, self.w - 1), y: 0 };
            let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: 1 };
            UpdateLayeredWindow(hwnd, null_mut(), &dst, &size, self.dc, &src, 0, &blend, ULW_ALPHA);
        }
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.dib);
            DeleteDC(self.dc);
        }
    }
}
