//! The sign that something was done (ui/signal.rs: a pulse, a chip with a word, the quiet
//! click) on a Mac, as on Windows (win/signal.rs): when it may show, how it goes before the
//! screen is taken, and the small chip near the corner that says text came from another
//! computer of the group.
//!
//! It is never in a screenshot or a recording: none is shown while the overlay, a recording or
//! a scrolling capture is under way (`may_show`), every one still showing goes before the
//! screen is taken (`hush`, from `capture::capture_screen` and `capture_window`), and the
//! chip's own window is kept out of captures (where macOS would not keep it out, it is not
//! shown at all).

use super::capture;
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT, NONACTIVATING};
use crate::ui::signal::{self, CHIP_H};
use std::cell::RefCell;
use std::time::Instant;

/// Whether a sign may show now: not while the capture overlay is open, a recording or a
/// scrolling capture runs (it would be in the picture).
pub fn may_show() -> bool {
    !(super::rec::active() || super::scroll::active() || super::overlay::is_open())
}

/// (main thread, before the screen is taken) Every sign that still shows goes at once, and the
/// screen is put together without it. True when there was one.
pub fn hush() -> bool {
    // (windows still on their way out go too: fade.rs)
    let mut any = super::fade::end_all();
    any |= super::history::hush();
    any |= super::pin::hush();
    any |= close_chip();
    if any {
        // (a moment for the window server to show the screen without them)
        std::thread::sleep(std::time::Duration::from_millis(34));
    }
    any
}

/// The chip near the corner: its window, where the chip's middle is in it (pixels), what it
/// says, and since when.
struct ChipWin {
    surface: Surface,
    mid: (f32, f32),
    word: String,
    /// How long it stays, in seconds (`signal::CHIP_S`, or `NOTICE_S` near the corner).
    total: f32,
    at: Instant,
}

thread_local! {
    static CHIP: RefCell<Option<ChipWin>> = const { RefCell::new(None) };
}

/// Shows a chip with `word` ("Text from Zoran's PC") near the bottom right corner of the screen
/// the pointer is on, where the capture's card stands; it shows and fades by itself
/// (`signal::CHIP_S`). Nothing when a sign may not show, or the window would be in captures.
pub fn chip_near_corner(word: &str) {
    close_chip();
    if !may_show() {
        return;
    }
    let (mx, my) = capture::mouse();
    let Some(screen) = capture::screen_at(mx, my) else { return };
    let (vx, vy, vw, vh) = screen.visible;
    let (cw, _) = signal::chip_size(word, 1.0);
    let edge = crate::ui::thumb::EDGE as f64;
    // (the chip's middle, in points on the screen)
    let (cx, cy) = (vx + vw - edge - cw as f64 / 2.0, vy + vh - edge - CHIP_H as f64 / 2.0);
    show_chip(word, cx, cy, screen.scale, signal::NOTICE_S);
}

/// Shows a chip with `word` ("Copied") for something done at (x, y) on the screen, in points:
/// just above that point (`signal::chip_above`), on its screen. As on Windows
/// (win/signal.rs `chip_at`): it shows and fades by itself, takes no clicks and is never in a
/// capture.
pub fn chip_at(word: &str, x: f64, y: f64) {
    close_chip();
    if !may_show() {
        return;
    }
    let Some(screen) = capture::screen_at(x, y) else { return };
    let (vx, vy, vw, vh) = screen.visible;
    // (beside the pointer's arrow, where it is still: `signal::chip_by`, as on Windows)
    let (cx, cy) = signal::chip_by(word, x as f32, y as f32, [vx as f32, vy as f32, vw as f32, vh as f32], 1.0);
    show_chip(word, cx as f64, cy as f64, screen.scale, signal::CHIP_S);
}

/// The chip beside the pointer where it is now (the history's row, a pin's Copy).
pub fn chip_by_pointer(word: &str) {
    let (x, y) = capture::mouse();
    chip_at(word, x, y);
}

/// The chip's window, its middle at (cx, cy) on the screen in points, on a screen of `scale`.
fn show_chip(word: &str, cx: f64, cy: f64, scale: f64, total: f32) {
    let s = scale as f32;
    let [bx, by, bw, bh] = signal::chip_bounds(word, cx as f32, cy as f32, 1.0);
    let (x, y, w, h) = ((bx as f64).floor(), (by as f64).floor(), (bw as f64).ceil() + 2.0, (bh as f64).ceil() + 2.0);
    let Some(surface) = Surface::new_styled(Kind::Signal, x, y, w, h, scale, LEVEL_FLOAT, false, false, NONACTIVATING) else { return };
    surface.click_through();
    surface.hide_from_capture();
    if !super::fly::kept_out(&surface) {
        surface.close();
        return;
    }
    let mid = (((cx - x) * s as f64) as f32, ((cy - y) * s as f64) as f32);
    let mut c = ChipWin { surface, mid, word: word.to_string(), total, at: crate::ui::anim::now() };
    c.frame();
    c.surface.show(false);
    CHIP.with(|g| *g.borrow_mut() = Some(c));
    super::start_timer(super::Timer::Signal, 1.0 / 60.0);
}

impl ChipWin {
    /// Draws the chip as it is now; false once it is over.
    fn frame(&mut self) -> bool {
        let t = signal::stretched(crate::ui::anim::since(self.at).as_secs_f32(), self.total);
        let (lw, lh) = (self.surface.w, self.surface.h);
        let s = self.surface.scale as f32;
        self.surface.buf.fill(0);
        signal::draw_chip(&mut self.surface.buf, lw, lh, self.mid.0, self.mid.1, &self.word, s, t);
        self.surface.invalidate(None);
        signal::busy(t)
    }
}

/// Takes the chip away; true when there was one.
fn close_chip() -> bool {
    let Some(c) = CHIP.with(|g| g.try_borrow_mut().ok().and_then(|mut g| g.take())) else { return false };
    c.surface.close();
    true
}

/// The frames of the chip near the corner and of the signs on pinned pictures
/// (`Timer::Signal`); it stops once none moves.
pub fn frame() {
    let chip = CHIP.with(|g| g.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(|c| c.frame())));
    if chip == Some(false) {
        close_chip();
    }
    let pins = super::pin::sign_frames();
    if chip != Some(true) && !pins {
        super::stop_timer(super::Timer::Signal);
    }
}

/// The chip's window only draws (the mouse goes through it).
pub fn event(ev: Ev) {
    if let Ev::Draw(dirty) = ev {
        CHIP.with(|g| {
            if let Ok(g) = g.try_borrow() {
                if let Some(c) = g.as_ref() {
                    c.surface.blit(dirty);
                }
            }
        });
    }
}

/// What the chip says for text that came from another computer. (As win/signal.rs.)
pub fn text_from(name: &str) -> String {
    if name.trim().is_empty() {
        "Text from another computer".to_string()
    } else {
        format!("Text from {}", name.trim())
    }
}

/// For the live test: the chip near the corner, as (what it says, its window's frame in
/// points, its sharing type).
pub fn test_chip() -> Option<(String, [f64; 4], usize)> {
    CHIP.with(|g| g.try_borrow().ok().and_then(|g| g.as_ref().map(|c| (c.word.clone(), super::fly::frame_of(&c.surface), super::fly::sharing(&c.surface)))))
}

/// `SKYSHOT_SIGN_TEST=1` (with `SKYSHOT_PASTEBOARD` and `SKYSHOT_OUT_DIR` of the test's own):
/// the sign that something was done, at each of its places, one after the other. The log says
/// ("sign test: ...") what shows and when it goes: (1) the history, Return on an entry: the
/// row's sign, the window waiting, then gone; (2) the card's Copy: its button pulses; (3) the
/// card's picture clicked: the new pin says "Pinned"; (4) the pin's Copy: "Copied", then gone
/// at once before the screen is taken (`hush`); (5) the chip near the corner for text from
/// another computer, kept out of captures; (6) a picture from another computer: its card
/// slides in, says where from, and pulses once in. Then Skyshot quits.
/// `SKYSHOT_NOTICE_TEST=1`, for the live tests: the chip near the corner for text that came
/// from another computer, looked at over its life (it holds about `NOTICE_S`), then quits.
pub fn notice_test() {
    chip_near_corner("Text from PC");
    for at in [0.3, 1.0, 2.0, 2.4, 2.8, 3.2] {
        super::later(at, move || super::log(&format!("notice test: after {at} s the chip {:?}", test_chip().map(|c| c.0))));
    }
    super::later(3.5, super::quit);
}

pub fn test_drive() {
    use super::{later, log};
    use crate::ui::thumb::Item;
    let say = |s: String| log(&format!("sign test: {s}"));
    let pic = || crate::output::Image { w: 640, h: 400, px: (0..640 * 400).flat_map(|i| [(i % 251) as u8, 120, 200, 255]).collect() };
    later(0.5, move || {
        crate::history::add("The sign test: second", None);
        crate::history::add("The sign test: first", None);
        super::history::open();
    });
    later(1.4, move || {
        super::history::test_key(36, "\r");
        say(format!("history, Return: sign {:?}, window open {}; the chip {:?} (the pointer at {:?})", super::history::test_sign(), super::history::is_open(), test_chip(), capture::mouse()));
    });
    later(1.6, move || say(format!("history after 0.2 s: sign {:?}, window open {}; the chip {:?}", super::history::test_sign(), super::history::is_open(), test_chip().map(|c| c.0))));
    later(2.0, move || say(format!("history after 0.6 s: window open {} (gone after the wait), going out {}; the chip {:?}", super::history::is_open(), super::fade::going(), test_chip().map(|c| c.0))));
    later(2.3, move || super::thumb::show(pic(), 2.0, "Copied"));
    later(3.0, move || {
        super::thumb::test_click(Item::Copy);
        say(format!("card, Copy: {:?}", super::thumb::test_sign()));
    });
    later(3.2, move || {
        say(format!("card after 0.2 s: {:?}", super::thumb::test_sign()));
        if let Some(d) = super::test_env("SKYSHOT_OUT_DIR") {
            super::thumb::test_save(&std::path::Path::new(&d).join("card-copy-pulse.png"));
        }
    });
    later(3.6, move || say(format!("card after 0.6 s: {:?}", super::thumb::test_sign())));
    later(3.8, move || {
        super::thumb::test_click(Item::Picture);
        say(format!("card's picture clicked: card open {}, the new pin says {:?}", super::thumb::is_open(), super::pin::test_sign()));
    });
    later(5.0, move || say(format!("the pin after 1.2 s: {:?}", super::pin::test_sign())));
    later(5.2, move || {
        super::pin::test_copy_save(true);
        say(format!("pin, Copy: {:?}; the chip {:?} (the pointer at {:?})", super::pin::test_sign(), test_chip(), capture::mouse()));
        let had = hush();
        say(format!("before the screen is taken: hushed {had}, the pin says {:?}", super::pin::test_sign()));
    });
    later(5.5, move || {
        super::pin::test_copy_save(false);
        say(format!("pin, Save: {:?}; the chip {:?}", super::pin::test_sign(), test_chip().map(|c| c.0)));
    });
    later(5.8, move || {
        chip_near_corner(&text_from("Test PC"));
        say(format!("text from another computer: chip {:?}", test_chip()));
    });
    later(7.0, move || say(format!("the chip after 1.2 s: {:?}", test_chip())));
    later(7.2, move || {
        super::thumb::show_from(pic(), "Test PC");
        say(format!("a picture from another computer: {:?}", super::thumb::test_sign()));
    });
    for ms in [150u32, 400, 600, 900] {
        later(7.2 + ms as f64 / 1000.0, move || {
            say(format!("its card after {ms} ms: {:?}", super::thumb::test_sign()));
            if ms == 600 {
                if let Some(d) = super::test_env("SKYSHOT_OUT_DIR") {
                    super::thumb::test_save(&std::path::Path::new(&d).join("card-from.png"));
                }
            }
        });
    }
    later(8.6, || {
        super::thumb::close();
        // (the way out: Settings opened and closed, its opacity while it goes)
        super::settings::open(Some(0));
        later(0.6, || {
            super::settings::close();
            log(&format!("sign test: Settings closed: going out {}", super::fade::going()));
            for ms in [30u32, 70, 130] {
                later(ms as f64 / 1000.0, move || log(&format!("sign test: {ms} ms after: going out {}", super::fade::going())));
            }
            // (opened and closed again, then the screen taken at once: it is gone first)
            later(0.3, || {
                super::settings::open(Some(0));
                later(0.6, || {
                    super::settings::close();
                    let before = super::fade::going();
                    let _ = super::capture::capture_points(0.0, 0.0, 10.0, 10.0);
                    log(&format!("sign test: closed, then the screen taken: going out {before} before, {} after", super::fade::going()));
                    log("sign test: done");
                    later(0.3, super::quit);
                });
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_chip_says_where_the_text_came_from() {
        assert_eq!(text_from("Zoran's PC"), "Text from Zoran's PC");
        assert_eq!(text_from(" "), "Text from another computer");
        // (nothing to take away when there is none)
        assert!(!close_chip());
    }
}
