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
        let t = anim::progress(self.start.elapsed().as_secs_f32(), 0.16);
        unsafe {
            if t >= 1.0 {
                self.done = true;
                KillTimer(hwnd, T_FADE);
                return (255, 0);
            }
            SetTimer(hwnd, T_FADE, 15, None);
        }
        let a = anim::ease_out(t);
        ((a * 255.0) as u8, ((1.0 - a) * 8.0 * s) as i32)
    }
}
