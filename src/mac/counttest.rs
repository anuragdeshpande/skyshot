//! The live tests of the countdown and of a cancelled capture leaving (`SKYSHOT_TESTS=1`).
//! They touch only Skyshot's own windows: the overlay is opened and driven through its own
//! calls, a click on the countdown goes through its window's own events, and Esc is said as
//! the keyboard would say it; nothing is posted to the system. Each check is logged
//! (`SKYSHOT_LOG`), and Skyshot quits at the end.
//!
//! `SKYSHOT_COUNT_TEST=delay|record|cancel|esc` (with `SKYSHOT_OUT_DIR` and
//! `SKYSHOT_PASTEBOARD` of the test's own: nothing may reach the real folders or clipboard):
//! the overlay opens on an area, and Delay capture (Record for `record`) counts 3 s. Each tick
//! and the sounds asked for are logged, and the countdown's windows once the screen is live.
//! `delay`: at zero the overlay is back over a new picture with the area and the marks, the
//! shutter was asked for once, and nothing was saved, copied or shown in a card. `record`:
//! 1 s is recorded and stopped; the film is saved and the overlay is back over the same area.
//! `cancel` clicks the countdown, `esc` presses Esc: each must cancel, the old picture kept.
//!
//! `SKYSHOT_LEAVE_TEST=1`: the overlay opens and is closed as Esc closes it: its window's
//! alpha, whether it lets the mouse through and is key, and `is_open`, frame by frame, until
//! it is gone; then it opens, is closed and at once opened again: the first must be gone and
//! the new one open.

use super::{later, log, overlay, quit, rec, test_env, thumb};
use crate::sound::{self, Sound};
use crate::ui::overlay::count::Phase;
use crate::ui::overlay::Btn;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

/// Calls `f` every `secs` seconds until it says it is done, `times` times at most; `then`
/// follows either way.
fn every(secs: f64, times: u32, f: Rc<dyn Fn(u32) -> bool>, then: Rc<dyn Fn()>) {
    fn go(secs: f64, n: u32, times: u32, f: Rc<dyn Fn(u32) -> bool>, then: Rc<dyn Fn()>) {
        later(secs, move || {
            if n + 1 >= times || f(n) {
                then();
            } else {
                go(secs, n + 1, times, f, then);
            }
        });
    }
    go(secs, 0, times, f, then);
}

/// What must not change while a delayed capture runs: the files in the test's folder, the
/// picture on the test's pasteboard, the captures counted, the last capture kept.
#[derive(PartialEq, Debug)]
struct Kept {
    files: usize,
    copied: Option<usize>,
    shots: u64,
    last_shot: Option<[i32; 4]>,
}

fn kept() -> Kept {
    let files = test_env("SKYSHOT_OUT_DIR").map(|d| std::fs::read_dir(d).map(|r| r.count()).unwrap_or(0)).unwrap_or(0);
    let cfg = crate::config::get();
    Kept { files, copied: super::clip::test_png().map(|p| p.len()), shots: cfg.stats.shots, last_shot: cfg.last_shot }
}

/// The sounds asked for since the last look, as words.
fn heard() -> Vec<Sound> {
    sound::asked_live()
}

/// The files in the test's folder, with their sizes.
fn files() -> Vec<(String, u64)> {
    let Some(d) = test_env("SKYSHOT_OUT_DIR") else { return Vec::new() };
    std::fs::read_dir(d).into_iter().flatten().flatten().map(|f| (f.file_name().to_string_lossy().to_string(), f.metadata().map(|m| m.len()).unwrap_or(0))).collect()
}

fn win_line() -> String {
    match overlay::test_win() {
        Some(w) => format!("alpha {:.3}, lets the mouse through {}, key {}, on the screen {}, leaving {}", w.alpha, w.ignores_mouse, w.key, w.visible, w.leaving),
        None => "no window".into(),
    }
}

/// `SKYSHOT_COUNT_TEST`: see the module's note.
pub fn count(how: String) {
    if !matches!(how.as_str(), "delay" | "record" | "cancel" | "esc") {
        log(&format!("count test: SKYSHOT_COUNT_TEST is delay, record, cancel or esc, not {how:?}"));
        later(0.5, quit);
        return;
    }
    // (the test's own folder and pasteboard, or nothing is tried: the real ones stay untouched)
    if test_env("SKYSHOT_OUT_DIR").is_none() || test_env("SKYSHOT_PASTEBOARD").is_none() {
        log("count test: SKYSHOT_OUT_DIR and SKYSHOT_PASTEBOARD of the test's own are needed");
        later(0.5, quit);
        return;
    }
    later(1.0, move || {
        log(&format!("count test ({how}): reduce motion {}, countdown look {:?}", super::settings::reduce_motion(), crate::ui::overlay::count::style()));
        overlay::open(false);
        log(&format!("count test: overlay open {}", overlay::is_open()));
        let record = how == "record";
        // (a recording after a countdown keeps no marks: the area alone for it)
        let Some((area, marks)) = overlay::test_count_area(!record) else {
            log("count test: FAILED: no area could be chosen");
            overlay::test_close();
            later(0.5, quit);
            return;
        };
        log(&format!("count test: area {area:?}, marks {marks}"));
        let before = kept();
        let kind = overlay::test_area().and_then(|a| a.2);
        let retakes = overlay::test_retakes();
        log(&format!("count test: before: {before:?}; menu {kind:?}; taken again so far {retakes}"));
        let _ = heard();
        later(0.6, move || {
            let src = if record { Btn::Record } else { Btn::Delay };
            let began = overlay::test_count_start(src, 3);
            let t0 = Instant::now();
            log(&format!("count test: countdown of 3 s for {src:?} began {began}; sounds {:?}", heard()));
            if !began {
                log("count test: FAILED: the countdown did not begin");
                overlay::test_close();
                later(0.5, quit);
                return;
            }
            let all_sounds: Rc<RefCell<Vec<Sound>>> = Rc::new(RefCell::new(Vec::new()));
            let phases: Rc<RefCell<Vec<Phase>>> = Rc::new(RefCell::new(Vec::new()));
            let last_left = Rc::new(Cell::new(0u8));
            let acted = Rc::new(Cell::new(false));
            let (sounds, seen, left_was, done_once) = (all_sounds.clone(), phases.clone(), last_left.clone(), acted.clone());
            let how2 = how.clone();
            let tick: Rc<dyn Fn(u32) -> bool> = Rc::new(move |_n| {
                let ms = t0.elapsed().as_millis();
                let now = heard();
                sounds.borrow_mut().extend(now.iter().copied());
                let state = overlay::test_count();
                match &state {
                    Some((phase, left, panes)) => {
                        if seen.borrow().last() != Some(phase) {
                            seen.borrow_mut().push(*phase);
                        }
                        if *left != left_was.get() || !now.is_empty() {
                            log(&format!("count test: {ms} ms: {phase:?}, shows {left}; sounds asked {now:?}"));
                            left_was.set(*left);
                        }
                        // (once the screen is live: the countdown's windows and the overlay's)
                        if *phase == Phase::Go && ms > 700 && !done_once.get() {
                            done_once.set(true);
                            for (i, p) in panes.iter().enumerate() {
                                match p {
                                    Some((sharing, key, out, shown, through)) => log(&format!(
                                        "count test: countdown window {i}: sharingType {sharing} (0 is none), key {key}, kept out of Skyshot's captures {out}, on the screen {shown}, lets the mouse through {through}"
                                    )),
                                    None => log(&format!("count test: countdown window {i}: FAILED: not made")),
                                }
                            }
                            log(&format!("count test: overlay's window while live: {}", win_line()));
                            match how2.as_str() {
                                "cancel" => log(&format!("count test: a click on the countdown: clicked {}", overlay::test_count_click())),
                                "esc" => {
                                    overlay::test_esc();
                                    log("count test: Esc pressed");
                                }
                                _ => {}
                            }
                        }
                    }
                    None if !now.is_empty() => log(&format!("count test: {ms} ms: no countdown; sounds asked {now:?}")),
                    None => {}
                }
                // (a delayed capture or a cancel: done once the countdown is over; a recording:
                // once it runs)
                state.is_none() && (ms > 400) || (how2 == "record" && rec::active())
            });
            let how3 = how.clone();
            let then: Rc<dyn Fn()> = Rc::new(move || {
                let sounds = all_sounds.borrow().clone();
                let phases = phases.borrow().clone();
                let shutters = sounds.iter().filter(|s| **s == Sound::Shutter).count();
                let ticks = sounds.iter().filter(|s| **s == Sound::Tick).count();
                let last = sounds.iter().filter(|s| **s == Sound::LastTick).count();
                log(&format!("count test: phases seen {phases:?}; ticks {ticks}, last ticks {last}, shutters {shutters}"));
                match how3.as_str() {
                    "delay" => {
                        let got = overlay::test_area();
                        let after = kept();
                        let taken = overlay::test_retakes() - retakes;
                        log(&format!("count test: after zero: taken again {taken} time(s); area {:?} (was {area:?}), marks {:?} (were {marks}), the old picture still there {:?}", got.map(|g| g.0), got.map(|g| g.1), got.map(|g| g.3)));
                        log(&format!("count test: overlay's window after zero: {}", win_line()));
                        log(&format!("count test: nothing saved or copied: {} ({after:?}); a card shows {}", after == before, thumb::test_state().1));
                        let ok = taken == 1
                            && got.map(|g| g.0 == Some(area) && g.1 == marks && !g.3).unwrap_or(false)
                            && shutters == 1
                            && after == before
                            && !thumb::test_state().1
                            && overlay::test_win().map(|w| w.visible && w.key && !w.ignores_mouse && w.alpha > 0.99).unwrap_or(false);
                        log(&format!("count test: delay {}", if ok { "PASSED" } else { "FAILED" }));
                        overlay::test_close();
                        later(0.8, quit);
                    }
                    "cancel" | "esc" => {
                        let got = overlay::test_area();
                        let taken = overlay::test_retakes() - retakes;
                        log(&format!("count test: after the cancel: taken again {taken} time(s); area {:?}, marks {:?}, the old picture still there {:?}", got.map(|g| g.0), got.map(|g| g.1), got.map(|g| g.3)));
                        log(&format!("count test: overlay's window after the cancel: {}", win_line()));
                        let ok = phases.contains(&Phase::Cancel)
                            && !phases.contains(&Phase::Back)
                            && taken == 0
                            && shutters == 0
                            && got.map(|g| g.0 == Some(area) && g.3).unwrap_or(false)
                            && overlay::test_win().map(|w| w.visible && w.key && !w.ignores_mouse && w.alpha > 0.99).unwrap_or(false);
                        log(&format!("count test: {how3} {}", if ok { "PASSED: cancelled" } else { "FAILED" }));
                        overlay::test_close();
                        later(0.8, quit);
                    }
                    _ => record_part(area, kind),
                }
            });
            every(0.05, 260, tick, then);
        });
    });
}

/// The rest of `SKYSHOT_COUNT_TEST=record`: the recording runs; its windows are looked at, it
/// stops after 1 s, and the overlay must come back over the same area once it is saved.
fn record_part(area: crate::ui::overlay::R, kind: Option<crate::ui::overlay::radial::Kind>) {
    log(&format!("count test: recording {}; overlay open {}", rec::active(), overlay::is_open()));
    match rec::test_windows() {
        Some((frame, pill)) => log(&format!("count test: the recorder's frame (sharingType, kept out) {frame:?}, its control {pill:?}")),
        None => log("count test: FAILED: nothing is recorded"),
    }
    later(1.0, || {
        log("count test: stop");
        rec::stop();
    });
    let t0 = Instant::now();
    let tick: Rc<dyn Fn(u32) -> bool> = Rc::new(move |_| overlay::is_open());
    let then: Rc<dyn Fn()> = Rc::new(move || {
        let films = files();
        let got = overlay::test_area();
        log(&format!("count test: {} ms after the start: files {films:?}; overlay open {}; area {:?} (was {area:?}); menu {:?} (was {kind:?}); recording {}", t0.elapsed().as_millis(), overlay::is_open(), got.map(|g| g.0), got.map(|g| g.2), rec::active()));
        log(&format!("count test: overlay's window: {}", win_line()));
        let saved = films.iter().any(|(n, len)| (n.ends_with(".mp4") || n.ends_with(".gif")) && *len > 0);
        let ok = saved && overlay::is_open() && got.map(|g| g.0 == Some(area) && g.2 == kind).unwrap_or(false);
        log(&format!("count test: record {}", if ok { "PASSED" } else { "FAILED" }));
        overlay::test_close();
        later(0.8, quit);
    });
    every(0.1, 120, tick, then);
}

/// `SKYSHOT_LEAVE_TEST`: see the module's note.
pub fn leave() {
    later(1.0, || {
        log(&format!("leave test: reduce motion {} (with it the window closes at once)", super::settings::reduce_motion()));
        overlay::open(false);
        let area = overlay::test_count_area(true);
        log(&format!("leave test: open {}, area {:?}; {}", overlay::is_open(), area.map(|a| a.0), win_line()));
    });
    later(1.8, || {
        let Some(first) = overlay::test_win() else {
            log("leave test: FAILED: no overlay");
            later(0.5, quit);
            return;
        };
        let t0 = Instant::now();
        overlay::test_close();
        log(&format!("leave test: Close: is_open {}; {}", overlay::is_open(), win_line()));
        let open_meanwhile = Rc::new(Cell::new(false));
        let seen = open_meanwhile.clone();
        let tick: Rc<dyn Fn(u32) -> bool> = Rc::new(move |_| {
            seen.set(seen.get() || overlay::is_open());
            match overlay::test_win() {
                Some(_) => {
                    log(&format!("leave test: {} ms: {}; is_open {}", t0.elapsed().as_millis(), win_line(), overlay::is_open()));
                    false
                }
                None => true,
            }
        });
        let then: Rc<dyn Fn()> = Rc::new(move || {
            let ms = t0.elapsed().as_millis();
            let gone = overlay::test_win().is_none() && !overlay::test_window_shown(first.number);
            log(&format!("leave test: gone {gone} after about {ms} ms (LEAVE is {} s); is_open was true meanwhile {}", crate::ui::overlay::LEAVE, open_meanwhile.get()));
            log(&format!("leave test: leaving {}", if gone && !open_meanwhile.get() && (200..=600).contains(&ms) { "PASSED" } else { "FAILED" }));
            again();
        });
        every(0.03, 60, tick, then);
    });
}

/// The second part of `SKYSHOT_LEAVE_TEST`: closed and at once opened again.
fn again() {
    later(0.3, || {
        overlay::open(false);
        let _ = overlay::test_count_area(true);
        let Some(first) = overlay::test_win() else {
            log("leave test: FAILED: the overlay did not open again");
            later(0.5, quit);
            return;
        };
        later(0.4, move || {
            overlay::test_close();
            let leaving = overlay::test_win().map(|w| w.leaving).unwrap_or(false);
            overlay::open(false);
            let second = overlay::test_win();
            let first_shown = overlay::test_window_shown(first.number);
            log(&format!(
                "leave test: closed (leaving {leaving}) and at once opened again: the first window on the screen {first_shown}; the new one {:?}, is_open {}",
                second.as_ref().map(|w| (w.number, w.leaving, w.visible)),
                overlay::is_open()
            ));
            let ok = !first_shown && second.map(|w| w.number != first.number && !w.leaving && w.visible).unwrap_or(false) && overlay::is_open();
            log(&format!("leave test: a new capture meanwhile {}", if ok { "PASSED" } else { "FAILED" }));
            later(0.5, || {
                overlay::test_close();
                later(0.8, quit);
            });
        });
    });
}
