//! Screen recording: the selected area to an H.264 MP4 (Media Foundation), with a frame around
//! the area and a small stop control while it runs. Both are hidden from the recording itself
//! where the system can leave windows out of captures (`count::left_out`); where it cannot,
//! the frame lies outside the area, the control is put beside the area where there is room,
//! and a control that could only lie over the area does not show while it records: the tray
//! icon or any Skyshot shortcut stops it then (the tray icon's tip says so).

use crate::glass::Layer;
use super::overlay::Again;
use crate::ui::overlay::count::{self, Handoff};
use crate::ui::recpill::{self, button_at_xy, Button, PH, PM};
use crate::{output, wide};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};
use std::thread::JoinHandle;
use std::time::Instant;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_REC_DONE: u32 = WM_APP + 2;
const FPS: u32 = 30;

struct Rec {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    path: PathBuf,
    frame: HWND,
    pill: HWND,
    layer: Layer,
    pos: (i32, i32),
    started: Instant,
    scale: f32,
    hover: Option<Button>,
    /// How lit Pause, Stop and the two sounds' buttons are with the pointer on them (0 to 1,
    /// eased in 90 ms).
    hot: [f32; 4],
    /// How high each sound's bars stand (its level, risen at once and fallen gently).
    bars: [f32; 2],
    /// The round button held down: firmer until it is let go, then easing back.
    press: crate::ui::anim::Press<Button>,
    /// How far the Pause / Play glyph has crossed to the state's own (1: there).
    swap: f32,
    /// When the control was last drawn (its easing goes by the time between frames).
    last: Instant,
    /// The control could only lie over the area and is in captures: it does not show while it
    /// records (the tray icon or a shortcut stops it).
    unseen: bool,
    stopping: bool,
    /// Tells the recording thread to hold on.
    paused: Arc<AtomicBool>,
    paused_since: Option<Instant>,
    paused_total: std::time::Duration,
    /// Held from the start of the recording until its file is written: an installer that is
    /// about to replace the program sees it and waits (see `recording_somewhere`).
    busy: HANDLE,
    /// Started at the end of a countdown: the control flows out of the countdown's shape, from
    /// its place to its own, while the red frame draws itself round the area.
    intro: Option<Intro>,
    /// Begun by a countdown: the overlay comes back over the area once it is saved.
    again: Option<Again>,
}

/// The way from a countdown into a recording: since when, the countdown's shape, the thin
/// windows the frame draws itself in, the area, and how far round its edge the frame begins
/// (the point nearest the countdown).
struct Intro {
    t0: Instant,
    from: Handoff,
    strips: [super::count::Pane; 4],
    area: (i32, i32, i32, i32),
    start: f32,
}

/// How long the control takes to flow out of the countdown, and the frame to draw itself (s);
/// with less motion both only fade in, in `INTRO_FADE`.
const INTRO: f32 = 0.42;
const INTRO_FRAME: f32 = 0.25;
const INTRO_FADE: f32 = 0.16;
/// How long the control takes to leave once the file is written, as the note comes in (s).
const LEAVE: f32 = 0.16;
/// The timers of the control's window: the clock, the frames of the way in, of the way out, and
/// of its glyph and buttons easing.
const T_CLOCK: usize = 1;
const T_INTRO: usize = 2;
const T_LEAVE: usize = 3;
const T_EASE: usize = 4;

/// How the stop control starts: where it stands, whether it shows at all while it records, and
/// whether it may flow out of the countdown's shape on its way there.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Plan {
    pos: (i32, i32),
    shown: bool,
    intro: bool,
}

/// Where the control (`ww` by `wh`) for a recording of the area (l, t, r, b) on the screen `m`
/// goes, as `hand::place` puts the control of scrolling by hand: under the area, else above it,
/// else inside it at its bottom; but where the control is in captures (`left_out` false) never
/// inside: beside the area, and with no room anywhere else not at all: every frame of the
/// recording would have it (the audit's R04). The tray icon and the shortcuts stop it then. A
/// control in captures does not flow out of the countdown either: on its way it crossed the
/// area while it was being recorded.
fn plan(area: (i32, i32, i32, i32), m: (i32, i32, i32, i32), ww: i32, wh: i32, left_out: bool, after_count: bool) -> Plan {
    let (x, y, spot) = crate::ui::hand::place(area, m, ww, wh, left_out);
    Plan { pos: (x, y), shown: spot != crate::ui::hand::Spot::Aside, intro: after_count && left_out }
}

/// What the tray icon says while a recording runs whose control cannot show.
pub const UNSEEN_TIP: &str = "Skyshot is recording: click here or press a Skyshot shortcut to stop";

/// The control on its way out: its window and picture, where it stands, its scale, since when.
struct Leaving {
    pill: HWND,
    layer: Layer,
    pos: (i32, i32),
    scale: f32,
    t0: Instant,
}

/// The name of the mark a recording copy of Skyshot holds, in this user's session.
const BUSY: &str = "Local\\Skyshot_Recording";

/// The name of the mark an installer holds while it replaces the program.
pub const INSTALLING: &str = "Local\\Skyshot_Installing";

/// Whether a mark of this name is held by some program in this session. (One that may not be
/// opened is there all the same: an installer runs with more rights than this program.)
fn held(name: &str) -> bool {
    unsafe {
        let h = windows_sys::Win32::System::Threading::OpenMutexW(0x0010_0000 /* SYNCHRONIZE */, 0, wide(name).as_ptr());
        if h.is_null() {
            return GetLastError() == 5; // ERROR_ACCESS_DENIED
        }
        CloseHandle(h);
        true
    }
}

/// Whether any copy of Skyshot in this session is recording or still writing a recording.
pub fn recording_somewhere() -> bool {
    held(BUSY)
}

thread_local! {
    static REC: RefCell<Option<Rec>> = const { RefCell::new(None) };
    static LEAVING: RefCell<Option<Leaving>> = const { RefCell::new(None) };
    /// The overlay that comes back once the control has left (`wrap_up`).
    static BACK: std::cell::Cell<Option<Again>> = const { std::cell::Cell::new(None) };
}

pub fn active() -> bool {
    REC.with(|r| r.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// Starts recording the rectangle (screen coordinates), as an MP4 or as an animated GIF.
///
/// At the end of a countdown (`from`: its shape as it stood at zero) the recording starts at
/// once all the same, and what shows of it arrives from the countdown: the control flows out
/// of the shape and travels to its place, and the frame draws itself round the area. Neither
/// is in the recording.
pub fn start_from(l: i32, t: i32, r: i32, b: i32, gif: bool, from: Option<Handoff>) {
    if active() {
        return;
    }
    // (the program is being replaced: a recording begun now would be cut short)
    if held(INSTALLING) {
        crate::notify("Skyshot is being updated", "Record again once the new version has started.");
        return;
    }
    // (the control of the recording before, if it is still on its way out, goes now, and
    // the overlay that was to come back after it does not)
    BACK.with(|b| b.set(None));
    leave_now();
    // (the sounds it records, for its control: a GIF has none)
    let c = crate::config::get();
    crate::ui::recpill::SOUNDS.reset([c.rec_sound && !gif, c.rec_mic && !gif]);
    let (w, h) = ((r - l) & !1, (b - t) & !1);
    if w < 32 || h < 32 {
        crate::notify("Skyshot", "That area is too small to record.");
        return;
    }
    // (a portable copy records into its own folder or not at all: one that cannot be made is
    // said before anything is recorded)
    if let Err(dir) = output::videos_place() {
        output::unavailable(&dir);
        return;
    }
    unsafe {
        let s = if crate::oneshot() { GetDpiForSystem() as f32 / 96.0 } else { crate::scale_at((l + r) / 2, (t + b) / 2) };
        let hinst = GetModuleHandleW(null_mut());
        let (c_frame, c_pill) = (wide("SkyshotRecFrame"), wide("SkyshotRecPill"));
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(DefWindowProcW);
            wc.hInstance = hinst;
            wc.lpszClassName = c_frame.as_ptr();
            RegisterClassW(&wc);
            wc.lpfnWndProc = Some(wndproc);
            wc.lpszClassName = c_pill.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_HAND);
            RegisterClassW(&wc);
        });

        // A red frame just outside the recorded area; the mouse goes through it.
        let g = (4.0 * s).ceil() as i32;
        let frame = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            c_frame.as_ptr(),
            std::ptr::null(),
            WS_POPUP,
            l - g,
            t - g,
            w + 2 * g,
            h + 2 * g,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        if !frame.is_null() {
            // (in captures or not, it lies just outside the area and is clear inside it; asked
            // and looked at all the same: where the system cannot leave it out, the request
            // would blacken all of it in the recording, the area too)
            super::count::left_out(frame);
            if let Some(mut layer) = Layer::new(w + 2 * g, h + 2 * g) {
                let (lw, lh) = (layer.w, layer.h);
                recpill::render_frame(layer.bytes(), lw, lh, g, w, h, s);
                layer.present(frame, l - g, t - g, 255);
            }
            // (after a countdown it is shown once it has drawn itself: `Rec::intro_frame`)
            if from.is_none() {
                ShowWindow(frame, SW_SHOWNOACTIVATE);
            }
        }

        // The stop control: under the area, or above it, or inside it at the bottom.
        let (ww, wh) = (((recpill::pill_w() + 2.0 * PM) * s).round() as i32, ((PH + 2.0 * PM) * s).round() as i32);
        let rc = RECT { left: l, top: t, right: r, bottom: b };
        // (the recording's card will fly in from its area)
        super::thumb::film_area(l, t, r, b);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromRect(&rc, MONITOR_DEFAULTTONEAREST), &mut mi);
        let m = mi.rcMonitor;
        let pill = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            c_pill.as_ptr(),
            std::ptr::null(),
            WS_POPUP,
            l,
            b,
            ww,
            wh,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        // (where it goes depends on whether it is in captures: asked first, and looked at)
        let shy = plan((l, t, r, b), (m.left, m.top, m.right, m.bottom), ww, wh, super::count::left_out(pill), from.is_some());
        let (px, py) = shy.pos;
        let from = from.filter(|_| shy.intro && shy.shown);
        // (with no way in from the countdown the frame stands at once, as after none)
        if from.is_none() && !frame.is_null() {
            ShowWindow(frame, SW_SHOWNOACTIVATE);
        }
        let Some(layer) = Layer::new(ww, wh) else {
            // (nothing will be recorded: the frame and the control go too)
            for w in [frame, pill] {
                if !w.is_null() {
                    DestroyWindow(w);
                }
            }
            return;
        };
        // (the countdown's windows, if any were in captures, are gone from the screen before the
        // first frame is taken: the screen is drawn once more without them)
        if from.is_some() && !super::count::all_left_out() {
            windows_sys::Win32::Graphics::Dwm::DwmFlush();
        }

        let dir = output::videos_dir();
        let path = output::reserve(&dir, "Recording", if gif { "gif" } else { "mp4" });
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let first = Arc::new(AtomicBool::new(false));
        let (stop2, paused2, first2, path2, tray) = (stop.clone(), paused.clone(), first.clone(), path.clone(), crate::tray_hwnd() as isize);
        let thread = std::thread::spawn(move || {
            let ok = if gif {
                gif_rec::record(l, t, w, h, &path2, &stop2, &paused2, &first2).is_some()
            } else {
                mf::record(l, t, w, h, &path2, &stop2, &paused2, &first2).is_ok()
            };
            // (over, with or without a frame: whatever waits for the first need not)
            first2.store(true, Ordering::SeqCst);
            PostMessageW(tray as HWND, WM_REC_DONE, ok as usize, 0);
        });

        let mut rec = Rec {
            busy: windows_sys::Win32::System::Threading::CreateMutexW(std::ptr::null(), 0, wide(BUSY).as_ptr()),
            stop,
            thread: Some(thread),
            path,
            frame,
            pill,
            layer,
            pos: (px, py),
            started: Instant::now(),
            scale: s,
            hover: None,
            hot: [0.0; 4],
            bars: [0.0; 2],
            press: crate::ui::anim::Press::new(),
            swap: 1.0,
            last: Instant::now(),
            unseen: !shy.shown,
            stopping: false,
            paused,
            paused_since: None,
            paused_total: std::time::Duration::ZERO,
            again: None,
            intro: from.map(|from| {
                use super::count::Pane;
                Intro { t0: Instant::now(), from, strips: [Pane::new(true), Pane::new(true), Pane::new(true), Pane::new(true)], area: (l, t, w, h), start: count::box_near(l as f32, t as f32, w as f32, h as f32, from.x as f32, from.y as f32) }
            }),
        };
        let arriving = rec.intro.is_some();
        if arriving {
            rec.intro_frame();
        } else {
            rec.render();
        }
        REC.with(|c| *c.borrow_mut() = Some(rec));
        crate::sound::play(crate::sound::Sound::RecordStart);
        if !pill.is_null() {
            // (a control that is in captures and could only lie over the area never shows
            // while it records: not in the first frame, nor in any after it. The tray icon
            // says how to stop)
            if shy.shown {
                ShowWindow(pill, SW_SHOWNOACTIVATE);
            } else {
                super::tray_tip(UNSEEN_TIP);
            }
            SetTimer(pill, T_CLOCK, 250, None);
            if arriving {
                SetTimer(pill, T_INTRO, 7, None);
            }
        }
    }
}

/// The recording that runs was begun by a countdown: once it is saved, the overlay comes back
/// over `a` (`wrap_up`).
pub fn come_back(a: Again) {
    REC.with(|c| c.borrow_mut().as_mut().map(|r| r.again = Some(a)));
}

/// Asks the recording to finish; `finished` follows once the file is written.
pub fn stop() {
    REC.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(r) = g.as_mut() {
                r.stop.store(true, Ordering::SeqCst);
                r.stopping = true;
                r.render();
            }
        }
    });
}

/// A recording was saved: its card in the corner, with its first picture, Trim and its
/// folder (thumb.rs). When no picture of it can be read, the note with the Trim button.
fn saved(path: &std::path::Path) {
    // (a test sees it saved, and no card is shown)
    #[cfg(test)]
    if seen_saved(path) {
        return;
    }
    let p = path.to_path_buf();
    // (Media Foundation is used on a thread of its own, not on the one with the windows)
    let first = if crate::trim::is_gif(path) { crate::trim::gif_frame(path, 0) } else { std::thread::spawn(move || super::film::frame(&p, 0)).join().ok().flatten() };
    match first {
        Some(img) => {
            super::thumb::fly_from_film();
            super::thumb::show_film("Recording saved", img, path)
        }
        None => super::toast::show_trim("Recording saved", path),
    }
}

/// For the tests: what shows when this recording was just saved.
pub fn selftest_saved(path: &std::path::Path) {
    saved(path)
}

/// For the tests: records the top left 480 x 320 of the screen for `ms` milliseconds into
/// `path` (a GIF when it ends in .gif), with no window and no note.
pub fn selftest_record(path: &std::path::Path, ms: u64) {
    let (stop, paused, first) = (Arc::new(AtomicBool::new(false)), AtomicBool::new(false), AtomicBool::new(false));
    let s2 = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        s2.store(true, Ordering::SeqCst);
    });
    if crate::trim::is_gif(path) {
        let _ = gif_rec::record(0, 0, 480, 320, path, &stop, &paused, &first);
    } else {
        let _ = mf::record(0, 0, 480, 320, path, &stop, &paused, &first);
    }
}

/// The recording thread is done: tidy up and say where the file is.
pub fn finished(ok: bool) {
    finish(ok, false)
}

/// The same when the program is leaving: the file stays in the recordings folder under its
/// own name, and no dialog or note holds the program up.
pub fn finished_quietly(ok: bool) {
    finish(ok, true)
}

fn finish(ok: bool, quiet: bool) {
    let Some(mut rec) = REC.with(|c| c.borrow_mut().take()) else { return };
    if let Some(t) = rec.thread.take() {
        let _ = t.join();
    }
    unsafe {
        // (the file is written: an installer that waited for it may go on)
        if !rec.busy.is_null() {
            CloseHandle(rec.busy);
        }
        if rec.unseen {
            super::tray_tip("Skyshot");
        }
        if !rec.pill.is_null() {
            KillTimer(rec.pill, T_CLOCK);
            KillTimer(rec.pill, T_INTRO);
            KillTimer(rec.pill, T_EASE);
            // (one that never showed has no way out to show)
            if quiet || rec.unseen {
                DestroyWindow(rec.pill);
            }
        }
        if !rec.frame.is_null() {
            DestroyWindow(rec.frame);
        }
    }
    rec.intro = None;
    // The control leaves as the note that follows comes in: it shrinks a little into its own
    // middle and fades (with less motion it only fades).
    if !quiet && !rec.unseen && !rec.pill.is_null() {
        let (pill, pos, scale) = (rec.pill, rec.pos, rec.scale);
        if let Some(layer) = Layer::new(rec.layer.w, rec.layer.h) {
            leave_now();
            LEAVING.with(|l| *l.borrow_mut() = Some(Leaving { pill, layer, pos, scale, t0: Instant::now() }));
            unsafe {
                SetTimer(pill, T_LEAVE, 7, None);
            }
        } else {
            unsafe {
                DestroyWindow(pill);
            }
        }
    }
    if quiet {
        if ok {
            crate::config::count(crate::config::Counted::Recording);
            crate::sound::play(crate::sound::Sound::RecordStop);
        } else {
            let _ = std::fs::remove_file(&rec.path);
        }
        return;
    }
    wrap_up(ok, std::mem::take(&mut rec.path), rec.again.take());
}

/// What follows once a recording's file is written: it is saved (its sound, its card), or
/// said why not. One begun by a countdown (`again`) then has the overlay back over its area,
/// once the control has left: on a fresh picture of the screen, with nothing of Skyshot in it.
pub(super) fn wrap_up(ok: bool, path: PathBuf, again: Option<Again>) {
    if ok {
        match output::ask_where_recording(path) {
            Some(path) => {
                crate::config::count(crate::config::Counted::Recording);
                crate::sound::play(crate::sound::Sound::RecordStop);
                saved(&path)
            }
            None => crate::notify("Recording discarded", ""),
        }
    } else {
        let _ = std::fs::remove_file(&path);
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Skyshot", "The recording could not be saved. Try a smaller area.");
    }
    if let Some(a) = again {
        if LEAVING.with(|l| l.borrow().is_some()) {
            BACK.with(|b| b.set(Some(a)));
        } else {
            back_now(a);
        }
    }
}

/// The overlay comes back after a recording, once the screen was put together without the
/// recording's own windows.
fn back_now(a: Again) {
    unsafe {
        windows_sys::Win32::Graphics::Dwm::DwmFlush();
    }
    super::overlay::open_again(a);
}

#[cfg(test)]
thread_local! {
    /// The recordings a test saw saved (`saved`), in place of their cards.
    pub(super) static SAVED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn seen_saved(path: &std::path::Path) -> bool {
    SAVED.with(|s| s.borrow_mut().push(path.to_path_buf()));
    true
}

/// A control still on its way out goes at once (another recording begins, or ends).
fn leave_now() {
    if let Some(l) = LEAVING.with(|l| l.borrow_mut().take()) {
        unsafe {
            KillTimer(l.pill, T_LEAVE);
            DestroyWindow(l.pill);
        }
    }
}

/// One frame of the control's way out; true once it is gone.
fn leave_frame() -> bool {
    let done = LEAVING.with(|l| {
        let mut g = l.borrow_mut();
        let Some(lv) = g.as_mut() else { return true };
        let k = lv.t0.elapsed().as_secs_f32() / LEAVE;
        if k >= 1.0 {
            return true;
        }
        let (lw, lh) = (lv.layer.w, lv.layer.h);
        let reduced = crate::ui::anim::reduced();
        if reduced {
            // (less motion: the control as it stood, only fading)
            recpill::render(lv.layer.bytes(), lw, lh, lv.scale, 0, false, false, true, None);
        }
        let alpha = if reduced { ((1.0 - k) * 255.0) as u8 } else { count::pill_leave(lv.layer.bytes(), lw, lh, lv.scale, k, false) };
        lv.layer.present(lv.pill, lv.pos.0, lv.pos.1, alpha);
        false
    });
    if done {
        leave_now();
        if let Some(a) = BACK.with(|b| b.take()) {
            back_now(a);
        }
    }
    done
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return 3, // MA_NOACTIVATE
        WM_TIMER if wp == T_LEAVE => {
            leave_frame();
            return 0;
        }
        WM_LBUTTONDOWN => {
            // (held down: that button is firmer until it is let go, wherever the pointer goes
            // meanwhile)
            REC.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(r) = g.as_mut() {
                        let b = button_at_xy((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32, r.scale);
                        r.press.down(b.filter(|_| !r.stopping));
                        if b.is_some() {
                            SetCapture(hwnd);
                        }
                        r.render();
                    }
                }
            });
            return 0;
        }
        WM_CAPTURECHANGED => {
            // (the press was taken away: it eases back, nothing is done)
            REC.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(r) = g.as_mut() {
                        if r.press.held().is_some() {
                            r.press.release();
                            r.render();
                        }
                    }
                }
            });
            return 0;
        }
        WM_TIMER if wp == T_EASE => {
            REC.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(r) = g.as_mut() {
                        r.render();
                    }
                }
            });
            return 0;
        }
        WM_TIMER if wp == T_INTRO => {
            let done = REC.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(|r| r.intro_frame())).unwrap_or(true));
            if done {
                KillTimer(hwnd, T_INTRO);
            }
            return 0;
        }
        WM_LBUTTONUP => {
            // Which of the two round buttons was clicked, in design units from the control's
            // left edge.
            // (let go over the button that was pressed: it is done; over another, or beside
            // them, nothing. One whose press was not seen counts as before)
            let over = REC.with(|c| {
                let Ok(mut g) = c.try_borrow_mut() else { return None };
                let r = g.as_mut()?;
                let at = button_at_xy((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32, r.scale);
                let held = r.press.held();
                r.press.release();
                r.render();
                at.filter(|b| held.is_none_or(|h| h == *b))
            });
            if GetCapture() == hwnd {
                ReleaseCapture();
            }
            match over {
                Some(Button::Stop) => stop(),
                Some(Button::Pause) => toggle_pause(),
                // (a sound muted for this recording, or back)
                Some(Button::Sound(i)) => {
                    crate::ui::recpill::SOUNDS.toggle_mute(i as usize);
                    REC.with(|c| {
                        if let Ok(mut g) = c.try_borrow_mut() {
                            if let Some(r) = g.as_mut() {
                                r.render();
                            }
                        }
                    });
                }
                None => {}
            }
            return 0;
        }
        WM_TIMER | WM_MOUSEMOVE => {
            REC.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(r) = g.as_mut() {
                        if msg == WM_MOUSEMOVE {
                            r.hover = button_at_xy((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32, r.scale);
                        } else if r.hover.is_some() {
                            // The pointer left when it is no longer over the control.
                            let mut pt: POINT = zeroed();
                            GetCursorPos(&mut pt);
                            let mut rc: RECT = zeroed();
                            GetWindowRect(hwnd, &mut rc);
                            if !(pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom) {
                                r.hover = None;
                            }
                        }
                        r.render();
                    }
                }
            });
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// Pauses the recording, or carries on with it. The paused time is left out of the file.
pub fn toggle_pause() {
    REC.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(r) = g.as_mut() {
                if r.stopping {
                    return;
                }
                match r.paused_since.take() {
                    Some(since) => {
                        r.paused_total += since.elapsed();
                        r.paused.store(false, Ordering::SeqCst);
                    }
                    None => {
                        r.paused_since = Some(Instant::now());
                        r.paused.store(true, Ordering::SeqCst);
                    }
                }
                // (the state and the clock change at once; only the glyph crosses over)
                r.swap = if crate::ui::anim::reduced() { 1.0 } else { 1.0 - r.swap };
                r.render();
            }
        }
    });
}

impl Rec {
    /// One frame of the way from the countdown into the recording; true once it is over and
    /// the control and the frame stand as they always do.
    fn intro_frame(&mut self) -> bool {
        let Some(intro) = self.intro.as_mut() else { return true };
        let t = intro.t0.elapsed().as_secs_f32();
        let reduced = intro.from.reduced;
        let s = self.scale;
        let (lw, lh) = (self.layer.w, self.layer.h);
        let k = t / if reduced { INTRO_FADE } else { INTRO };
        if k >= 1.0 || self.stopping {
            self.intro = None;
            unsafe {
                if !self.frame.is_null() {
                    ShowWindow(self.frame, SW_SHOWNOACTIVATE);
                }
            }
            self.render();
            return true;
        }
        // The control: out of the countdown's shape, from its place to the control's own.
        count::pill_morph(self.layer.bytes(), lw, lh, s, k, &intro.from);
        let e = if reduced { 1.0 } else { crate::ui::anim::ease_in_out(k) };
        let (fx, fy) = (intro.from.x - lw / 2, intro.from.y - lh / 2);
        let (x, y) = (fx + ((self.pos.0 - fx) as f32 * e).round() as i32, fy + ((self.pos.1 - fy) as f32 * e).round() as i32);
        if !self.pill.is_null() {
            self.layer.present(self.pill, x, y, 255);
        }
        // The frame: it draws itself round the area from the point nearest the countdown
        // (with less motion it fades in whole).
        let (l, tp, w, h) = intro.area;
        let g = (4.0 * s).ceil() as i32;
        let bw = (2.0 * s).round().max(2.0);
        let (run, alpha) = if reduced { (1.0, (k * 255.0) as u8) } else { (crate::ui::anim::ease_out((t / INTRO_FRAME).min(1.0)), 255) };
        let rects = [(l - g, tp - g, w + 2 * g, g), (l - g, tp + h, w + 2 * g, g), (l - g, tp, g, h), (l + w, tp, g, h)];
        let start = intro.start;
        for (pane, (x, y, pw, ph)) in intro.strips.iter_mut().zip(rects) {
            pane.show(x, y, pw, ph, alpha, |buf| {
                buf.fill(0);
                if let Some(mut pm) = tiny_skia::PixmapMut::from_bytes(buf, pw as u32, ph as u32) {
                    count::box_run(&mut pm, (l - x) as f32, (tp - y) as f32, w as f32, h as f32, bw, crate::draw::RED, 255, start, run);
                }
            });
        }
        false
    }

    fn render(&mut self) {
        // (still arriving from a countdown: that draws it)
        if self.intro.is_some() && !self.stopping {
            return;
        }
        let (lw, lh) = (self.layer.w, self.layer.h);
        // The clock counts recorded time only.
        let paused = self.paused_since.is_some();
        let run = self.started.elapsed().saturating_sub(self.paused_total + self.paused_since.map(|p| p.elapsed()).unwrap_or_default());
        let blink = (self.started.elapsed().as_millis() / 500).is_multiple_of(2);
        let (s, stopping) = (self.scale, self.stopping);
        let look = self.ease();
        recpill::render_with(self.layer.bytes(), lw, lh, s, run.as_secs(), paused, blink, stopping, look);
        if !self.pill.is_null() {
            self.layer.present(self.pill, self.pos.0, self.pos.1, 255);
        }
    }

    /// Eases the glyph and the buttons by the time since the last frame, and keeps frames
    /// coming (`T_EASE`) while any of them moves.
    fn ease(&mut self) -> recpill::Look {
        use crate::ui::anim;
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        let mut moving = anim::approach(&mut self.swap, 1.0, dt, recpill::GLYPH_S);
        for (i, b) in [Button::Pause, Button::Stop, Button::Sound(0), Button::Sound(1)].into_iter().enumerate() {
            let want = if self.hover == Some(b) { 1.0 } else { 0.0 };
            moving |= anim::approach(&mut self.hot[i], want, dt, if want > 0.0 { anim::HOVER_IN } else { anim::HOVER_OUT });
        }
        moving |= self.press.busy();
        // The bars of each sound: up at once with what is heard, down gently (as a level meter's).
        let sounds = &crate::ui::recpill::SOUNDS;
        for i in 0..2 {
            let heard = sounds.level(i);
            self.bars[i] = if heard > self.bars[i] { self.bars[i] + (heard - self.bars[i]) * (dt * 30.0).min(1.0) } else { (self.bars[i] - dt * 1.8).max(heard) };
        }
        // (while it records sound and runs, the bars move: a frame every 15 ms; with less
        // motion asked for, they stand still at their level, drawn with the clock)
        let live = !sounds.shown().is_empty() && self.paused_since.is_none() && !self.stopping && !anim::reduced();
        moving |= live;
        if !self.pill.is_null() {
            unsafe {
                if moving {
                    // (15 ms, as every other surface's frames: DESIGN §4)
                    SetTimer(self.pill, T_EASE, 15, None);
                } else {
                    KillTimer(self.pill, T_EASE);
                }
            }
        }
        recpill::Look { bars: self.bars, t: self.started.elapsed().as_secs_f32(), ..look_of(self.swap, self.hot, &self.press) }
    }
}

/// The control's look from its easing values: a held button firmer than any hover.
fn look_of(swap: f32, hot: [f32; 4], press: &crate::ui::anim::Press<Button>) -> recpill::Look {
    let lit = |i: usize, b: Button| crate::ui::anim::lit(hot[i], press.of(b));
    recpill::Look { swap, lit: [lit(0, Button::Pause), lit(1, Button::Stop)], sound_lit: [lit(2, Button::Sound(0)), lit(3, Button::Sound(1))], bars: [0.0; 2], t: 0.0 }
}

/// The GIF loop: about 12 frames a second, each with its own 256-colour palette.
mod gif_rec {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::path::Path;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Graphics::Gdi as gdi;

    pub fn record(x: i32, y: i32, w: i32, h: i32, path: &Path, stop: &AtomicBool, paused: &AtomicBool, first: &AtomicBool) -> Option<()> {
        if w > 65535 || h > 65535 {
            return None;
        }
        let file = std::io::BufWriter::new(std::fs::File::create(path).ok()?);
        let mut enc = gif::Encoder::new(file, w as u16, h as u16, &[]).ok()?;
        enc.set_repeat(gif::Repeat::Infinite).ok()?;
        unsafe {
            let screen = gdi::GetDC(null_mut());
            let mem = gdi::CreateCompatibleDC(screen);
            let mut bi: gdi::BITMAPINFO = zeroed();
            bi.bmiHeader.biSize = size_of::<gdi::BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let mut bits: *mut c_void = null_mut();
            let dib = gdi::CreateDIBSection(mem, &bi, gdi::DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let old = gdi::SelectObject(mem, dib);
            let len = (w * h * 4) as usize;

            let res = (|| -> Option<()> {
                if dib.is_null() || bits.is_null() {
                    return None;
                }
                let step = Duration::from_millis(80);
                let mut rgba = vec![0u8; len];
                let mut prev = Instant::now();
                loop {
                    // Paused: no frames, and the wait does not count towards the next one.
                    if paused.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(30));
                        prev = Instant::now();
                        continue;
                    }
                    let last = stop.load(Ordering::SeqCst);
                    if last && paused.load(Ordering::SeqCst) {
                        // Stopped while paused: what is on the screen now was not meant to be
                        // recorded. The file ends with the frames it has.
                        let file = enc.into_inner().ok()?.into_inner().ok()?;
                        file.sync_all().ok()?;
                        return Some(());
                    }
                    let tick = Instant::now();
                    // (a frame Windows did not give is left out, not written again as the last one)
                    if gdi::BitBlt(mem, 0, 0, w, h, screen, x, y, gdi::SRCCOPY | gdi::CAPTUREBLT) == 0 {
                        if last {
                            let file = enc.into_inner().ok()?.into_inner().ok()?;
                            file.sync_all().ok()?;
                            return Some(());
                        }
                        std::thread::sleep(step);
                        continue;
                    }
                    crate::capture::draw_cursor(mem, x, y);
                    gdi::GdiFlush();
                    first.store(true, Ordering::SeqCst);
                    let src = std::slice::from_raw_parts(bits as *const u8, len);
                    for (d, s) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(src.chunks_exact(4)) {
                        d.copy_from_slice(&[s[2], s[1], s[0], 255]);
                    }
                    let mut frame = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut rgba, 20);
                    // Each frame is shown for as long as it really took to get to the next.
                    frame.delay = ((tick - prev).as_millis() / 10).clamp(4, 100) as u16;
                    prev = tick;
                    enc.write_frame(&frame).ok()?;
                    if last {
                        // (the end of the file written and on the disk, or it does not count)
                        let file = enc.into_inner().ok()?.into_inner().ok()?;
                        file.sync_all().ok()?;
                        return Some(());
                    }
                    let used = tick.elapsed();
                    if used < step {
                        std::thread::sleep(step - used);
                    }
                }
            })();

            gdi::SelectObject(mem, old);
            if !dib.is_null() {
                gdi::DeleteObject(dib);
            }
            gdi::DeleteDC(mem);
            gdi::ReleaseDC(null_mut(), screen);
            res
        }
    }
}

/// The recording loop: GDI frames into Media Foundation's sink writer.
mod mf {
    use super::FPS;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::path::Path;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    use windows::core::{Result, HSTRING};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
    use windows_sys::Win32::Graphics::Gdi as gdi;

    pub fn record(x: i32, y: i32, w: i32, h: i32, path: &Path, stop: &AtomicBool, paused: &AtomicBool, first: &AtomicBool) -> Result<()> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let r = run(x, y, w, h, path, stop, paused, first);
            let _ = MFShutdown();
            CoUninitialize();
            r
        }
    }

    /// How far behind now the sound is written (frames of 48 kHz): a packet comes some
    /// milliseconds after it was heard, and it should find its place still open.
    const SOUND_LAG: i64 = 48_000 * 150 / 1000;

    /// The sound's stream: AAC out, 16-bit PCM in, 48 kHz stereo.
    unsafe fn sound_stream(writer: &IMFSinkWriter) -> Result<u32> {
        use super::super::audio::{CHANNELS, RATE};
        let kind = |sub: &windows::core::GUID| -> Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            t.SetGUID(&MF_MT_SUBTYPE, sub)?;
            t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS as u32)?;
            Ok(t)
        };
        let out = kind(&MFAudioFormat_AAC)?;
        // (192 kbit/s: clear speech and music)
        out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
        let s = writer.AddStream(&out)?;
        let inp = kind(&MFAudioFormat_PCM)?;
        inp.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, (2 * CHANNELS) as u32)?;
        inp.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 2 * CHANNELS as u32)?;
        writer.SetInputMediaType(s, &inp, None)?;
        Ok(s)
    }

    /// The sound of a recording on its way into the film: each source's packets placed on the
    /// film's timeline, and how many frames are written.
    struct Ear {
        /// Each source's pieces, and where its last packet ended (`audio::join`).
        pieces: Vec<(usize, std::collections::VecDeque<super::super::audio::Piece>, Option<i64>)>,
        written: i64,
        /// For the note (`report`), per source: packets joined on, packets placed by their own
        /// moment (and how far off they were, ms, the first 40), the largest offset of a joined
        /// one (frames), and frames that came too late.
        notes: [(u64, u64, Vec<f32>, i64, i64); 2],
    }

    impl Ear {
        /// Leaves a note of how the recording's sound went, numbers only (nothing of the sound),
        /// in the temporary folder: `skyshot-sound-report.txt`, the last recording's. What to
        /// look at when a recording sounds wrong.
        fn report(&self, sources: &[std::sync::Arc<super::super::audio::Source>], film: i64) {
            use super::super::audio::RATE;
            let mut t = format!("Skyshot {} sound report\nfilm {:.2} s, sound written {:.2} s\n", env!("CARGO_PKG_VERSION"), film as f64 / 1e7, self.written as f64 / RATE as f64);
            for src in sources {
                let s = src.seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let n = &self.notes[src.which];
                let span = s.last.saturating_sub(s.first) as f64 / 1e7;
                let rate = if span > 0.5 { s.frames as f64 / span } else { 0.0 };
                t += &format!(
                    "\n[{}] {}\npackets {}, frames {}, sizes {}..{}, without moment {}, silent {}, after a gap {}, failed {}\nframes per second by their moments {:.1}\njoined {}, placed by own moment {} (off by, ms: {:?}), largest offset joined {:.2} ms, late frames dropped {}\n",
                    if src.which == 0 { "computer" } else { "microphone" },
                    s.device,
                    s.packets,
                    s.frames,
                    if s.sizes.0 == u64::MAX { 0 } else { s.sizes.0 },
                    s.sizes.1,
                    s.no_moment,
                    s.silent,
                    s.broken,
                    src.failed.load(Ordering::SeqCst),
                    rate,
                    n.0,
                    n.1,
                    n.2,
                    n.3 as f64 * 1000.0 / RATE as f64,
                    n.4
                );
            }
            let _ = std::fs::write(std::env::temp_dir().join("skyshot-sound-report.txt"), t);
        }

        /// Paused: what the sources heard is dropped.
        fn forget(&mut self, cap: &super::super::audio::Capture) {
            for src in &cap.sources {
                src.take();
            }
            for (_, q, next) in &mut self.pieces {
                q.clear();
                *next = None;
            }
        }

        /// Writes the sound from where it is up to frame `upto` (silence where nothing was
        /// heard, a muted source left out).
        unsafe fn write_to(&mut self, writer: &IMFSinkWriter, stream: u32, cap: &super::super::audio::Capture, t0q: u64, held: &Duration, upto: i64) -> Result<()> {
            use super::super::audio::{frame_of, join, place, to_i16, Piece, CHANNELS, RATE};
            let held = (held.as_nanos() / 100) as u64;
            for src in &cap.sources {
                if !self.pieces.iter().any(|(w, _, _)| *w == src.which) {
                    self.pieces.push((src.which, Default::default(), None));
                }
                let (_, pieces, next) = self.pieces.iter_mut().find(|(w, _, _)| *w == src.which).unwrap();
                let note = &mut self.notes[src.which];
                for p in src.take() {
                    let len = (p.samples.len() / CHANNELS) as i64;
                    let own = frame_of(p.at, t0q, held);
                    let was = *next;
                    let at = join(next, own, len);
                    match was {
                        Some(n) if at == n => {
                            note.0 += 1;
                            note.3 = note.3.max((own - n).abs());
                        }
                        Some(n) => {
                            note.1 += 1;
                            if note.2.len() < 40 {
                                note.2.push((own - n) as f32 * 1000.0 / RATE as f32);
                            }
                        }
                        None => {}
                    }
                    pieces.push_back(Piece { at, samples: p.samples });
                }
            }
            if upto <= self.written {
                return Ok(());
            }
            let frames = (upto - self.written) as usize;
            let mut mix = vec![0.0f32; frames * CHANNELS];
            for (which, q, _) in &mut self.pieces {
                let gain = if crate::ui::recpill::SOUNDS.is_muted(*which) { 0.0 } else { 1.0 };
                self.notes[*which].4 += place(q, self.written, &mut mix, gain);
            }
            let pcm = to_i16(&mix);
            let bytes = (pcm.len() * 2) as u32;
            let buf = MFCreateMemoryBuffer(bytes)?;
            let mut p: *mut u8 = null_mut();
            buf.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr() as *const u8, p, bytes as usize);
            buf.Unlock()?;
            buf.SetCurrentLength(bytes)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime(self.written * 10_000_000 / RATE as i64)?;
            sample.SetSampleDuration(frames as i64 * 10_000_000 / RATE as i64)?;
            writer.WriteSample(stream, &sample)?;
            self.written = upto;
            Ok(())
        }
    }

    unsafe fn video_type(format: &windows::core::GUID, w: i32, h: i32) -> Result<IMFMediaType> {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, format)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | h as u64)?;
        t.SetUINT64(&MF_MT_FRAME_RATE, ((FPS as u64) << 32) | 1)?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
        Ok(t)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn run(x: i32, y: i32, w: i32, h: i32, path: &Path, stop: &AtomicBool, paused: &AtomicBool, first: &AtomicBool) -> Result<()> {
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.unwrap();
        attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        let url = HSTRING::from(path.as_os_str());
        let writer = MFCreateSinkWriterFromURL(&url, None, &attrs)?;

        let out = video_type(&MFVideoFormat_H264, w, h)?;
        let bitrate = ((w as f64 * h as f64 * FPS as f64 * 0.18) as u32).clamp(1_500_000, 40_000_000);
        out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
        // (a key frame every second: a recording can be trimmed there without being encoded
        // again, see trim.rs)
        out.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, FPS)?;
        let stream = writer.AddStream(&out)?;
        let inp = video_type(&MFVideoFormat_RGB32, w, h)?;
        // (told to the encoder itself too: not every encoder reads it from the kind of film)
        let mut enc: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut enc, 2)?;
        let enc = enc.unwrap();
        // (`SKYSHOT_REC_GOP`, in tests: another spacing, to measure what it costs)
        let gop = crate::test_env("SKYSHOT_REC_GOP").and_then(|v| v.parse().ok()).unwrap_or(FPS);
        enc.SetUINT32(&CODECAPI_AVEncMPVGOPSize, gop)?;
        enc.SetUINT32(&CODECAPI_AVEncMPVDefaultBPictureCount, 0)?;
        writer.SetInputMediaType(stream, &inp, &enc)?;
        // The sound, when it is chosen: its own stream beside the picture's. (No AAC encoder,
        // as on Windows "N" without its media pack: the film is made without sound.)
        let c = crate::config::get();
        // (tests: a made-up screen and sound, see audio::fake_flash)
        let fake = crate::test_env("SKYSHOT_REC_FAKE").is_some();
        if fake {
            super::super::audio::FAKE_EPOCH.store(super::super::audio::now_100ns(), Ordering::SeqCst);
        }
        let sound = if fake || c.rec_sound || c.rec_mic { sound_stream(&writer).ok() } else { None };
        writer.BeginWriting()?;

        // A bottom-up bitmap: the row order Media Foundation expects for RGB32.
        let screen = gdi::GetDC(null_mut());
        let mem = gdi::CreateCompatibleDC(screen);
        let mut bi: gdi::BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<gdi::BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = null_mut();
        let dib = gdi::CreateDIBSection(mem, &bi, gdi::DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let old = gdi::SelectObject(mem, dib);
        let len = (w * h * 4) as u32;

        let res = (|| -> Result<()> {
            if dib.is_null() || bits.is_null() {
                return Err(windows::core::Error::from_win32());
            }
            let capture = sound.and_then(|_| super::super::audio::Capture::start(c.rec_sound, c.rec_mic, &c.rec_mic_id));
            let mut ear = Ear { pieces: Vec::new(), written: 0, notes: Default::default() };
            let t0 = Instant::now();
            let t0q = super::super::audio::now_100ns();
            let mut held = Duration::ZERO;
            let mut last_ts = 0i64;
            let frame = Duration::from_nanos(1_000_000_000 / FPS as u64);
            let mut n: u32 = 0;
            loop {
                // Paused: no frames, and the time spent waiting is cut out of the film.
                if paused.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
                    let p = Instant::now();
                    std::thread::sleep(Duration::from_millis(30));
                    held += p.elapsed();
                    // (and what was heard meanwhile is cut out too)
                    if let Some(cap) = &capture {
                        ear.forget(cap);
                    }
                    continue;
                }
                let last = stop.load(Ordering::SeqCst);
                if last && paused.load(Ordering::SeqCst) {
                    // Stopped while paused: what is on the screen now was not meant to be
                    // recorded. The film ends with the frames it has.
                    break;
                }
                if fake {
                    let v = if super::super::audio::fake_flash(super::super::audio::now_100ns()) { 0xff } else { 0 };
                    std::ptr::write_bytes(bits as *mut u8, v, len as usize);
                // (a frame Windows did not give is left out, not written again as the last one)
                } else if gdi::BitBlt(mem, 0, 0, w, h, screen, x, y, gdi::SRCCOPY | gdi::CAPTUREBLT) == 0 {
                    if last {
                        break;
                    }
                    std::thread::sleep(frame);
                    continue;
                }
                if !fake {
                    crate::capture::draw_cursor(mem, x, y);
                }
                gdi::GdiFlush();
                first.store(true, Ordering::SeqCst);
                let ts = (t0.elapsed().saturating_sub(held).as_nanos() / 100) as i64;

                let buf = MFCreateMemoryBuffer(len)?;
                let mut p: *mut u8 = null_mut();
                buf.Lock(&mut p, None, None)?;
                std::ptr::copy_nonoverlapping(bits as *const u8, p, len as usize);
                buf.Unlock()?;
                buf.SetCurrentLength(len)?;
                let sample = MFCreateSample()?;
                sample.AddBuffer(&buf)?;
                sample.SetSampleTime(ts)?;
                sample.SetSampleDuration(10_000_000 / FPS as i64)?;
                writer.WriteSample(stream, &sample)?;
                last_ts = ts;
                // (the sound up to a little before now: what was heard until then has come)
                if let (Some(s), Some(cap)) = (sound, &capture) {
                    let now = super::super::audio::frame_of(super::super::audio::now_100ns(), t0q, (held.as_nanos() / 100) as u64);
                    ear.write_to(&writer, s, cap, t0q, &held, now - SOUND_LAG)?;
                }
                if last {
                    break;
                }

                // Sleep to the next frame; when the machine fell behind, skip the missed ones.
                n = n.max((t0.elapsed().as_nanos() / frame.as_nanos()) as u32) + 1;
                let next = frame * n;
                let now = t0.elapsed();
                if next > now {
                    std::thread::sleep(next - now);
                }
            }
            // The sound to the end of the last frame: what was heard last is waited for, then
            // the sources stop.
            if let (Some(s), Some(cap)) = (sound, capture) {
                std::thread::sleep(Duration::from_millis((SOUND_LAG * 1000 / super::super::audio::RATE as i64) as u64));
                let end = (last_ts + 10_000_000 / FPS as i64) * super::super::audio::RATE as i64 / 10_000_000;
                ear.write_to(&writer, s, &cap, t0q, &held, end)?;
                let sources = cap.sources.clone();
                cap.stop();
                ear.report(&sources, last_ts);
            }
            writer.Finalize()
        })();

        gdi::SelectObject(mem, old);
        if !dib.is_null() {
            gdi::DeleteObject(dib);
        }
        gdi::DeleteDC(mem);
        gdi::ReleaseDC(null_mut(), screen);
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A recording of a steady made-up tone that comes in packets of uneven length whose moments
    /// jitter as a real device's do (`SKYSHOT_REC_FAKE=tone`): the film's sound is the tone
    /// without a click, no sample doubled and none missing (placed each by its own moment, the
    /// packets overlapped and left gaps, heard as crackling, 17 Dec 2026). Run by hand,
    /// `cargo test --release -- --ignored a_steady_tone`.
    #[test]
    #[ignore]
    fn a_steady_tone_comes_out_without_a_click() {
        std::env::set_var("SKYSHOT_TESTS", "1");
        std::env::set_var("SKYSHOT_REC_FAKE", "tone");
        let path = std::env::temp_dir().join(format!("skyshot-tone-{}.mp4", std::process::id()));
        let (stop, paused, first) = (Arc::new(AtomicBool::new(false)), AtomicBool::new(false), AtomicBool::new(false));
        let s2 = stop.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(3000));
            s2.store(true, Ordering::SeqCst);
        });
        mf::record(0, 0, 320, 240, &path, &stop, &paused, &first).expect("recorded");
        t.join().unwrap();
        let (s, rate) = super::super::film::sound_samples(&path).expect("read back");
        let _ = std::fs::remove_file(&path);
        // (the part where the tone plays throughout: from 0.5 s to 0.3 s before the end)
        let (a, b) = (rate as usize / 2, s.len().saturating_sub(rate as usize * 3 / 10));
        assert!(b > a + rate as usize, "{} samples", s.len());
        let part = &s[a..b];
        let peak = part.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        // (a 440 Hz tone of 0.4 moves at most 0.023 from one sample to the next)
        let (i, jump) = part.windows(2).map(|w| (w[1] - w[0]).abs()).enumerate().fold((0, 0.0f32), |m, (i, d)| if d > m.1 { (i, d) } else { m });
        eprintln!("peak {peak:.3}, the largest step {jump:.4} at {:.3} s", (a + i) as f32 / rate as f32);
        assert!((0.3..0.5).contains(&peak), "the tone is {peak}");
        assert!(jump < 0.06, "a click of {jump} at {:.3} s", (a + i) as f32 / rate as f32);
    }

    /// A recording with sound, of a made-up screen and sound that flash together once a second
    /// (`SKYSHOT_REC_FAKE`), paused for 0.8 s in the middle: in the film each flash of the
    /// picture has its beep within a frame, before and after the pause. (A real recording of
    /// about five seconds: run by hand, `cargo test --release -- --ignored sound_stays`.)
    #[test]
    #[ignore]
    fn sound_stays_with_the_picture() {
        std::env::set_var("SKYSHOT_TESTS", "1");
        std::env::set_var("SKYSHOT_REC_FAKE", "1");
        let path = std::env::temp_dir().join(format!("skyshot-sound-{}.mp4", std::process::id()));
        let (stop, paused, first) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)), AtomicBool::new(false));
        let (s2, p2) = (stop.clone(), paused.clone());
        let t = std::thread::spawn(move || {
            let ms = |n| std::thread::sleep(std::time::Duration::from_millis(n));
            ms(1600);
            p2.store(true, Ordering::SeqCst);
            ms(800);
            p2.store(false, Ordering::SeqCst);
            ms(2600);
            s2.store(true, Ordering::SeqCst);
        });
        mf::record(0, 0, 320, 240, &path, &stop, &paused, &first).expect("recorded");
        t.join().unwrap();
        let (flashes, beeps) = super::super::film::flashes_and_beeps(&path).expect("read back");
        eprintln!("flashes {flashes:?}\nbeeps   {beeps:?}");
        // (about four seconds of film with a flash at each 0.3 s of the clock, one cut out by
        // the pause)
        assert!(flashes.len() >= 3, "{flashes:?}");
        assert_eq!(flashes.len(), beeps.len(), "flashes {flashes:?} beeps {beeps:?}");
        for (f, b) in flashes.iter().zip(&beeps) {
            assert!((f - b).abs() <= 40, "a flash at {f} ms, its beep at {b} ms");
        }
        // Trimmed (from just before the second flash to the end), the sound goes along and
        // stays with the picture.
        let cut = path.with_extension("cut.mp4");
        assert!(super::super::film::cut(&path, &cut, (flashes[1] - 200) as u64, 60_000), "trimmed");
        let (f2, b2) = super::super::film::flashes_and_beeps(&cut).expect("read back");
        let _ = std::fs::remove_file(&cut);
        let _ = std::fs::remove_file(&path);
        eprintln!("trimmed: flashes {f2:?}\n         beeps   {b2:?}");
        // (a trimmed film begins at a key frame, one a second: at or after the cut's start)
        assert!(!f2.is_empty() && f2.len() < flashes.len(), "{f2:?}");
        assert_eq!(f2.len(), b2.len(), "flashes {f2:?} beeps {b2:?}");
        for (f, b) in f2.iter().zip(&b2) {
            assert!((f - b).abs() <= 40, "trimmed: a flash at {f} ms, its beep at {b} ms");
        }
    }

    /// Not a test: pictures of a recording's stop for a look at the way back to the menu
    /// (`cargo test --release -- --ignored pictures_of_the_stop`), over a made-up screen
    /// (`SKYSHOT_SELFTEST_SCREEN`), into `SKYSHOT_STRIP_DIR`: the control saving, then leaving
    /// (`stop-ms.png`). `SKYSHOT_STRIP_AREA` is the area (l t r b), `SKYSHOT_STRIP_SCALE` the
    /// scale.
    #[test]
    #[ignore]
    fn pictures_of_the_stop() {
        let (Ok(f), Ok(dir)) = (std::env::var("SKYSHOT_SELFTEST_SCREEN"), std::env::var("SKYSHOT_STRIP_DIR")) else { return };
        let screen = output::decode_png(&std::fs::read(f).unwrap()).unwrap();
        let s: f32 = std::env::var("SKYSHOT_STRIP_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
        let a: Vec<i32> = std::env::var("SKYSHOT_STRIP_AREA").unwrap().split_whitespace().map(|v| v.parse().unwrap()).collect();
        let (l, t, r, b) = (a[0], a[1], a[2], a[3]);
        let (ww, wh) = (((recpill::PW + 2.0 * PM) * s).round() as i32, ((PH + 2.0 * PM) * s).round() as i32);
        let (px, py, _) = crate::ui::hand::place((l, t, r, b), (0, 0, screen.w as i32, screen.h as i32), ww, wh, true);
        // (a premultiplied picture laid over the screen at x, y)
        let lay = |img: &mut output::Image, buf: &[u8], x: i32, y: i32, w: i32, h: i32, alpha: u8| {
            for j in 0..h {
                for i in 0..w {
                    let (k, d) = (((j * w + i) * 4) as usize, (((y + j) * img.w as i32 + x + i) * 4) as usize);
                    let al = buf[k + 3] as u32 * alpha as u32 / 255;
                    for c in 0..3 {
                        img.px[d + c] = ((buf[k + c] as u32 * alpha as u32 / 255) + img.px[d + c] as u32 * (255 - al) / 255).min(255) as u8;
                    }
                }
            }
        };
        let g = (4.0 * s).ceil() as i32;
        let (w, h) = ((r - l) & !1, (b - t) & !1);
        let (fw, fh) = (w + 2 * g, h + 2 * g);
        let mut frame = vec![0u8; (fw * fh * 4) as usize];
        recpill::render_frame(&mut frame, fw, fh, g, w, h, s);
        for ms in [-1, 0, 40, 80, 120, 160] {
            let mut img = output::Image { w: screen.w, h: screen.h, px: screen.px.clone() };
            let mut pill = vec![0u8; (ww * wh * 4) as usize];
            if ms < 0 {
                // (Stop pressed: saving, the frame still there)
                lay(&mut img, &frame, l - g, t - g, fw, fh, 255);
                recpill::render(&mut pill, ww, wh, s, 0, false, false, true, None);
                lay(&mut img, &pill, px, py, ww, wh, 255);
            } else if ms < 160 {
                let alpha = count::pill_leave(&mut pill, ww, wh, s, ms as f32 / 1000.0 / LEAVE, false);
                lay(&mut img, &pill, px, py, ww, wh, alpha);
            }
            std::fs::write(format!("{dir}/stop{ms}.png"), output::encode_png(&img).unwrap()).unwrap();
        }
    }

    /// Where the system leaves the stop control out of captures it stands where it always did
    /// (under the area, above it, or inside at its bottom) and may flow out of the countdown.
    /// Where it does not, it never lies in the area in any frame of the recording: beside the
    /// area where there is room, and with none it does not show at all (R04: shown after the
    /// first frame, it was in every later one); and it does not flow out of the countdown
    /// across the area.
    #[test]
    fn a_stop_control_in_captures_is_never_in_a_frame() {
        let m = (0, 0, 1920, 1080);
        let (ww, wh) = (300, 60);
        // room below
        let p = plan((400, 300, 1000, 700), m, ww, wh, true, true);
        assert_eq!(p, Plan { pos: (550, 700), shown: true, intro: true });
        assert_eq!(plan((400, 300, 1000, 700), m, ww, wh, false, true), Plan { pos: (550, 700), shown: true, intro: false });
        // room above only
        assert_eq!(plan((400, 300, 1000, 1060), m, ww, wh, true, false).pos, (550, 240));
        // no room above or below: inside where left out; beside the area where not
        let tall = (400, 20, 1000, 1060);
        assert_eq!(plan(tall, m, ww, wh, true, false), Plan { pos: (550, 1000), shown: true, intro: false });
        let p = plan(tall, m, ww, wh, false, true);
        assert!(p.shown && !p.intro && p.pos.0 >= 1000, "{p:?}");
        // the whole screen, left out: inside at its bottom, as always
        assert!(plan((0, 0, 1920, 1080), m, ww, wh, true, true).shown);
        // the whole screen, in captures: not shown at all while it records
        let p = plan((0, 0, 1920, 1080), m, ww, wh, false, true);
        assert!(!p.shown && !p.intro, "{p:?}");
        let inside = |p: Plan, a: (i32, i32, i32, i32)| p.pos.0 < a.2 && p.pos.0 + ww > a.0 && p.pos.1 < a.3 && p.pos.1 + wh > a.1;
        // never in a frame of an area where the control is in captures
        for a in [(400, 300, 1000, 700), tall, (0, 0, 1920, 1080), (1700, 10, 1910, 1070), (5, 5, 300, 1075), (2, 2, 1918, 1078)] {
            let p = plan(a, m, ww, wh, false, true);
            assert!(!(p.shown && inside(p, a)), "{a:?}: {p:?}");
        }
        // the tip that says how to stop it fits the tray's 127 characters
        assert!(UNSEEN_TIP.encode_utf16().count() < 128);
    }

    /// Pause held down is firmer than pointed at until it is let go, then eases back to its
    /// hover in 90 ms; the glyph crosses over in 90 ms; with less motion all at once.
    #[test]
    fn the_control_eases_its_glyph_and_holds_a_press() {
        use crate::ui::anim::{test_clock, test_reduced, Press};
        test_clock(Some(10_000_000));
        let mut press: Press<Button> = Press::new();
        press.down(Some(Button::Pause));
        let held = look_of(1.0, [1.0, 0.0, 0.0, 0.0], &press);
        assert!(held.lit[0] > 1.0 && held.lit[1] == 0.0, "{held:?}");
        press.release();
        test_clock(Some(10_000_000 + 100_000));
        assert_eq!(look_of(1.0, [1.0, 0.0, 0.0, 0.0], &press).lit, [1.0, 0.0], "back to its hover");
        let mut swap = 0.0;
        assert!(crate::ui::anim::approach(&mut swap, 1.0, 0.045, recpill::GLYPH_S));
        assert!((swap - 0.5).abs() < 0.01);
        test_reduced(Some(true));
        let mut swap = 0.0;
        assert!(!crate::ui::anim::approach(&mut swap, 1.0, 0.001, recpill::GLYPH_S));
        assert_eq!(swap, 1.0);
        test_reduced(None);
        test_clock(None);
    }
}
