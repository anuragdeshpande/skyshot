//! How lit a window's buttons are, kept with its picture (the audit's W15): the one under the
//! pointer fades in over `anim::HOVER_IN`, the one it left fades out over `anim::HOVER_OUT`,
//! and one held down shows at once firmer than any hover and eases back when let go
//! (`anim::Press`). The drawing tells it each frame what the pointer is on (`see`); a host
//! only says when a button goes down and up. Without frames (`animate` false) or with less
//! motion, everything is where it ends at once.

use crate::ui::anim;
use std::cell::Cell;

/// One window's buttons under the pointer (DESIGN "Motion": 90 ms): the one pointed at fades
/// in over `anim::HOVER_IN`, the one left fades out over `anim::HOVER_OUT` (`anim::Leave`), and
/// one held down is firmer at once, easing back when let go (`anim::Press`). The panel, Devices
/// and the list to pick from keep one each in their shared drawing, so that every system's
/// window gets it by drawing; only the press needs the window to say when the button goes down
/// and up.
#[derive(Clone, Copy)]
pub struct Hot<T: Copy + PartialEq> {
    item: Option<T>,
    since: Option<std::time::Instant>,
    leave: anim::Leave<T>,
    press: anim::Press<T>,
}

impl<T: Copy + PartialEq> Hot<T> {
    pub const fn new() -> Hot<T> {
        Hot { item: None, since: None, leave: anim::Leave::new(), press: anim::Press::new() }
    }

    /// What the pointer is on at this frame.
    pub fn track(&mut self, item: Option<T>) {
        if item != self.item {
            // (what comes back under the pointer goes on from as lit as its fading left it)
            let from = item.map(|i| self.leave.of(i)).unwrap_or(0.0);
            let now = anim::now();
            self.item = item;
            self.since = Some(now.checked_sub(std::time::Duration::from_secs_f32(from * anim::HOVER_IN)).unwrap_or(now));
        }
        self.leave.track(self.item, self.in_a());
    }

    fn in_a(&self) -> f32 {
        match (self.item, self.since) {
            (Some(_), Some(t)) => anim::progress(anim::since(t).as_secs_f32(), anim::HOVER_IN),
            (Some(_), None) => 1.0,
            _ => 0.0,
        }
    }

    /// What the pointer is on.
    pub fn item(&self) -> Option<T> {
        self.item
    }

    /// What is held down now, if anything.
    pub fn held(&self) -> Option<T> {
        self.press.held()
    }

    /// How lit `item` is by its hover alone, 0 to 1.
    pub fn hover(&self, item: T) -> f32 {
        if self.item == Some(item) { self.in_a() } else { self.leave.of(item) }
    }

    /// How pressed `item` looks, 0 to 1 (held down but with the pointer gone off it: not, as
    /// letting go there does nothing).
    pub fn down_of(&self, item: T) -> f32 {
        if self.press.held() == Some(item) && self.item != Some(item) { 0.0 } else { self.press.of(item) }
    }

    /// How lit `item` is: 0 to 1 by its hover, up to 1.5 held down (`anim::lit`).
    pub fn of(&self, item: T) -> f32 {
        anim::lit(self.hover(item), self.down_of(item))
    }

    /// The button goes down (`None`: nothing pressable there).
    pub fn down(&mut self, item: Option<T>) {
        self.press.down(item);
    }

    /// The button is let go, or the press given up (the pointer left the window).
    pub fn up(&mut self) {
        self.press.release();
    }

    /// Still fading or easing back.
    pub fn busy(&self) -> bool {
        (self.item.is_some() && self.in_a() < 1.0) || self.leave.busy() || self.press.busy()
    }
}

/// `Hot` kept inside a view that is drawn through `&View` (Print, Trim), and that may be drawn
/// without frames (`animate` false: everything where it ends at once).
pub struct Lit<T: Copy + PartialEq> {
    hot: Cell<Hot<T>>,
}

impl<T: Copy + PartialEq> Clone for Lit<T> {
    fn clone(&self) -> Self {
        Lit { hot: Cell::new(self.hot.get()) }
    }
}

impl<T: Copy + PartialEq> Default for Lit<T> {
    fn default() -> Self {
        Lit::new()
    }
}

impl<T: Copy + PartialEq> Lit<T> {
    pub const fn new() -> Lit<T> {
        Lit { hot: Cell::new(Hot::new()) }
    }

    fn with<R>(&self, f: impl FnOnce(&mut Hot<T>) -> R) -> R {
        let mut h = self.hot.get();
        let r = f(&mut h);
        self.hot.set(h);
        r
    }

    /// What the pointer is on at this frame (from the drawing, once a frame).
    pub fn see(&self, hover: Option<T>, _animate: bool) {
        self.with(|h| h.track(hover));
    }

    /// How lit `item` is as hover, 0 to 1: fading in under the pointer, fading out once left.
    pub fn of(&self, item: T, animate: bool) -> f32 {
        let h = self.hot.get();
        match (animate, h.item() == Some(item)) {
            (true, _) => h.hover(item),
            (false, true) => 1.0,
            (false, false) => 0.0,
        }
    }

    /// How pressed `item` looks, 0 to 1.
    pub fn down(&self, item: T) -> f32 {
        self.hot.get().down_of(item)
    }

    /// How lit `item`'s tile is with its hover and its press (`anim::lit`: up to 1.5).
    pub fn tile(&self, item: T, animate: bool) -> f32 {
        anim::lit(self.of(item, animate), self.down(item))
    }

    /// A button goes down (None: nothing to press there).
    pub fn press(&self, item: Option<T>) {
        self.with(|h| h.down(item));
    }

    /// Whether a button is held down now.
    pub fn down_any(&self) -> bool {
        self.hot.get().held().is_some()
    }

    /// The button is let go, or the press given up: it eases back.
    pub fn release(&self) {
        self.with(|h| h.up());
    }

    /// Something still fades or eases back: the window asks for frames.
    pub fn busy(&self, animate: bool) -> bool {
        animate && self.hot.get().busy()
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

    #[test]
    fn a_button_the_pointer_comes_back_to_goes_on_from_as_lit_as_it_was() {
        anim::test_clock(Some(20_000_000));
        let mut h: Hot<u8> = Hot::new();
        h.track(Some(1));
        anim::test_clock(Some(20_100_000));
        h.track(Some(1));
        h.track(Some(2));
        anim::test_clock(Some(20_060_000 + 100_000));
        h.track(Some(2));
        let left = h.hover(1);
        assert!((left - 0.5).abs() < 0.01, "{left}");
        h.track(Some(1));
        assert!((h.hover(1) - left).abs() < 0.02, "no jump back to unlit: {}", h.hover(1));
        anim::test_clock(None);
    }
}
