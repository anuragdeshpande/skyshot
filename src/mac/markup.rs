//! Mark up on a Mac: a picture of the clipboard history, of the capture's card or of a pinned
//! picture opens in the capture overlay to be drawn on again (ui/laid.rs; the overlay's side:
//! overlay.rs `try_open_picture`).
//!
//! Whatever the picture comes from steps aside first, so that it is not in the screen the
//! overlay is opened over, but it is kept: it goes only once the overlay is open. When the
//! overlay does not open, it comes back exactly as it was, with one note saying why
//! (`Refused::words`), and its Mark up is there to try again.
//!
//! The live tests of the history's search and of Mark up are here too (`test_search`,
//! `test_mark_up`): they are started from mod.rs.

use super::surface::Surface;
use crate::output::Image;

/// Why the overlay did not open on a picture (overlay.rs `try_open_picture`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// The picture has no pixels.
    Empty,
    /// The overlay is open already, or a recording or a page is being taken.
    Busy,
    /// Skyshot may not see the screen (Screen Recording, in Privacy & Security).
    NotAllowed,
    /// The screen could not be captured.
    Screen,
    /// Its window could not be made.
    Window,
}

impl Refused {
    /// What is said when Mark up did not open: one note, from whoever asked (the overlay says
    /// nothing itself for a picture).
    pub fn words(self) -> &'static str {
        match self {
            Refused::Busy => "Finish the capture in progress first, then try again.",
            Refused::NotAllowed => "Skyshot may not see the screen. Allow it under Privacy & Security > Screen Recording, then try again.",
            _ => "That screenshot could not be opened. Try again.",
        }
    }
}

/// Mark up, in its order: `hide` takes the window off the screen (and out of its picture) but
/// keeps it; `open` opens the overlay on the picture; once it is open the window goes
/// (`close`), and when it did not open the window is back as it was (`back`). The picture comes
/// back from a refusal untouched and goes to `back` too (a card keeps it). The caller says the
/// reason, once.
pub fn mark_up(img: Image, hide: impl FnOnce(), open: impl FnOnce(Image) -> Result<(), (Refused, Image)>, close: impl FnOnce(), back: impl FnOnce(Image)) -> Result<(), Refused> {
    hide();
    match open(img) {
        Ok(()) => {
            close();
            Ok(())
        }
        Err((why, img)) => {
            back(img);
            Err(why)
        }
    }
}

/// Takes one of Skyshot's windows off the screen while the overlay's screen is taken: out of
/// sight, and named to every capture as one to leave out (`capture::keep_out`), so that it is
/// never in that picture however soon the screen is taken. `back` undoes it.
pub fn step_aside(s: &Surface) {
    super::capture::keep_out(s.number() as u32, true);
    unsafe {
        let _: () = objc2::msg_send![&*s.win, orderOut: std::ptr::null::<objc2::runtime::AnyObject>()];
        let _: () = objc2::msg_send![objc2::class!(CATransaction), flush];
    }
}

/// The window stepped aside (`step_aside`) shows again, where and as it was; `key`: with the
/// keyboard. `kept_out`: it is one that is never in a capture anyway (the card).
pub fn step_back(s: &Surface, key: bool, kept_out: bool) {
    if !kept_out {
        super::capture::keep_out(s.number() as u32, false);
    }
    s.show(key);
}

/// For the tests: a made-up picture to mark up (a frame and stripes, so a look at it shows
/// what is where), w x h pixels.
fn made_up(w: u32, h: u32) -> Image {
    let px = (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            if x < 6 || y < 6 || x >= w - 6 || y >= h - 6 {
                [40, 40, 200, 255]
            } else if (x / 40 + y / 40) % 2 == 0 {
                [250, 250, 250, 255]
            } else {
                [200, 230, 255, 255]
            }
        })
        .collect();
    Image { w, h, px }
}

/// The live test of the history's search (`SKYSHOT_HISTORY_SEARCH_TEST=1`, in test mode, with a
/// configuration folder of its own): a picture with words on it and two texts go into the
/// history, the reader is waited for, the window opens, and letters are typed into its search
/// field as keys; the log says what the list holds after each step, then Esc empties the field
/// and a second Esc closes the window. Only Skyshot's own windows are touched; it quits at the end.
pub fn test_search() {
    use super::log;
    // (words that the reader can read: drawn by Skyshot's own text drawing, large and plain)
    let mut pic = Image { w: 900, h: 240, px: [255u8, 255, 255, 255].repeat(900 * 240) };
    super::text::draw_px(&mut pic.px, 900, 240, 30, 80, "Invoice Thursday budget", 56.0, 0x101010);
    match crate::output::encode_png(&pic) {
        Some(png) => crate::history::add_image(&pic, &png, None),
        None => log("search test: the made-up picture could not be made"),
    }
    crate::history::add("Meeting moved to Thursday at 10", None);
    crate::history::add("cargo build --release", None);
    log(&format!("search test: the history holds {} entries; pictures still to read {}", crate::history::entries().len(), crate::history::unread()));
    // (the reader reads the new picture a moment after it came; waited for, up to 20 s)
    wait_read(0, move || {
        let pic = crate::history::entries().into_iter().find(|e| e.is_image());
        log(&format!("search test: words read on the picture: {:?}", pic.and_then(|e| e.words)));
        super::history::open();
        super::later(0.6, || {
            log(&format!("search test: opened; the field has the keyboard {}; rows {:?}", super::history::test_focus(), super::history::test_rows()));
            for (word, keys) in [("thursday", "thursday"), ("thursday inv", " inv")] {
                for c in keys.chars() {
                    super::history::test_key(0, &c.to_string());
                }
                log(&format!("search test: typed {word:?}: the field holds {:?}; rows {:?}", crate::ui::history::query(), super::history::test_rows()));
            }
            // Backspace (key 51) four times: "thursday" again, then Option+Backspace a word
            for _ in 0..4 {
                super::history::test_key(51, "\u{7f}");
            }
            log(&format!("search test: four Backspaces: {:?}; rows {:?}", crate::ui::history::query(), super::history::test_rows()));
            super::history::test_key_opt(51);
            log(&format!("search test: Option+Backspace: {:?}; rows {:?}", crate::ui::history::query(), super::history::test_rows()));
            for c in "CARGO".chars() {
                super::history::test_key(0, &c.to_string());
            }
            log(&format!("search test: typed \"CARGO\": rows {:?}", super::history::test_rows()));
            super::history::test_key(53, "\u{1b}");
            log(&format!("search test: Esc: the field holds {:?}; open {}; rows {:?}", crate::ui::history::query(), super::history::is_open(), super::history::test_rows()));
            super::history::test_key(53, "\u{1b}");
            log(&format!("search test: Esc again: open {}", super::history::is_open()));
            super::later(0.5, || {
                log("search test: done");
                super::quit();
            });
        });
    });
}

/// Calls `then` once the reader has no picture left to read, or after 20 s (`n`: tries so far,
/// a quarter of a second apart).
fn wait_read(n: u32, then: impl FnOnce() + 'static) {
    if crate::history::unread() == 0 || n >= 80 {
        super::log(&format!("search test: waited {:.2} s for the reader; still to read {}", n as f64 / 4.0, crate::history::unread()));
        then();
        return;
    }
    super::later(0.25, move || wait_read(n + 1, then));
}

/// The live test of Mark up (`SKYSHOT_MARKUP_TEST=history|card|pin`, in test mode, with a
/// configuration folder of its own): a made-up picture is put where Mark up is asked from (a
/// picture of the history and its window, a capture's card, a pinned picture), Mark up is
/// clicked, and the log says whether the window stepped aside and the overlay opened on the
/// picture, laid where it should be. The overlay is then closed with Esc; the last area and the
/// last capture must be as they were. Then it is asked once more while the overlay is open, and
/// the window must stay as it was, with one note. Only Skyshot's own windows are touched; it
/// quits at the end.
pub fn test_mark_up(from: String) {
    use super::log;
    let pic = made_up(640, 400);
    let (rect, shot) = (crate::config::get().last_rect, crate::config::get().last_shot);
    log(&format!("markup test from {from}: last area {rect:?}, last capture {shot:?}"));
    // (where it comes from is made, and what it shows is logged)
    let ready = match from.as_str() {
        "history" => {
            let Some(png) = crate::output::encode_png(&pic) else { return };
            crate::history::add_image(&pic, &png, None);
            super::history::open();
            true
        }
        "card" => {
            super::thumb::show(pic.clone(), 2.0, "Copied");
            super::thumb::is_open()
        }
        "pin" => super::pin::open(pic.clone(), 200.0, 200.0, 2.0),
        _ => false,
    };
    log(&format!("markup test from {from}: made {ready}"));
    if !ready {
        super::quit();
        return;
    }
    let f2 = from.clone();
    super::later(1.0, move || {
        let from = f2;
        let clicked = match from.as_str() {
            "history" => super::history::test_mark_up(),
            "card" => {
                super::thumb::test_click(crate::ui::thumb::Item::MarkUp);
                true
            }
            _ => super::pin::test_mark_up(),
        };
        let laid = super::overlay::test_laid();
        log(&format!("markup test from {from}: clicked {clicked}; overlay open {}; the picture laid at {laid:?}", super::overlay::is_open()));
        log(&format!("markup test from {from}: after it the history window is open {}, the card {}, pins {}", super::history::is_open(), super::thumb::is_open(), super::pin::count()));
        let f3 = from.clone();
        super::later(1.0, move || {
            let from = f3;
            // (Esc as the keyboard sends it, until the overlay is closed: the ring or the
            // toolbar shuts first)
            for _ in 0..4 {
                if super::overlay::is_open() {
                    super::overlay::test_ring(true);
                }
            }
            let cfg = crate::config::get();
            log(&format!("markup test from {from}: Esc: overlay open {}; last area {:?} (as before {}), last capture {:?} (as before {})", super::overlay::is_open(), cfg.last_rect, cfg.last_rect == rect, cfg.last_shot, cfg.last_shot == shot));
            // Asked again while the overlay is open: refused, and nothing moves.
            super::later(0.5, move || {
                let ready = match from.as_str() {
                    // (pinned: the window that is not would close as the overlay takes the
                    // keyboard, as a menu does, and there would be nothing left to refuse)
                    "history" => {
                        crate::config::update(|c| c.history_pinned = true);
                        super::history::open();
                        true
                    }
                    "card" => {
                        super::thumb::show(made_up(320, 200), 2.0, "Copied");
                        true
                    }
                    _ => super::pin::open(made_up(320, 200), 260.0, 260.0, 2.0),
                };
                super::later(0.6, move || {
                    if !ready || !super::overlay::open_picture(made_up(64, 64)) {
                        log("markup test: the overlay could not be opened over it to test a refusal");
                        super::quit();
                        return;
                    }
                    let before = (super::history::is_open(), super::thumb::is_open(), super::pin::count());
                    let clicked = match from.as_str() {
                        "history" => super::history::test_mark_up(),
                        "card" => {
                            super::thumb::test_click(crate::ui::thumb::Item::MarkUp);
                            true
                        }
                        _ => super::pin::test_mark_up(),
                    };
                    let after = (super::history::is_open(), super::thumb::is_open(), super::pin::count());
                    log(&format!(
                        "markup test from {from}: while the overlay is open: clicked {clicked}; (history, card, pins) before {before:?} after {after:?}; shown again {}; the note {:?}",
                        super::history::test_shown() || super::thumb::test_shown() || super::pin::test_shown(),
                        super::toast::test_state().map(|t| (t.0, t.1))
                    ));
                    super::later(0.5, || {
                        super::overlay::test_close();
                        super::history::test_close();
                        super::thumb::close();
                        super::pin::close_all();
                        log("markup test: done");
                        super::later(0.3, super::quit);
                    });
                });
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// What `mark_up` did, in order, with an overlay that opens or refuses.
    fn steps(answer: Result<(), Refused>) -> (Result<(), Refused>, Vec<&'static str>, Option<(u32, u32)>) {
        let did = RefCell::new(Vec::new());
        let back_with = RefCell::new(None);
        let got = mark_up(
            made_up(16, 12),
            || did.borrow_mut().push("hide"),
            |img| {
                // (the picture reaches the overlay whole)
                assert_eq!((img.w, img.h), (16, 12));
                did.borrow_mut().push("open");
                answer.map_err(|why| (why, img))
            },
            || did.borrow_mut().push("close"),
            |img| {
                did.borrow_mut().push("back");
                *back_with.borrow_mut() = Some((img.w, img.h));
            },
        );
        (got, did.into_inner(), back_with.into_inner())
    }

    #[test]
    fn the_window_goes_only_once_the_overlay_is_open() {
        // (opened: hidden before the screen is taken, closed after)
        assert_eq!(steps(Ok(())), (Ok(()), vec!["hide", "open", "close"], None));
        // (not opened: never closed, back as it was with its picture, and the reason said once)
        for why in [Refused::Busy, Refused::NotAllowed, Refused::Screen, Refused::Window] {
            assert_eq!(steps(Err(why)), (Err(why), vec!["hide", "open", "back"], Some((16, 12))));
        }
    }

    #[test]
    fn a_refusal_says_one_plain_note() {
        assert!(Refused::Busy.words().starts_with("Finish the capture"));
        assert!(Refused::NotAllowed.words().contains("Screen Recording"));
        for why in [Refused::Empty, Refused::Screen, Refused::Window] {
            assert_eq!(why.words(), "That screenshot could not be opened. Try again.");
        }
    }
}
