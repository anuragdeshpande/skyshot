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
/// Where the window last drew the page (pixels), once it has been handed to the screen.
static DRAWN: AtomicUsize = AtomicUsize::new(usize::MAX);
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

/// The grey at a pixel of the page: rows no two of which are alike, none plain, and none
/// nearly another. (The first page, bits of y times a large number, came back nearly the
/// same every 244 rows, most pixels the very same and the rest one step off: the screen's
/// colours on the way back can make those alike, and then the page repeats. Each cell of
/// seven pixels is drawn from a full mix of where it is now.)
fn grey(x: usize, y: usize) -> u8 {
    let mut z = ((y as u64) << 20 | (x as u64 / 7)).wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (z ^ (z >> 31)) as u8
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
    like_page_at(&img.px, img.w as usize, 0)
}

/// How many rows of a picture `w` px wide are the page scrolled to `at`, row for row.
fn like_page_at(px: &[u8], w: usize, at: usize) -> usize {
    px.chunks_exact(w * 4)
        .enumerate()
        .filter(|(y, row)| {
            let near = row.chunks_exact(4).enumerate().filter(|(x, p)| {
                let v = grey(*x, at + *y) as i32;
                (0..3).all(|c| (p[c] as i32 - v).abs() <= 8)
            });
            near.count() * 100 >= w * 95
        })
        .count()
}

/// How many rows of a picture `w` px wide are, to the byte, those of the page scrolled to
/// `at` as the window was given them. (Only for what the log says: a screen in other colours
/// than sRGB may change them a little, and both pictures the joining compares alike.)
fn exact_rows(px: &[u8], w: usize, at: usize) -> usize {
    let page = view_of(w, px.len() / (w * 4).max(1), at);
    px.chunks_exact(w * 4).zip(page.chunks_exact(w * 4)).filter(|(a, b)| a.chunks_exact(4).zip(b.chunks_exact(4)).all(|(p, q)| p[..3] == q[..3])).count()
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
    let mut lens = Lens::new(x, y, w, h);
    // (and how many are the page's to the byte, as the joining needs them)
    let seen = lens.shoot().map(|(pw, rh, px)| (like_page(&Image { w: pw as u32, h: rh as u32, px: px.clone() }), exact_rows(&px, pw as usize, 0)));
    // (and the same as the screen shows it, turned into sRGB afterwards: the way Auto looked
    // before it always went through a filter)
    let plain = capture::capture_points(x, y, w, h).map(|(pw, _, px)| (like_page_at(&px, pw as usize, 0), exact_rows(&px, pw as usize, 0)));
    super::log(&format!("whole page test: first look as the screen shows it: {}", plain.map(|(r, e)| format!("{r} of {ph} rows the page's ({e} to the byte)")).unwrap_or("no picture".into())));
    super::log(&format!(
        "whole page test: first look: {} of {ph} rows are the page's; through a filter {}; its window {n}: visible {visible}, sharing type {sharing}, kept out of Skyshot's captures {}, among the windows the system can capture {listed:?}",
        seen.map(|(r, e)| format!("{r} ({e} to the byte)")).unwrap_or("none (no picture)".into()),
        lens.filtered(),
        capture::kept_out_of_captures(n)
    ));
    auto();
}

/// The page's frame: drawn again when it was moved.
fn tick() {
    let drawn = PAGE.with(|p| {
        let mut g = p.borrow_mut();
        let pg = g.as_mut()?;
        let at = AT.load(Ordering::SeqCst).min(pg.rows - pg.h);
        if at != pg.drawn {
            pg.drawn = at;
            let px = view_of(pg.w, pg.h, at);
            // (the window's buffer may be a pixel larger or smaller than the area: rounding)
            let n = px.len().min(pg.surface.buf.len());
            pg.surface.buf[..n].copy_from_slice(&px[..n]);
            pg.surface.invalidate(None);
            return Some(at);
        }
        None
    });
    // Drawn now, not at some later turn of the run loop, and handed to the window server:
    // only then does Auto's page (`Own::wheel`) count as moved. (Outside the borrow: the
    // drawing asks the page for its buffer.)
    if let Some(at) = drawn {
        PAGE.with(|p| {
            if let Ok(g) = p.try_borrow() {
                if let Some(pg) = g.as_ref() {
                    unsafe {
                        let _: () = msg_send![&*pg.surface.view, displayIfNeeded];
                        let _: () = msg_send![objc2::class!(CATransaction), flush];
                    }
                }
            }
        });
        DRAWN.store(at, Ordering::SeqCst);
    }
    let going = PAGE.with(|p| p.borrow().is_some());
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
    /// The page is moved, and the wheel turned only once the window has drawn it there (as a
    /// real page has scrolled by the time its program has handled the wheel).
    fn wheel(&mut self, notches: i32) {
        let to = (AT.load(Ordering::SeqCst) as i64 + notches as i64 * self.notch as i64).clamp(0, self.end as i64) as usize;
        AT.store(to, Ordering::SeqCst);
        let asked = Instant::now();
        while DRAWN.load(Ordering::SeqCst) != to && asked.elapsed() < Duration::from_millis(500) {
            std::thread::sleep(Duration::from_millis(2));
        }
        super::log(&format!("whole page test: auto: the page moved {notches} notch(es) to {to} px; drawn there {} after {} ms", DRAWN.load(Ordering::SeqCst) == to, asked.elapsed().as_millis()));
    }
    fn wait(&mut self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
    /// A look at the area, and (for the log) whether it shows the page where it was drawn.
    fn grab(&mut self) -> Option<Vec<u8>> {
        if let Some(first) = self.first.take() {
            return Some(first);
        }
        let (pw, _, px) = self.lens.shoot()?;
        let (at, drawn) = (AT.load(Ordering::SeqCst), DRAWN.load(Ordering::SeqCst));
        let rows = px.len() / (pw as usize * 4).max(1);
        super::log(&format!(
            "whole page test: auto look: the page at {at} px (drawn at {drawn}); rows of the picture that are the page there {} of {rows} ({} to the byte), the page at its top {}; through a filter {}",
            like_page_at(&px, pw as usize, drawn.min(at)),
            exact_rows(&px, pw as usize, drawn.min(at)),
            like_page_at(&px, pw as usize, 0),
            self.lens.filtered()
        ));
        Some(px)
    }
    fn stops(&mut self) -> Option<&'static str> {
        unsafe { CGEventSourceKeyState(0, 53) }.then_some("Esc")
    }
    fn log(&mut self, line: &str) {
        super::log(line);
    }
    /// A notch moves the test's page as far as the real wheel moves a page: `NOTCH_PT`.
    fn px_per_notch(&self) -> Option<f64> {
        Some(self.notch as f64)
    }
    fn keeps_unjoined(&self) -> bool {
        scroll::unjoined_dir().is_some()
    }
    fn unjoined(&mut self, prev: &[u8], cur: &[u8], w: usize, h: usize) {
        scroll::keep_unjoined(prev, cur, w, h);
    }
}

impl scroll::Area for Own {
    fn lens(&mut self) -> &mut Lens {
        &mut self.lens
    }
    fn set_first(&mut self, first: Vec<u8>, _scale: f64) {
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
        // (and no row nearly another, at any distance: now and then a pixel within a step or
        // two by chance, never half of them, as on the first page every 244 rows)
        let wide = 480;
        let rows: Vec<Vec<u8>> = (0..h).map(|y| view_of(wide, 1, y)).collect();
        for d in 1..h {
            let alike = (0..h - d).map(|y| rows[y].chunks_exact(4).zip(rows[y + d].chunks_exact(4)).filter(|(a, b)| a[0].abs_diff(b[0]) <= 1).count()).max().unwrap_or(0);
            assert!(alike * 2 < wide, "rows {d} apart are nearly alike: {alike} of {wide} pixels");
        }
        let img = Image { w: w as u32, h: h as u32, px: view_of(w, h, 0) };
        assert_eq!(like_page(&img), h);
        // (the page from further down is not the page from its top)
        let lower = Image { w: w as u32, h: h as u32, px: view_of(w, h, 37) };
        assert!(like_page(&lower) < h / 10);
    }

    /// Why the area is always looked at through a filter (capture.rs `Lens`): pictures whose
    /// pixels are a step off here and there by where they lie on the screen (a picture turned
    /// into sRGB after it was taken) do not line up once the page has moved, the very page
    /// whose true pictures do. That is what Auto did in the first live trial on the Mac.
    #[test]
    fn a_step_lines_up_only_when_moved_rows_are_the_same_bytes() {
        let (w, h) = (960, 720);
        let off = |mut px: Vec<u8>| {
            for (i, p) in px.chunks_exact_mut(4).enumerate() {
                let (x, y) = (i % w, i / w);
                if (x * 7 + y * 13) % 3 == 0 && (x / 7 + y) % 2 == 0 {
                    p[0] = p[0].saturating_add(1);
                }
            }
            px
        };
        let mut j = hand::Joiner::new(view_of(w, h, 0), w, h, 2.0, 60_000, false);
        assert_eq!(j.push(view_of(w, h, 80), Some(200)), hand::Step::Added(80));
        let mut j = hand::Joiner::new(off(view_of(w, h, 0)), w, h, 2.0, 60_000, false);
        assert_ne!(j.push(off(view_of(w, h, 80)), Some(200)), hand::Step::Added(80));
        // (the page's rows to the byte, and not with a step off)
        assert_eq!(exact_rows(&view_of(w, h, 80), w, 80), h);
        assert!(exact_rows(&off(view_of(w, h, 80)), w, 80) < h / 10);
    }
}
