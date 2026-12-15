//! A window's arrival: it fades in and rises a little (docs/DESIGN.md, "Motion"). The panel,
//! the history, Devices and the update window share this; Settings and the welcome have the
//! same motion in their own frame loop.

use crate::ui::anim;
use std::time::Instant;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, SystemParametersInfoW};

/// The timer that asks for frames while a window arrives. Its window draws itself on it.
pub const T_FADE: usize = 0xFADE;

/// Asks Windows whether less motion is wanted, and tells everything that moves. Before any
/// window shows: the capture overlay too (its first opening used to move whatever was set,
/// until Settings or the panel had been opened once).
pub fn sample_motion() {
    // (unit tests do not take this computer's setting: on a server without animations it
    // turned motion off for every test running beside, and those that play failed)
    if cfg!(test) {
        return;
    }
    let mut on: i32 = 1;
    unsafe {
        SystemParametersInfoW(0x1042 /* SPI_GETCLIENTAREAANIMATION */, 0, &mut on as *mut i32 as *mut _, 0);
    }
    anim::set_reduced(on == 0);
}

pub struct Fade {
    start: Instant,
    done: bool,
}

impl Fade {
    /// A window that is about to show.
    pub fn new() -> Fade {
        sample_motion();
        Fade { start: Instant::now(), done: false }
    }

    /// A picture that is only drawn, not shown (the test renders).
    pub fn done() -> Fade {
        Fade { start: Instant::now(), done: true }
    }

    /// How opaque the window is now and how many pixels lower it still stands. Keeps the
    /// frame timer on the window while it is on its way.
    pub fn step(&mut self, hwnd: HWND, s: f32) -> (u8, i32) {
        if self.done || hwnd.is_null() {
            return (255, 0);
        }
        let t = anim::progress(self.start.elapsed().as_secs_f32(), anim::ARRIVE_S);
        unsafe {
            if t >= 1.0 {
                self.done = true;
                KillTimer(hwnd, T_FADE);
                return (255, 0);
            }
            SetTimer(hwnd, T_FADE, 15, None);
        }
        let a = anim::ease_out(t);
        ((a * 255.0) as u8, ((1.0 - a) * anim::RISE * s) as i32)
    }
}

impl Fade {
    /// How opaque the arrival has the window at this moment (0 to 255), without asking for
    /// frames: where a window that goes starts its way out from.
    pub fn alpha_now(&self) -> u8 {
        if self.done {
            return 255;
        }
        (anim::ease_out(anim::progress(self.start.elapsed().as_secs_f32(), anim::ARRIVE_S)) * 255.0) as u8
    }
}

// ---------------------------------------------------------------- the way out

/// How long a window takes to go when the user closes it (docs/DESIGN.md, "Motion": 110 ms
/// out, the arrival's 160 in reverse, quicker).
pub const OUT_S: f32 = anim::LEAVE_S;

/// A window on its way out: its last picture, fading.
struct Ghost {
    hwnd: HWND,
    layer: super::layer::Layer,
    x: i32,
    y: i32,
    from: u8,
    at: Instant,
}

thread_local! {
    static GHOSTS: std::cell::RefCell<Vec<Ghost>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The thread's timer that draws them (none while there is none).
    static GHOST_TIMER: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How opaque a window that began to go `t` seconds ago from `from` is now; None once gone.
pub fn out_alpha(from: u8, t: f32) -> Option<u8> {
    if t >= OUT_S {
        return None;
    }
    Some((from as f32 * (1.0 - anim::ease_out(t / OUT_S))).round() as u8)
}

/// Lets a window the user closed go: rather than vanish in one frame, it fades from `alpha`
/// (as it shows now) to nothing over `OUT_S`, its last picture (`layer`) at (x, y), and is then
/// destroyed. Clicks go through it at once, and it never takes the keyboard back. It is never
/// in a picture of the screen, whichever thread takes it: Windows leaves it out of captures
/// from the moment it starts to go (a Whole page is taken on a thread of its own, where `hush`
/// cannot reach it), and where Windows will not, it goes at once. With less motion, or with
/// nothing showing, it goes at once.
pub fn fade_out(hwnd: HWND, layer: super::layer::Layer, x: i32, y: i32, alpha: u8) {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    if hwnd.is_null() {
        return;
    }
    unsafe {
        if anim::reduced() || alpha == 0 || IsWindowVisible(hwnd) == 0 || cfg!(test) {
            DestroyWindow(hwnd);
            return;
        }
    }
    linger(hwnd, layer, x, y, alpha);
}

/// The way out itself, for a window that shows (`fade_out`): kept out of captures first, or
/// destroyed at once when Windows will not (before Windows 10 2004, or a refusal). True when
/// it lingers, fading.
fn linger(hwnd: HWND, layer: super::layer::Layer, x: i32, y: i32, alpha: u8) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    if !super::count::left_out(hwnd) {
        unsafe { DestroyWindow(hwnd) };
        return false;
    }
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE) as isize);
        // (its own frames end: only its alpha changes from here)
        KillTimer(hwnd, T_FADE);
    }
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).push(hwnd as isize);
    GHOSTS.with(|g| g.borrow_mut().push(Ghost { hwnd, layer, x, y, from: alpha, at: Instant::now() }));
    if GHOST_TIMER.get() == 0 {
        let id = unsafe { SetTimer(std::ptr::null_mut(), 0, 15, Some(ghost_tick)) };
        GHOST_TIMER.set(id);
    }
    true
}

/// Every window on its way out, of every thread (as numbers: a window is not Send). Each is
/// kept out of captures (`linger`); a capture on another thread flushes the screen once while
/// any is there (`elsewhere`), so that one which only just started to go is already left out.
static LIVE: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());

fn forget(hwnd: HWND) {
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).retain(|h| *h != hwnd as isize);
}

/// (any thread) Whether a window is on its way out anywhere. Each is left out of captures.
pub fn elsewhere() -> bool {
    !LIVE.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

/// (any thread) Whether every window on its way out is left out of captures by Windows.
#[cfg(test)]
fn all_kept_out() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).iter().all(|h| {
        let mut has = 0u32;
        unsafe { GetWindowDisplayAffinity(*h as HWND, &mut has) != 0 && has == WDA_EXCLUDEFROMCAPTURE }
    })
}

/// Whether this thread still has a window on its way out: a window that runs its own message
/// loop (the installer's) keeps it going until the fade has ended.
pub fn lingering() -> bool {
    GHOSTS.with(|g| g.try_borrow().map(|g| !g.is_empty()).unwrap_or(true))
}

unsafe extern "system" fn ghost_tick(_: HWND, _: u32, _: usize, _: u32) {
    let gone: Vec<HWND> = GHOSTS.with(|g| {
        let Ok(mut g) = g.try_borrow_mut() else { return Vec::new() };
        let mut gone = Vec::new();
        g.retain(|x| match out_alpha(x.from, x.at.elapsed().as_secs_f32()) {
            Some(a) => {
                x.layer.present(x.hwnd, x.x, x.y, a);
                true
            }
            None => {
                gone.push(x.hwnd);
                false
            }
        });
        gone
    });
    for h in gone {
        forget(h);
        windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(h);
    }
    stop_if_none();
}

fn stop_if_none() {
    let none = GHOSTS.with(|g| g.try_borrow().map(|g| g.is_empty()).unwrap_or(false));
    let id = GHOST_TIMER.get();
    if none && id != 0 {
        unsafe { KillTimer(std::ptr::null_mut(), id) };
        GHOST_TIMER.set(0);
    }
}

/// (before the screen is taken, or a window's glass) Every window of this thread still on its
/// way out goes at once (those of another thread are left out of captures: `linger`). True when there was one (the caller waits for the screen to be put together).
pub fn hush() -> bool {
    let all: Vec<Ghost> = GHOSTS.with(|g| g.try_borrow_mut().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default());
    let any = !all.is_empty();
    for x in all {
        forget(x.hwnd);
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(x.hwnd) };
    }
    stop_if_none();
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The way out: from where the window is, fast at first, gone by 110 ms.
    #[test]
    fn a_window_goes_in_110_ms_from_where_it_is() {
        assert_eq!(out_alpha(255, 0.0), Some(255));
        assert_eq!(out_alpha(200, 0.0), Some(200));
        let half = out_alpha(255, OUT_S / 2.0).unwrap();
        assert!(half < 64, "eased out: most of the way in the first half ({half})");
        let mut last = 255;
        for i in 1..11 {
            let a = out_alpha(255, i as f32 * 0.01).unwrap();
            assert!(a <= last);
            last = a;
        }
        assert_eq!(out_alpha(255, OUT_S), None);
        assert!(OUT_S < 0.16, "quicker than the arrival");
        // (nothing to fade: no ghost, no timer)
        assert!(!hush());
        assert_eq!(GHOST_TIMER.get(), 0);
    }

    /// A Whole page is taken on a thread of its own, where `hush` finds no window fading: every
    /// window on its way out is left out of captures by Windows from its first frame out, seen
    /// from that other thread, and one Windows will not leave out goes at once.
    #[test]
    fn a_capture_on_another_thread_never_has_a_window_fading_out() {
        use std::sync::mpsc::channel;
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let can = super::super::menucap::leaves_out_of_captures(super::super::menucap::windows_build());
        let make = || unsafe {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.as_ptr(), std::ptr::null(), WS_POPUP, 0, 0, 4, 4, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            assert!(!hwnd.is_null());
            hwnd
        };
        let (said, heard) = channel::<isize>();
        let (go, wait) = channel::<()>();
        // (the thread of the windows: the main thread of the program)
        let ui = std::thread::spawn(move || {
            let hwnd = make();
            let lingers = linger(hwnd, super::super::layer::Layer::new(4, 4).unwrap(), 0, 0, 200);
            assert_eq!(lingers, can);
            assert_eq!(unsafe { IsWindow(hwnd) } != 0, can, "one Windows does not leave out goes at once");
            said.send(hwnd as isize).unwrap();
            wait.recv().unwrap();
            assert_eq!(hush(), can);
            assert_eq!(unsafe { IsWindow(hwnd) }, 0);
            // Windows refuses: the window goes at once, never fading in a picture
            super::super::count::REFUSE.with(|r| r.set(true));
            let other = make();
            assert!(!linger(other, super::super::layer::Layer::new(4, 4).unwrap(), 0, 0, 200));
            super::super::count::REFUSE.with(|r| r.set(false));
            assert_eq!(unsafe { IsWindow(other) }, 0);
            assert!(!lingering());
            hwnd as isize
        });
        // (the capture's thread)
        let hwnd = heard.recv().unwrap();
        assert!(!hush(), "this thread's hush cannot reach it");
        if can {
            assert!(elsewhere(), "the capture knows a window is on its way out");
            let mut has = 0u32;
            unsafe { GetWindowDisplayAffinity(hwnd as HWND, &mut has) };
            assert_eq!(has, WDA_EXCLUDEFROMCAPTURE, "left out of every capture, from any thread");
        }
        assert!(all_kept_out());
        go.send(()).unwrap();
        let gone = ui.join().unwrap();
        assert!(!LIVE.lock().unwrap().contains(&gone));
    }
}
