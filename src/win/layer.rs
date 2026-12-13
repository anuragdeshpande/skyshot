//! The surface a see-through window shows on Windows.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, UpdateLayeredWindowIndirect, ULW_ALPHA, UPDATELAYEREDWINDOWINFO};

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
    /// `present`, for a window shown at this place, this size and this alpha before, of which
    /// only the part `dirty` (left, top, right, bottom, in the surface's pixels) changed since:
    /// only that part is handed to the screen (all of a window at 200 % is 8 megabytes a frame,
    /// for a knob that moved). Where the system will not take it so, all of it is shown.
    pub fn present_dirty(&self, hwnd: HWND, x: i32, y: i32, alpha: u8, dirty: [i32; 4]) {
        let r = RECT { left: dirty[0].clamp(0, self.w), top: dirty[1].clamp(0, self.h), right: dirty[2].clamp(0, self.w), bottom: dirty[3].clamp(0, self.h) };
        if r.right <= r.left || r.bottom <= r.top {
            return;
        }
        unsafe {
            GdiFlush();
            let dst = POINT { x, y };
            let size = SIZE { cx: self.w, cy: self.h };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: 1 };
            let info = UPDATELAYEREDWINDOWINFO { cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32, hdcDst: null_mut(), pptDst: &dst, psize: &size, hdcSrc: self.dc, pptSrc: &src, crKey: 0, pblend: &blend, dwFlags: ULW_ALPHA, prcDirty: &r };
            if UpdateLayeredWindowIndirect(hwnd, &info) == 0 {
                UpdateLayeredWindow(hwnd, null_mut(), &dst, &size, self.dc, &src, 0, &blend, ULW_ALPHA);
            }
        }
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// How long handing a window of the Settings window's size at 200 % to the screen takes,
    /// all of it and a strip of it (`cargo test --release present_time -- --ignored --nocapture`).
    /// The window is never shown, and stands far off any screen.
    #[test]
    #[ignore]
    fn present_time() {
        unsafe {
            let class = crate::wide("STATIC");
            let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW, class.as_ptr(), class.as_ptr(), WS_POPUP, -32000, -32000, 1496, 1360, null_mut(), null_mut(), null_mut(), null_mut());
            assert!(!hwnd.is_null());
            let mut l = Layer::new(1496, 1360).unwrap();
            for (i, b) in l.bytes().iter_mut().enumerate() {
                *b = if i % 4 == 3 { 255 } else { (i % 199) as u8 };
            }
            l.present(hwnd, -32000, -32000, 255);
            let n = 60;
            let t = std::time::Instant::now();
            for _ in 0..n {
                l.present(hwnd, -32000, -32000, 255);
            }
            let all = t.elapsed().as_secs_f64() * 1e3 / n as f64;
            let t = std::time::Instant::now();
            for k in 0..n {
                l.present_dirty(hwnd, -32000, -32000, 255, [0, 400 + k, 1496, 480 + k]);
            }
            let part = t.elapsed().as_secs_f64() * 1e3 / n as f64;
            eprintln!("all of it {all:.2} ms, a strip of 80 rows {part:.2} ms");
            DestroyWindow(hwnd);
        }
    }

    /// A part that is nothing is not handed over, and one that reaches past the surface is cut
    /// to it (no window is needed for either: a part of nothing returns before it).
    #[test]
    fn a_part_of_nothing_is_not_shown() {
        let l = Layer::new(10, 10).unwrap();
        l.present_dirty(null_mut(), 0, 0, 255, [5, 5, 5, 9]);
        l.present_dirty(null_mut(), 0, 0, 255, [20, 20, 30, 30]);
    }
}
