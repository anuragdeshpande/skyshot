//! The window of Skyshot's own small notes (how one is drawn: ui/note.rs). One at a time, bottom centre of the screen the mouse is on; it fades
//! in, stays a few seconds and fades out. A click opens the folder of the file it names.

use crate::glass::{self, Layer};
use crate::ui::note::{self, H, M};
use crate::{capture, wide};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::Once;
use std::time::Instant;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

struct Toast {
    hwnd: HWND,
    layer: Layer,
    pos: (i32, i32),
    start: Instant,
    hold: u128,
    file: Option<PathBuf>,
    /// A note with a button ("Trim" on the note of a saved recording): what it needs to be
    /// drawn again when the pointer comes onto the button, and whether it is on it.
    action: Option<Action>,
    /// What the note says (its title, its text, whether it has the button) and the scale it is
    /// drawn at: it is shown again so when the scaling changes under it.
    note: (String, String, bool, f32),
}

struct Action {
    title: String,
    detail: String,
    bd: Option<tiny_skia::Pixmap>,
    s: f32,
    /// The note's own size in pixels, and its width in design units.
    size: (i32, i32),
    w: f32,
    hot: bool,
}

const TRIM: &str = "Trim";

thread_local! {
    static TOAST: RefCell<Option<Toast>> = const { RefCell::new(None) };
}

/// Shows a note. When `detail` is the path of a file, a click on the note shows that file in
/// its folder.
pub fn show(title: &str, detail: &str) {
    show_note(title, detail, false)
}

/// The note of a saved recording: as `show`, with a button that opens the recording to be
/// trimmed. It stays longer, and for as long as the pointer is on it.
pub fn show_trim(title: &str, recording: &std::path::Path) {
    show_note(title, &recording.to_string_lossy(), true)
}

fn show_note(title: &str, detail: &str, trim: bool) {
    close();
    unsafe {
        let mut at: POINT = zeroed();
        GetCursorPos(&mut at);
        let s = crate::scale_at(at.x, at.y);
        let said = detail.to_string();
        let file = Some(PathBuf::from(detail)).filter(|p| p.is_absolute() && p.exists());

        let trim = trim && file.is_some();
        let (detail, w) = note::measure_with(title, detail, trim.then_some(TRIM), s);
        let (ww, wh) = (((w + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let (pw, ph, m) = ((w * s).round() as i32, (H * s).round() as i32, (M * s).round() as i32);

        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let px = (wa.left + wa.right) / 2 - pw / 2;
        let py = wa.bottom - ph - (26.0 * s) as i32;
        let (x, y) = (px - m, py - m);

        let bd = capture::capture_rect(px, py, pw, ph, false)
            .and_then(|shot| glass::backdrop(&shot.px, shot.w as usize, shot.h as usize, 0, 0, pw, ph));

        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotToast");
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_HAND);
            RegisterClassW(&wc);
        });
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            std::ptr::null(),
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
        // A note never shows up in a screenshot or a recording (the test switch lets a
        // screen grab see it, to check its look).
        if std::env::var_os("SKYSHOT_SELFTEST_TOAST").is_none() {
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
        let Some(mut layer) = Layer::new(ww, wh) else {
            DestroyWindow(hwnd);
            return;
        };

        let (lw, lh) = (layer.w, layer.h);
        let good = file.is_some() || title.starts_with("Copied");
        note::render_with(layer.bytes(), lw, lh, s, title, &detail, bd.as_ref(), pw, ph, good, trim.then_some((TRIM, false)));
        let hold = if trim { note::ACTION_HOLD_MS } else { note::hold_ms(&detail) };
        layer.present(hwnd, x, y, 0);
        let action = trim.then(|| Action { title: title.to_string(), detail: detail.clone(), bd, s, size: (pw, ph), w, hot: false });
        let note = (title.to_string(), said, trim, s);
        TOAST.with(|t| *t.borrow_mut() = Some(Toast { hwnd, layer, pos: (x, y), start: Instant::now(), hold, file, action, note }));
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(hwnd, 1, 16, None);
    }
}

pub fn is_open() -> bool {
    TOAST.with(|t| t.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

pub fn close() {
    if let Some(t) = TOAST.with(|t| t.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        unsafe {
            KillTimer(t.hwnd, 1);
            DestroyWindow(t.hwnd);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return 3, // MA_NOACTIVATE
        // The scaling changed while the note shows: it is shown again at the new scale, as far
        // through its time as it was.
        super::layer::WM_DPICHANGED | super::layer::WM_DPI_LATER => {
            let again = TOAST.with(|t| match t.try_borrow() {
                Ok(g) => Ok(g.as_ref().filter(|t| t.hwnd == hwnd && !super::layer::same_scale(t.note.3, super::layer::dpi_scale(wp))).map(|t| (t.note.clone(), t.start))),
                Err(_) => Err(()),
            });
            match again {
                Ok(Some(((title, detail, trim, _), start))) => {
                    show_note(&title, &detail, trim);
                    TOAST.with(|t| {
                        if let Some(t) = t.borrow_mut().as_mut() {
                            t.start = start;
                        }
                    });
                }
                Ok(None) => {}
                Err(()) => super::layer::dpi_later(hwnd, msg, wp),
            }
            return 0;
        }
        WM_TIMER => {
            // How see-through the note is at this moment; None once it is over.
            let alpha = TOAST.with(|t| {
                let g = t.try_borrow().ok()?;
                let t = g.as_ref().filter(|t| t.hwnd == hwnd)?;
                let e = t.start.elapsed().as_millis();
                let Some(a) = note::alpha_at(e, t.hold) else { return Some(None) };
                t.layer.present(t.hwnd, t.pos.0, t.pos.1, a);
                Some(Some(()))
            });
            if alpha == Some(None) {
                close();
            }
            return 0;
        }
        WM_MOUSEMOVE => {
            // A note with a button: the button lights under the pointer, and the note stays
            // for as long as the pointer moves on it.
            let (mx, my) = ((lp & 0xffff) as i16 as f32, ((lp >> 16) & 0xffff) as i16 as f32);
            TOAST.with(|t| {
                let Ok(mut g) = t.try_borrow_mut() else { return };
                let Some(t) = g.as_mut().filter(|t| t.hwnd == hwnd) else { return };
                let Some(a) = t.action.as_mut() else { return };
                let hot = note::on_action(a.w, TRIM, a.s, mx / a.s - M, my / a.s - M);
                if t.start.elapsed().as_millis() > note::FADE_IN {
                    t.start = Instant::now() - std::time::Duration::from_millis(note::FADE_IN as u64);
                }
                if hot != a.hot {
                    a.hot = hot;
                    let (lw, lh) = (t.layer.w, t.layer.h);
                    note::render_with(t.layer.bytes(), lw, lh, a.s, &a.title, &a.detail, a.bd.as_ref(), a.size.0, a.size.1, true, Some((TRIM, hot)));
                    t.layer.present(t.hwnd, t.pos.0, t.pos.1, 255);
                }
            });
            return 0;
        }
        WM_LBUTTONUP => {
            let (mx, my) = ((lp & 0xffff) as i16 as f32, ((lp >> 16) & 0xffff) as i16 as f32);
            let (file, trim) = TOAST.with(|t| {
                t.try_borrow().ok().and_then(|g| g.as_ref().map(|t| (t.file.clone(), t.action.as_ref().map(|a| note::on_action(a.w, TRIM, a.s, mx / a.s - M, my / a.s - M)).unwrap_or(false))))
            }).unwrap_or((None, false));
            close();
            if let (true, Some(f)) = (trim, &file) {
                // (the button: the recording opens to be trimmed)
                if !super::trim::open(f) {
                    show("Skyshot", "That recording could not be opened to trim.");
                }
                return 0;
            }
            if let Some(f) = file {
                // Explorer opens the folder with the file selected.
                use std::os::windows::process::CommandExt;
                let _ = std::process::Command::new(crate::output::windows_dir().join("explorer.exe")).raw_arg(format!("/select,\"{}\"", f.display())).spawn();
            }
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
