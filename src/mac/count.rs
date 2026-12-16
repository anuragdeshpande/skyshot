//! The small see-through windows a countdown is shown in while the screen is live
//! (ui/count.rs), and the thin ones along the edges of an area, as src/win/count.rs has them on
//! Windows: above the overlay, never taking the keyboard nor bringing Skyshot forward with a
//! click (a non-activating panel that refuses to be key), and left out of every capture: their
//! sharing type is none, and Skyshot's own captures leave them out by their numbers besides
//! (`Surface::hide_from_capture`). The sharing type is an old way Apple says not to rely on,
//! so they are also taken off the screen before the area is taken at zero, and a recording
//! that follows a countdown leaves the whole of Skyshot out of its film (rec.rs).

use super::capture::{self, Screen};
use super::surface::{Kind, Surface, LEVEL_OVERLAY, NONACTIVATING};
use crate::ui::overlay::R;
use objc2::msg_send;
use objc2::runtime::AnyObject;
use objc2_foundation::NSRect;

/// Over the overlay's own window: the countdown's shape grows back into the menu over it.
const LEVEL_COUNT: isize = LEVEL_OVERLAY + 1;

/// One such window with its picture.
pub struct Pane {
    surface: Option<Surface>,
    /// Where it stands, in the overlay's pixels (none until first shown).
    pub at: Option<R>,
    shown: bool,
    /// The mouse goes through it.
    through: bool,
}

impl Pane {
    /// A window that is not shown yet, `i` of the countdown's (0: its shape), with `scale`
    /// pixels to the point. `through`: the mouse goes through it.
    pub fn new(i: u8, scale: f64, through: bool) -> Pane {
        let surface = Surface::new_styled(Kind::Count(i), 0.0, 0.0, 1.0, 1.0, scale, LEVEL_COUNT, false, false, NONACTIVATING);
        if let Some(s) = &surface {
            s.hide_from_capture();
            unsafe {
                let _: () = msg_send![&*s.win, setIgnoresMouseEvents: through];
            }
        }
        Pane { surface, at: None, shown: false, through }
    }

    /// Shows the picture `paint` draws (premultiplied BGRA, the size of `r`) at `r`, in the
    /// pixels of the overlay that covers `screen`.
    pub fn show(&mut self, screen: &Screen, r: R, paint: impl FnOnce(&mut [u8])) {
        self.show_at((screen.x, screen.y), screen.scale, r, paint);
    }

    /// Shows the picture `paint` draws at `r` in a virtual overlay canvas whose top-left is
    /// `origin` (points) and pixel density is `scale`.
    pub fn show_at(&mut self, origin: (f64, f64), scale: f64, r: R, paint: impl FnOnce(&mut [u8])) {
        if r.w() <= 0 || r.h() <= 0 {
            self.hide();
            return;
        }
        let Some(s) = self.surface.as_mut() else { return };
        let k = scale;
        if self.at != Some(r) {
            s.resize(origin.0 + r.l as f64 / k, origin.1 + r.t as f64 / k, r.w() as f64 / k, r.h() as f64 / k);
            self.at = Some(r);
        }
        if (s.w, s.h) == (r.w(), r.h()) {
            paint(&mut s.buf);
        } else {
            // (the window's pixels came out one off the picture's by rounding: the picture is
            // drawn at its own size and laid in row by row, rather than drawn skewed)
            let mut tmp = vec![0u8; (r.w() * r.h() * 4) as usize];
            paint(&mut tmp);
            s.buf.fill(0);
            let (cw, ch, sw, rw) = (r.w().min(s.w) as usize * 4, r.h().min(s.h) as usize, s.w as usize * 4, r.w() as usize * 4);
            for y in 0..ch {
                s.buf[y * sw..y * sw + cw].copy_from_slice(&tmp[y * rw..y * rw + cw]);
            }
        }
        s.invalidate(None);
        if !self.shown {
            self.shown = true;
            s.show(false);
        }
    }

    pub fn hide(&mut self) {
        if !self.shown {
            return;
        }
        self.shown = false;
        if let Some(s) = &self.surface {
            unsafe {
                let _: () = msg_send![&*s.win, orderOut: std::ptr::null::<AnyObject>()];
            }
        }
    }

    /// Whether the mouse goes through it from now on.
    pub fn pass(&mut self, through: bool) {
        if self.through == through {
            return;
        }
        self.through = through;
        if let Some(s) = &self.surface {
            unsafe {
                let _: () = msg_send![&*s.win, setIgnoresMouseEvents: through];
            }
        }
    }

    /// Copies its picture to the screen (its view's draw event).
    pub fn blit(&self, dirty: NSRect) {
        if let Some(s) = &self.surface {
            s.blit(dirty);
        }
    }

    /// For the live test: its window's sharing type (0: none), whether it is the key window,
    /// whether Skyshot's own captures leave it out, whether it is on the screen, and whether
    /// the mouse goes through it. None when the window could not be made.
    pub fn state(&self) -> Option<(usize, bool, bool, bool, bool)> {
        let s = self.surface.as_ref()?;
        unsafe {
            let sharing: usize = msg_send![&*s.win, sharingType];
            let key: bool = msg_send![&*s.win, isKeyWindow];
            let visible: bool = msg_send![&*s.win, isVisible];
            let ignores: bool = msg_send![&*s.win, ignoresMouseEvents];
            Some((sharing, key, capture::kept_out_of_captures(s.number() as u32), visible, ignores))
        }
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        if let Some(s) = self.surface.take() {
            s.close();
        }
    }
}
