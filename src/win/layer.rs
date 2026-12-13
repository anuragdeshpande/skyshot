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

// ---- A window that comes onto a screen of another scale (WM_DPICHANGED) ----
//
// Every window is drawn for the scale of the screen it opened on. Dragged onto a screen with
// another scaling (or the scaling changed under it), Windows says so; the window is then laid
// out, drawn and placed anew at that scale, as large to the eye as it was.

use windows_sys::Win32::Foundation::{LPARAM, WPARAM};

/// What Windows sends a window that came onto a screen of another scale.
pub const WM_DPICHANGED: u32 = 0x02E0;
/// A WM_DPICHANGED that came while the window was busy, asked again for later (`dpi_later`; it
/// cannot be posted itself). Its wParam is the same, its lParam 0: no place suggested.
pub const WM_DPI_LATER: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 0x2E0;

/// The scale a WM_DPICHANGED brings (its wParam: the new dots per inch; 96 is 100 %).
pub fn dpi_scale(wp: WPARAM) -> f32 {
    dpi_of(wp) as f32 / 96.0
}

fn dpi_of(wp: WPARAM) -> u32 {
    ((wp & 0xffff) as u32).clamp(48, 960)
}

/// Whether two scales are the same (as dots per inch).
pub fn same_scale(a: f32, b: f32) -> bool {
    (a * 96.0).round() == (b * 96.0).round()
}

/// The dots per inch of a screen (96 is 100 %).
pub fn monitor_dpi(hm: HMONITOR) -> u32 {
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};
    unsafe {
        let (mut dx, mut dy) = (96u32, 96u32);
        if !hm.is_null() && GetDpiForMonitor(hm, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) == 0 {
            dx
        } else {
            GetDpiForSystem()
        }
    }
}

/// Where the top left corner of a window of w x h pixels goes when its scale changed: centred
/// on `sug`, the rectangle Windows suggests (a window being dragged stays under the pointer so;
/// its own size may differ from that by a pixel); with none, centred where it was (`old`).
///
/// At the seam of two screens a window that grows can fall back with most of it onto the
/// screen it came from, change scale there again, and so on, back and forth. `stays` says
/// whether a rectangle stands mostly on a screen of the new scale; a place that does not is
/// not taken, and the window is centred where it was instead: its middle is on that screen.
pub fn dpi_place(sug: Option<RECT>, old: RECT, w: i32, h: i32, stays: impl Fn(&RECT) -> bool) -> (i32, i32) {
    let centred = |r: &RECT| ((r.left + r.right - w).div_euclid(2), (r.top + r.bottom - h).div_euclid(2));
    if let Some(s) = sug {
        let (x, y) = centred(&s);
        if stays(&RECT { left: x, top: y, right: x + w, bottom: y + h }) {
            return (x, y);
        }
    }
    centred(&old)
}

/// A window held by the pointer at `at`, `hold` pixels from its corner, made `k` times as large:
/// where its corner goes so that the same point of it stays under the pointer, and where it is
/// held from then.
pub fn held(at: (i32, i32), hold: (i32, i32), k: f32) -> ((i32, i32), (i32, i32)) {
    let h = ((hold.0 as f32 * k).round() as i32, (hold.1 as f32 * k).round() as i32);
    ((at.0 - h.0, at.1 - h.1), h)
}

/// Whether most of a rectangle stands on a screen of `dpi`.
pub fn on_dpi(r: &RECT, dpi: u32) -> bool {
    unsafe { monitor_dpi(MonitorFromRect(r, MONITOR_DEFAULTTONEAREST)) == dpi }
}

/// What a window that had WM_DPICHANGED or WM_DPI_LATER (`wp`, `lp`) needs, when its scale
/// `now` changed: the new scale, a surface of its size there (`size`) and where it goes
/// (`dpi_place`). None when the scale is the same or no surface could be made: the window then
/// stays as it is.
pub fn rescaled(hwnd: HWND, wp: WPARAM, lp: LPARAM, now: f32, size: impl Fn(f32) -> (i32, i32)) -> Option<(f32, Layer, i32, i32)> {
    let s = dpi_scale(wp);
    if same_scale(s, now) {
        return None;
    }
    let (w, h) = size(s);
    let layer = Layer::new(w, h)?;
    unsafe {
        let mut old: RECT = std::mem::zeroed();
        windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut old);
        let sug = if lp == 0 { None } else { Some(*(lp as *const RECT)) };
        let dpi = dpi_of(wp);
        let (x, y) = dpi_place(sug, old, w, h, |r| on_dpi(r, dpi));
        Some((s, layer, x, y))
    }
}

/// A WM_DPICHANGED that came while the window was busy (it moved itself, and Windows told it at
/// once): asked again (WM_DPI_LATER) for when the window is free. Only once: a WM_DPI_LATER
/// that finds the window busy again is not passed on.
pub fn dpi_later(hwnd: HWND, msg: u32, wp: WPARAM) {
    if msg == WM_DPICHANGED {
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(hwnd, WM_DPI_LATER, wp, 0);
        }
    }
}

/// The place Windows suggests with a WM_DPICHANGED (none with a WM_DPI_LATER).
pub fn suggested(msg: u32, lp: LPARAM) -> Option<RECT> {
    (msg == WM_DPICHANGED && lp != 0).then(|| unsafe { *(lp as *const RECT) })
}

/// The scale a WM_DPICHANGED brings; for a WM_DPI_LATER, the one Windows gives the window by
/// the time it comes (it may have moved on meanwhile).
pub fn scale_of(hwnd: HWND, msg: u32, wp: WPARAM) -> f32 {
    if msg == WM_DPICHANGED { dpi_scale(wp) } else { window_scale(hwnd) }
}

/// Where a window that changed scale to `dpi` goes, w x h pixels there, from where it stood
/// (`old`). Held by the pointer (`hold`: how far from its corner, and how many times as large
/// it becomes), the same point of it stays under the pointer, and it is held from the second
/// place returned; but not while most of it would then stand on a screen of another scale
/// (None: tried again as it moves on, and where it is let go). Otherwise `dpi_place`.
pub fn rescale_place(old: RECT, sug: Option<RECT>, w: i32, h: i32, dpi: u32, hold: Option<((i32, i32), f32)>) -> Option<((i32, i32), Option<(i32, i32)>)> {
    match hold {
        Some((hold, k)) => {
            let mut at = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) };
            let ((x, y), hold) = held((at.x, at.y), hold, k);
            on_dpi(&RECT { left: x, top: y, right: x + w, bottom: y + h }, dpi).then_some(((x, y), Some(hold)))
        }
        None => Some((dpi_place(sug, old, w, h, |r| on_dpi(r, dpi)), None)),
    }
}

/// The scale Windows gives a window now (its screen's).
pub fn window_scale(hwnd: HWND) -> f32 {
    let dpi = unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

/// The blurred screen behind (x, y, w, h), for the glass of a window that has moved there:
/// taken again with the window itself left out of the picture. None where Windows cannot leave
/// it out (the glass then keeps the picture it had, stretched to its new size). In the tests a
/// made-up picture stands in for the screen.
pub fn glass_behind(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) -> Option<tiny_skia::Pixmap> {
    if w <= 0 || h <= 0 {
        return None;
    }
    #[cfg(test)]
    {
        let _ = (hwnd, x, y);
        let px: Vec<u8> = (0..w * h).flat_map(|i| [(i % w * 255 / w) as u8, (i / w * 255 / h) as u8, 90, 255]).collect();
        crate::glass::backdrop(&px, w as usize, h as usize, 0, 0, w, h)
    }
    #[cfg(not(test))]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowDisplayAffinity, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
        if hwnd.is_null() || !super::menucap::leaves_out_of_captures(super::menucap::windows_build()) {
            return None;
        }
        let mut had = 0u32;
        GetWindowDisplayAffinity(hwnd, &mut had);
        if had != WDA_EXCLUDEFROMCAPTURE {
            if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) == 0 {
                return None;
            }
            // (the screen is put together once more without it before it is taken)
            windows_sys::Win32::Graphics::Dwm::DwmFlush();
        }
        let shot = super::capture::capture_rect(x, y, w, h, false);
        if had != WDA_EXCLUDEFROMCAPTURE {
            SetWindowDisplayAffinity(hwnd, had);
        }
        shot.and_then(|s| crate::glass::backdrop(&s.px, s.w as usize, s.h as usize, 0, 0, w, h))
    }
}

#[cfg(test)]
mod dpi_tests {
    use super::*;

    fn r(l: i32, t: i32, rr: i32, b: i32) -> RECT {
        RECT { left: l, top: t, right: rr, bottom: b }
    }

    #[test]
    fn the_scale_comes_from_the_dots_per_inch() {
        assert_eq!(dpi_scale(96), 1.0);
        assert_eq!(dpi_scale(144 | (144 << 16)), 1.5);
        assert_eq!(dpi_scale(192 | (192 << 16)), 2.0);
        // (nothing absurd from a made-up message)
        assert_eq!(dpi_scale(0), 0.5);
        assert!(same_scale(1.25, 120.0 / 96.0) && !same_scale(1.25, 1.5));
    }

    #[test]
    fn a_window_goes_where_windows_suggests_at_its_own_size() {
        // (Windows worked the suggestion out as 801 x 601; the window is 800 x 600: centred on it)
        let (x, y) = dpi_place(Some(r(1000, 100, 1801, 701)), r(900, 120, 1300, 420), 800, 600, |_| true);
        assert_eq!((x, y), (1000, 100));
        // (none suggested: centred where it was)
        assert_eq!(dpi_place(None, r(900, 120, 1300, 420), 800, 600, |_| true), (700, -30));
        // (left of the main screen, in numbers below zero, all the same)
        assert_eq!(dpi_place(None, r(-1300, -420, -900, -120), 800, 600, |_| true), (-1500, -570));
    }

    /// The seam: screen A (100 %) from 0 to 1000, screen B (200 %) from 1000 on. A window of
    /// 400 pixels held near its right edge comes onto B with most of itself; at 200 % it is
    /// 800 pixels about the pointer, and most of it would lie on A again, which would make it
    /// small again, and so on. It is centred where it was instead, and stays on B.
    #[test]
    fn a_window_at_the_seam_of_two_screens_does_not_go_back_and_forth() {
        let on_b = |r: &RECT| {
            let on_a = (r.right.min(1000) - r.left.min(1000)).max(0);
            let on_b = (r.right.max(1000) - r.left.max(1000)).max(0);
            on_b > on_a
        };
        let old = r(810, 0, 1210, 300);
        assert!(on_b(&old));
        // (Windows keeps the pointer at 1170, nine tenths along: 800 wide, from 450)
        let sug = r(450, -150, 1250, 450);
        let (x, y) = dpi_place(Some(sug), old, 800, 600, on_b);
        assert_eq!((x, y), (610, -150));
        assert!(on_b(&r(x, y, x + 800, y + 600)), "the window falls back onto the other screen");
        // (where the suggestion stays on B, it is taken)
        let (x, _) = dpi_place(Some(r(900, -150, 1700, 450)), old, 800, 600, on_b);
        assert_eq!(x, 900);
        // (and the way back: 800 on B made 400 on A, centred where it was, stays on A)
        let on_a = |r: &RECT| !on_b(r);
        let old = r(400, 0, 1200, 600);
        assert!(on_a(&old));
        let (x, _) = dpi_place(Some(r(1100, 0, 1500, 300)), old, 400, 300, on_a);
        assert!(on_a(&r(x, 0, x + 400, 300)));
    }

    #[test]
    fn a_window_held_by_the_pointer_stays_held_at_the_same_point() {
        // held 30 x 20 from its corner, twice as large: 60 x 40, the corner moves so
        assert_eq!(held((500, 400), (30, 20), 2.0), ((440, 360), (60, 40)));
        assert_eq!(held((500, 400), (60, 40), 0.5), ((470, 380), (30, 20)));
    }

    /// A WM_DPICHANGED for a window whose scale is the same changes nothing; one for another
    /// scale gives a surface of the window's size there, where the suggestion says.
    #[test]
    fn a_window_gets_a_surface_of_its_size_at_the_new_scale() {
        let size = |s: f32| ((400.0 * s).round() as i32, (300.0 * s).round() as i32);
        let sug = r(100, 100, 900, 700);
        assert!(rescaled(null_mut(), 192, &sug as *const RECT as LPARAM, 2.0, size).is_none());
        let (s, layer, x, y) = rescaled(null_mut(), 120, 0, 2.0, size).expect("a surface");
        assert_eq!((s, layer.w, layer.h), (1.25, 500, 375));
        // (no window and no suggestion: centred on nothing)
        assert_eq!((x, y), (-250, -188));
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
