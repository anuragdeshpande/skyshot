//! How lit a window's buttons are, kept with its picture (the audit's W15): the one under the
//! pointer fades in over `anim::HOVER_IN`, the one it left fades out over `anim::HOVER_OUT`,
//! and one held down shows at once firmer than any hover and eases back when let go
//! (`anim::Press`). The drawing tells it each frame what the pointer is on (`see`); a host
//! only says when a button goes down and up. Without frames (`animate` false) or with less
//! motion, everything is where it ends at once.

use crate::ui::anim::{self, Leave, Press};
use std::cell::Cell;
use std::time::Instant;

pub struct Lit<T: Copy + PartialEq> {
    /// What the pointer is on and since when.
    hot: Cell<(Option<T>, Option<Instant>)>,
    left: Cell<Leave<T>>,
    press: Cell<Press<T>>,
}

impl<T: Copy + PartialEq> Clone for Lit<T> {
    fn clone(&self) -> Self {
        Lit { hot: Cell::new(self.hot.get()), left: Cell::new(self.left.get()), press: Cell::new(self.press.get()) }
    }
}

impl<T: Copy + PartialEq> Default for Lit<T> {
    fn default() -> Self {
        Lit::new()
    }
}

impl<T: Copy + PartialEq> Lit<T> {
    pub const fn new() -> Lit<T> {
        Lit { hot: Cell::new((None, None)), left: Cell::new(Leave::new()), press: Cell::new(Press::new()) }
    }

    fn hot_a(&self, animate: bool) -> f32 {
        match self.hot.get() {
            (Some(_), Some(at)) if animate => anim::progress(anim::since(at).as_secs_f32(), anim::HOVER_IN),
            _ => 1.0,
        }
    }

    /// What the pointer is on at this frame (from the drawing, once a frame).
    pub fn see(&self, hover: Option<T>, animate: bool) {
        let (was, _) = self.hot.get();
        let mut left = self.left.get();
        left.track(was, self.hot_a(animate));
        if hover != was {
            self.hot.set((hover, Some(anim::now())));
            left.track(hover, 0.0);
        }
        self.left.set(left);
    }

    /// How lit `item` is as hover, 0 to 1: fading in under the pointer, fading out once left.
    pub fn of(&self, item: T, animate: bool) -> f32 {
        if self.hot.get().0 == Some(item) {
            self.hot_a(animate)
        } else if animate {
            self.left.get().of(item)
        } else {
            0.0
        }
    }

    /// How pressed `item` looks, 0 to 1.
    pub fn down(&self, item: T) -> f32 {
        self.press.get().of(item)
    }

    /// How lit `item`'s tile is with its hover and its press (`anim::lit`: up to 1.5).
    pub fn tile(&self, item: T, animate: bool) -> f32 {
        anim::lit(self.of(item, animate), self.down(item))
    }

    /// A button goes down (None: nothing to press there).
    pub fn press(&self, item: Option<T>) {
        let mut p = self.press.get();
        p.down(item);
        self.press.set(p);
    }

    /// Whether a button is held down now.
    pub fn down_any(&self) -> bool {
        self.press.get().held().is_some()
    }

    /// The button is let go, or the press given up: it eases back.
    pub fn release(&self) {
        let mut p = self.press.get();
        p.release();
        self.press.set(p);
    }

    /// Something still fades or eases back: the window asks for frames.
    pub fn busy(&self, animate: bool) -> bool {
        animate && ((self.hot.get().0.is_some() && self.hot_a(true) < 1.0) || self.left.get().busy() || self.press.get().busy())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_lights_in_90_ms_fades_out_in_120_and_a_press_is_firmer() {
        anim::test_clock(Some(10_000_000));
        let l: Lit<u8> = Lit::new();
        l.see(Some(1), true);
        assert_eq!(l.of(1, true), 0.0, "it starts unlit");
        assert!(l.busy(true));
        anim::test_clock(Some(10_045_000));
        l.see(Some(1), true);
        assert!((l.of(1, true) - 0.5).abs() < 0.01);
        anim::test_clock(Some(10_100_000));
        l.see(Some(1), true);
        assert_eq!(l.of(1, true), 1.0);
        assert!(!l.busy(true));
        // pressed: firmer than the hover at once, back in 90 ms after it is let go
        l.press(Some(1));
        assert!((l.tile(1, true) - 1.5).abs() < 1e-6);
        l.release();
        anim::test_clock(Some(10_200_000));
        assert_eq!(l.tile(1, true), 1.0);
        // left: it fades out while the next fades in
        l.see(Some(2), true);
        assert!((l.of(1, true) - 1.0).abs() < 1e-3);
        assert_eq!(l.of(2, true), 0.0);
        anim::test_clock(Some(10_260_000));
        l.see(Some(2), true);
        assert!((l.of(1, true) - 0.5).abs() < 0.01);
        anim::test_clock(Some(10_330_000));
        l.see(Some(2), true);
        assert_eq!(l.of(1, true), 0.0);
        assert!(!l.busy(true));
        // without frames: lit at once, nothing lingers
        l.see(Some(1), false);
        assert_eq!(l.of(1, false), 1.0);
        assert_eq!(l.of(2, false), 0.0);
        assert!(!l.busy(false));
        anim::test_clock(None);
    }
}
