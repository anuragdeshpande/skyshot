//! The small see-through windows a countdown is shown in while the screen is live (ui/count.rs),
//! and the thin ones along the edges of an area: above everything, never taking the keyboard,
//! and left out of what is captured or recorded, where the system can (`left_out`). Where it
//! cannot, nothing of them is ever in a picture all the same: the countdown's windows are
//! hidden before the area is taken at zero, and a recording that follows a countdown begins
//! only once they are off the screen (win/rec.rs).

use crate::glass::Layer;
use crate::wide;
use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Whether a countdown's window was ever not left out of what is captured (`left_out`): then a
/// recording that follows a countdown waits for the screen to be drawn without it first.
static SEEN: AtomicBool = AtomicBool::new(false);

/// Whether every countdown window so far was left out of what is captured.
pub fn all_left_out() -> bool {
    !SEEN.load(Ordering::SeqCst)
}

#[cfg(test)]
thread_local! {
    /// For the tests: the system refuses to leave windows out of captures (on this thread).
    pub static REFUSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Asks for the window to be left out of what is captured, and reads back whether it is. Before
/// Windows 10 2004 it cannot be (asking blackens the window in the picture instead: there, and
/// wherever the answer is no, the request is taken back, so that the window shows as it is).
pub fn left_out(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        #[cfg(test)]
        if REFUSE.with(|r| r.get()) {
            SetWindowDisplayAffinity(hwnd, WDA_NONE);
            return false;
        }
        let mut has = 0u32;
        let ok = super::menucap::leaves_out_of_captures(super::menucap::windows_build())
            && SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) != 0
            && GetWindowDisplayAffinity(hwnd, &mut has) != 0
            && has == WDA_EXCLUDEFROMCAPTURE;
        if !ok {
            SetWindowDisplayAffinity(hwnd, WDA_NONE);
        }
        ok
    }
}

/// One such window with its picture.
pub struct Pane {
    pub hwnd: HWND,
    layer: Option<Layer>,
    /// The mouse goes through it.
    through: bool,
    shown: bool,
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return 3, // MA_NOACTIVATE
        WM_LBUTTONUP => {
            // (a click on the countdown cancels it: the overlay knows where it is)
            let mut pt: POINT = zeroed();
            GetCursorPos(&mut pt);
            super::overlay::count_clicked(pt.x, pt.y);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

impl Pane {
    /// A window that is not shown yet. `through`: the mouse never means it.
    pub fn new(through: bool) -> Pane {
        unsafe {
            let hinst = GetModuleHandleW(null_mut());
            let class = wide("SkyshotCount");
            static REG: Once = Once::new();
            REG.call_once(|| {
                let mut wc: WNDCLASSW = zeroed();
                wc.lpfnWndProc = Some(wndproc);
                wc.hInstance = hinst;
                wc.lpszClassName = class.as_ptr();
                wc.hCursor = LoadCursorW(null_mut(), IDC_HAND);
                RegisterClassW(&wc);
            });
            let ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | if through { WS_EX_TRANSPARENT } else { 0 };
            let hwnd = CreateWindowExW(ex, class.as_ptr(), std::ptr::null(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), hinst, null_mut());
            // (the answer is looked at: where the window is in captures, it is hidden before
            // anything is taken, see the module's note)
            let out = left_out(hwnd);
            if !hwnd.is_null() && !out {
                SEEN.store(true, Ordering::SeqCst);
            }
            Pane { hwnd, layer: None, through, shown: false }
        }
    }

    /// Shows the picture `paint` draws (premultiplied BGRA, `w` by `h`) at (x, y) on the
    /// screen, `alpha` of it.
    pub fn show(&mut self, x: i32, y: i32, w: i32, h: i32, alpha: u8, paint: impl FnOnce(&mut [u8])) {
        if self.hwnd.is_null() || w <= 0 || h <= 0 {
            self.hide();
            return;
        }
        if self.layer.as_ref().map(|l| l.w != w || l.h != h).unwrap_or(true) {
            self.layer = Layer::new(w, h);
        }
        let Some(layer) = self.layer.as_mut() else { return };
        paint(layer.bytes());
        layer.present(self.hwnd, x, y, alpha);
        if !self.shown {
            self.shown = true;
            unsafe {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }

    pub fn hide(&mut self) {
        if self.shown && !self.hwnd.is_null() {
            self.shown = false;
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    /// Whether the mouse goes through it from now on.
    pub fn pass(&mut self, through: bool) {
        if self.through == through || self.hwnd.is_null() {
            return;
        }
        self.through = through;
        unsafe {
            let ex = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
            let ex = if through { ex | WS_EX_TRANSPARENT } else { ex & !WS_EX_TRANSPARENT };
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, ex as i32);
        }
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        if !self.hwnd.is_null() {
            unsafe {
                DestroyWindow(self.hwnd);
            }
        }
    }
}

thread_local! {
    /// What Big bang lets go of after a delayed capture, while it shows: its window, what it
    /// draws, and when it began.
    static RELEASE: std::cell::RefCell<Option<(Pane, crate::ui::overlay::count::Release, std::time::Instant)>> = const { std::cell::RefCell::new(None) };
}

/// Plays Big bang's release where the core stood (ui/count.rs `Release`): the overlay and the
/// countdown's own windows are gone by now, so it has a small window of its own, which the
/// mouse goes through, for less than half a second.
pub fn release(rel: crate::ui::overlay::count::Release) {
    RELEASE.with(|r| *r.borrow_mut() = Some((Pane::new(true), rel, crate::ui::anim::now())));
    if release_frame() {
        unsafe {
            SetTimer(null_mut(), 0, 8, Some(release_tick));
        }
    }
}

unsafe extern "system" fn release_tick(_: HWND, _: u32, id: usize, _: u32) {
    if !release_frame() {
        KillTimer(null_mut(), id);
    }
}

/// One frame of it; false once it is over (its window is gone then).
fn release_frame() -> bool {
    RELEASE.with(|r| {
        let Ok(mut g) = r.try_borrow_mut() else { return true };
        let Some((pane, rel, began)) = g.as_mut() else { return false };
        let t = crate::ui::anim::since(*began).as_secs_f32() * 1000.0;
        if t >= crate::ui::overlay::count::RELEASE_MS {
            *g = None;
            return false;
        }
        let half = rel.half();
        pane.show(rel.x - half, rel.y - half, 2 * half, 2 * half, 255, |buf| rel.paint(buf, t));
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A countdown's window asks to be left out of captures and looks at the answer: where the
    /// system refuses, the window says so, is not blackened in pictures (the request is taken
    /// back) and a recording after a countdown knows to wait for the screen without it.
    #[test]
    fn a_countdown_window_knows_whether_it_is_left_out_of_captures() {
        let can = super::super::menucap::leaves_out_of_captures(super::super::menucap::windows_build());
        let pane = Pane::new(true);
        assert!(!pane.hwnd.is_null());
        let mut has = 0u32;
        unsafe { GetWindowDisplayAffinity(pane.hwnd, &mut has) };
        assert_eq!(has == WDA_EXCLUDEFROMCAPTURE, can);
        assert_eq!(left_out(pane.hwnd), can);
        drop(pane);
        REFUSE.with(|r| r.set(true));
        let pane = Pane::new(true);
        assert!(!left_out(pane.hwnd));
        REFUSE.with(|r| r.set(false));
        let mut has = 1u32;
        unsafe { GetWindowDisplayAffinity(pane.hwnd, &mut has) };
        assert_eq!(has, WDA_NONE, "a refused request is taken back");
        assert!(!all_left_out());
    }
}
