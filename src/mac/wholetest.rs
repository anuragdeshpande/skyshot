//! `SKYSHOT_WHOLE_PAGE_TEST=1` (with `SKYSHOT_TESTS=1`): Whole page tried on a Mac without
//! anyone at the mouse, and without touching any other app.
//!
//! A window of the test's own shows a tall made-up page (rows of grey, no two alike) and moves
//! it itself: no scroll event is posted at all, so none can reach another app, and the pointer
//! is never moved. Auto runs over it through a page of the test's own (`Own`: its wheel moves
//! the page in the window), joined by the real `hand::auto` from real pictures of the screen.
//! Then By hand runs as the user would have it (the real control, taps and pictures) while the
//! test scrolls the page down, rests, jumps out of reach and back, and ends it with Done.
//!
//! The log says, for each, the joined page's size, how many of its rows are the page's own
//! (all, when the joining is right and nothing else got into the pictures), and how it ended;
//! for By hand also the control's sharing type (0: none) and what it said. Then Skyshot quits.
//! `=inside`: the area is as tall as the screen, so that the control stands inside it: what
//! shows that it is left out of the pictures. By hand needs the Accessibility permission (its
//! taps); without it, that half is skipped and says so. While By hand runs, a click, Enter or
//! Esc of the person at the Mac ends it, as it would theirs. With `SKYSHOT_OUT_DIR` and
//! `SKYSHOT_CONFIG_DIR` of the test's own, no file lands in the real folders.

use super::capture::{self, Lens};
use super::ffi::*;
use super::scroll::{self, ACTIVE, CUT, PART, STOPPED};
use super::surface::{Kind, Surface, LEVEL_FLOAT};
use crate::output::Image;
use crate::ui::hand::{self, End};
use objc2::msg_send;
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How far down the page the window shows it (pixels): set by whoever moves the page, drawn by
/// the main thread at its next frame.
static AT: AtomicUsize = AtomicUsize::new(0);
/// The speed of the page scrolled "by hand", in points a second.
const SPEED: f64 = 200.0;

/// The test's own page: its window, and what it shows.
struct Page {
    /// A window of Skyshot's own kind, drawn as all of them are (in the first live run the
    /// plain window with an image view used before was not in a single picture of the area),
    /// and never kept out of captures.
    surface: Surface,
    /// The area (points) and its screen's pixels to the point.
    area: (f64, f64, f64, f64),
    k: f64,
    /// The window's size and the page's height, in pixels.
    w: usize,
    h: usize,
    rows: usize,
    drawn: usize,
}

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

/// The grey at a pixel of the page: rows no two of which are alike, none plain.
fn grey(x: usize, y: usize) -> u8 {
    ((y as u32).wrapping_mul(2_654_435_761).wrapping_add((x as u32 / 7).wrapping_mul(40_503)) >> 13) as u8
}

/// What the window shows of the page scrolled to `at`.
fn view_of(w: usize, h: usize, at: usize) -> Vec<u8> {
    let mut px = Vec::with_capacity(w * h * 4);
    for y in at..at + h {
        for x in 0..w {
            let v = grey(x, y);
            px.extend_from_slice(&[v, v, v, 255]);
        }
    }
    px
}

/// How many rows of a joined picture are the page's own, row for row from its top (a row is,
/// when nearly all its pixels are, give or take a little colour matching on the way to the
/// screen and back).
fn like_page(img: &Image) -> usize {
    let w = img.w as usize;
    img.px
        .chunks_exact(w * 4)
        .enumerate()
        .filter(|(y, row)| {
            let near = row.chunks_exact(4).enumerate().filter(|(x, p)| {
                let v = grey(*x, *y) as i32;
                (0..3).all(|c| (p[c] as i32 - v).abs() <= 8)
            });
            near.count() * 100 >= w * 95
        })
        .count()
}

/// Begins: the page's window, then Auto over it.
pub fn run() {
    // (a fresh test folder brings the welcome up, over the page: it is put away first)
    super::welcome::close();
    let Some(screen) = capture::screens().first().copied() else {
        super::log("whole page test: no screen");
        return super::quit();
    };
    let inside = super::test_env("SKYSHOT_WHOLE_PAGE_TEST").map(|v| v == "inside").unwrap_or(false);
    let (vx, vy, vw, vh) = screen.visible;
    let (w, h) = (480.0, if inside { screen.h - 60.0 } else { 360.0 });
    let x = (vx + (vw - w) / 2.0).round();
    let y = if inside { screen.y + 30.0 } else { (vy + (vh - h) / 2.0).round() };
    let k = screen.scale;
    let (pw, ph) = ((w * k).round() as usize, (h * k).round() as usize);
    // (tall enough for Auto's steps and for all the test scrolls by hand, with room to spare)
    let rows = ph * 3 + (SPEED * 3.0 * k) as usize;
    let Some(surface) = Surface::new(Kind::TestPage, x, y, w, h, k, LEVEL_FLOAT - 1, false, true) else {
        super::log("whole page test: the page's window could not be made");
        return super::quit();
    };
    // (the test never clicks: the mouse goes through it; and it is shared with captures, as
    // any other app's window is)
    surface.click_through();
    unsafe {
        let _: () = msg_send![&*surface.win, setSharingType: 1usize];
    }
    surface.show(false);
    PAGE.with(|p| *p.borrow_mut() = Some(Page { surface, area: (x, y, w, h), k, w: pw, h: ph, rows, drawn: usize::MAX }));
    AT.store(0, Ordering::SeqCst);
    tick();
    super::log(&format!("whole page test: the page {pw} x {rows} px, the area {w} x {h} points at ({x}, {y}), {k} px to the point"));
    super::later(0.5, look);
}

/// Before anything is joined: whether the area shows the page at all, and what the system
/// says of its window. (No row the page's: the page is not in what is captured, and nothing
/// after this can be right.)
fn look() {
    let Some((n, (x, y, w, h), ph)) = PAGE.with(|p| p.borrow().as_ref().map(|pg| (pg.surface.number() as u32, pg.area, pg.h))) else { return finish() };
    let (visible, sharing): (bool, usize) = PAGE.with(|p| p.borrow().as_ref().map(|pg| unsafe { (msg_send![&*pg.surface.win, isVisible], msg_send![&*pg.surface.win, sharingType]) }).unwrap_or((false, 9)));
    let listed = capture::listed(n);
    let seen = Lens::new(x, y, w, h).shoot().map(|(pw, rh, px)| like_page(&Image { w: pw as u32, h: rh as u32, px }));
    super::log(&format!(
        "whole page test: first look: {} of {ph} rows are the page's; its window {n}: visible {visible}, sharing type {sharing}, kept out of Skyshot's captures {}, among the windows the system can capture {listed:?}",
        seen.map(|r| r.to_string()).unwrap_or("none (no picture)".into()),
        capture::kept_out_of_captures(n)
    ));
    auto();
}

/// The page's frame: drawn again when it was moved.
fn tick() {
    let going = PAGE.with(|p| {
        let mut g = p.borrow_mut();
        let Some(pg) = g.as_mut() else { return false };
        let at = AT.load(Ordering::SeqCst).min(pg.rows - pg.h);
        if at != pg.drawn {
            pg.drawn = at;
            let px = view_of(pg.w, pg.h, at);
            // (the window's buffer may be a pixel larger or smaller than the area: rounding)
            let n = px.len().min(pg.surface.buf.len());
            pg.surface.buf[..n].copy_from_slice(&px[..n]);
            pg.surface.invalidate(None);
        }
        true
    });
    if going {
        super::later(1.0 / 60.0, tick);
    }
}

/// The test's own page under the area, for `hand::auto`: its wheel moves the page in the
/// window (nothing is posted), and only Esc stops it.
struct Own {
    lens: Lens,
    first: Option<Vec<u8>>,
    /// A notch of the wheel, in pixels, and the furthest the page goes.
    notch: usize,
    end: usize,
}

impl hand::Pager for Own {
    fn wheel(&mut self, notches: i32) {
        let to = AT.load(Ordering::SeqCst) as i64 + notches as i64 * self.notch as i64;
        AT.store(to.clamp(0, self.end as i64) as usize, Ordering::SeqCst);
    }
    fn wait(&mut self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
    fn grab(&mut self) -> Option<Vec<u8>> {
        if let Some(first) = self.first.take() {
            return Some(first);
        }
        self.lens.shoot().map(|(_, _, px)| px)
    }
    fn stops(&mut self) -> Option<&'static str> {
        unsafe { CGEventSourceKeyState(0, 53) }.then_some("Esc")
    }
    fn log(&mut self, line: &str) {
        super::log(line);
    }
}

impl scroll::Area for Own {
    fn lens(&mut self) -> &mut Lens {
        &mut self.lens
    }
    fn set_first(&mut self, first: Vec<u8>) {
        self.first = Some(first);
    }
}

/// Auto over the page, from its top; By hand once it is over.
fn auto() {
    let Some(((x, y, w, h), k, rows, ph)) = PAGE.with(|p| p.borrow().as_ref().map(|pg| (pg.area, pg.k, pg.rows, pg.h))) else { return finish() };
    if ACTIVE.swap(true, Ordering::SeqCst) {
        super::log("whole page test: another capture is under way");
        return finish();
    }
    scroll::reset();
    let notch = (scroll::NOTCH_PT as f64 * k).round() as usize;
    std::thread::spawn(move || {
        let mut own = Own { lens: Lens::new(x, y, w, h), first: None, notch, end: rows - ph };
        let done = scroll::run(w, &mut own).and_then(|img| {
            let how = if STOPPED.load(Ordering::SeqCst) {
                "stopped (Esc)"
            } else if CUT.load(Ordering::SeqCst) {
                "at the height limit"
            } else if PART.load(Ordering::SeqCst) {
                "a part"
            } else {
                "the end of the page"
            };
            super::log(&format!("whole page test: auto: joined {} x {} px, the page is {rows} rows: {} of {} rows are the page's; ended: {how}", img.w, img.h, like_page(&img), img.h));
            scroll::pack(img, k)
        });
        if done.is_none() {
            super::log("whole page test: auto: nothing was captured");
        }
        super::scroll_done(done.map(|d| Box::into_raw(Box::new(d)) as usize).unwrap_or(0));
    });
    when_over(|| {
        card("auto");
        by_hand();
    });
}

/// What the page's window asks: only to be drawn.
pub fn event(ev: super::surface::Ev) {
    if let super::surface::Ev::Draw(dirty) = ev {
        PAGE.with(|p| {
            if let Ok(g) = p.try_borrow() {
                if let Some(pg) = g.as_ref() {
                    pg.surface.blit(dirty);
                }
            }
        });
    }
}

/// Runs `then` once no capture is under way.
fn when_over(then: impl FnOnce() + 'static) {
    if scroll::active() {
        super::later(0.2, move || when_over(then));
    } else {
        then();
    }
}

/// What the card in the corner says, and how many of its picture's rows are the page's.
fn card(what: &str) {
    let (shown, _, label) = super::thumb::test_state();
    let rows = super::thumb::test_image().map(|img| format!("{} x {} px, {} of its rows the page's", img.w, img.h, like_page(&img)));
    super::log(&format!("whole page test: {what}: cards shown {shown}, the card says {label:?}, its picture {}", rows.unwrap_or("none".into())));
}

/// What the control is and says now, for the log.
fn control(when: &str) {
    match super::byhand::test_state() {
        Some((sharing, out, spot, says)) => super::log(&format!(
            "whole page test: by hand, {when}: the control's sharing type {sharing} ({}), left out of Skyshot's captures {out}, it stands {}, says {:?}",
            if sharing == 0 { "none" } else { "shared" },
            super::byhand::spot_name(spot),
            says.map(hand::words).unwrap_or_default()
        )),
        None => super::log(&format!("whole page test: by hand, {when}: no control")),
    }
}

/// By hand over the page from its top: the test scrolls it down, rests, jumps out of reach and
/// back, scrolls on, and ends it with Done.
fn by_hand() {
    let Some(((x, y, w, h), k, ph)) = PAGE.with(|p| p.borrow().as_ref().map(|pg| (pg.area, pg.k, pg.h))) else { return finish() };
    if !unsafe { AXIsProcessTrusted() } {
        super::log("whole page test: by hand skipped: it needs the Accessibility permission (its taps)");
        return finish();
    }
    AT.store(0, Ordering::SeqCst);
    super::later(0.3, move || {
        super::byhand::start(x, y, w, h, k);
        if !scroll::active() {
            super::log("whole page test: by hand did not begin");
            return finish();
        }
        control("as it begins");
        let began = Instant::now();
        let px = move |secs: f64| (secs * SPEED * k).round() as usize;
        // (the place before the jump, and the furthest the page went)
        let before = px(1.4);
        let furthest = before + px(1.0);
        script(began, move |t| match t {
            t if t < 0.6 => Some(0),
            t if t < 2.0 => Some(px(t - 0.6)),
            t if t < 2.5 => Some(before),
            // (scrolled further than the area at once: it cannot be lined up)
            t if t < 3.7 => Some(before + 2 * ph),
            t if t < 4.7 => Some(before + px(t - 3.7)),
            t if t < 5.0 => Some(furthest),
            _ => None,
        });
        super::later(0.1, || control("before the first picture"));
        super::later(1.2, || control("scrolling"));
        super::later(3.6, || control("out of reach"));
        super::later(5.2, move || {
            let ours = super::byhand::test_end(End::Done);
            super::log(&format!("whole page test: by hand: ended by {}; expected {} rows", if ours { "the test's Done" } else { "something else first (a click, Enter or Esc of the user's, or the control gone)" }, furthest + ph));
            control("after Done");
            when_over(|| {
                card("by hand");
                finish();
            });
        });
    });
}

/// Moves the page as `at(seconds since began)` says, every frame, until it says None.
fn script(began: Instant, at: impl Fn(f64) -> Option<usize> + 'static) {
    let Some(to) = at(began.elapsed().as_secs_f64()) else { return };
    AT.store(to, Ordering::SeqCst);
    super::later(1.0 / 60.0, move || script(began, at));
}

/// The page's window goes, and Skyshot quits.
fn finish() {
    if let Some(pg) = PAGE.with(|p| p.borrow_mut().take()) {
        pg.surface.close();
    }
    super::log("whole page test: done");
    super::later(0.5, super::quit);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_page_has_no_two_rows_alike_and_knows_itself() {
        let (w, h) = (96, 400);
        let rows: Vec<Vec<u8>> = (0..h).map(|y| view_of(w, 1, y)).collect();
        for y in 1..h {
            assert!(rows[y] != rows[y - 1], "row {y} is unlike the one above");
        }
        let img = Image { w: w as u32, h: h as u32, px: view_of(w, h, 0) };
        assert_eq!(like_page(&img), h);
        // (the page from further down is not the page from its top)
        let lower = Image { w: w as u32, h: h as u32, px: view_of(w, h, 37) };
        assert!(like_page(&lower) < h / 10);
    }
}
