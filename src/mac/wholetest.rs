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

/// The test's page, made once: how wide and tall it is (pixels), and its pixels.
static PAGE_PX: std::sync::OnceLock<(usize, usize, Vec<u8>)> = std::sync::OnceLock::new();

/// The page `w` px wide and `rows` tall at `k` pixels to the point, made the first time (the
/// size of that first time stays).
fn page(w: usize, rows: usize, k: f32) -> &'static (usize, usize, Vec<u8>) {
    PAGE_PX.get_or_init(|| (w, rows, make_page(w, rows, k)))
}

/// A page as pages are: lines of words in black on white, antialiased, each with its number
/// in a grey strip at the side (no two lines alike), a heading now and then, and flat lines
/// with no words, some tinted. (The pages made of noise before it were nothing like one, and
/// every one of their pixels was a grey that the screen's colours turn.)
fn make_page(w: usize, rows: usize, k: f32) -> Vec<u8> {
    use crate::text::{self, Font};
    const WORDS: [&str; 24] = ["page", "whole", "scroll", "the", "a", "picture", "joined", "row", "of", "text", "Skyshot", "screen", "line", "and", "moves", "down", "with", "its", "number", "at", "side", "flat", "glass", "window"];
    let mix = |i: usize, j: usize| {
        let mut z = ((i as u64) << 20 | j as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) as usize
    };
    let mut px = vec![255u8; w * rows * 4];
    let fill = |px: &mut [u8], x0: usize, y0: usize, x1: usize, y1: usize, rgb: u32| {
        for y in y0..y1.min(rows) {
            for x in x0..x1.min(w) {
                px[(y * w + x) * 4..][..3].copy_from_slice(&[rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8]);
            }
        }
    };
    let u = |v: f32| (v * k).round() as usize;
    let (lh, strip, (bw, bh)) = (u(26.0), u(56.0), (w as i32, rows as i32));
    for i in 0..rows.div_ceil(lh) {
        let top = i * lh;
        fill(&mut px, 0, top, strip, top + lh, 0xeeeeee);
        text::draw(&mut px, bw, bh, u(8.0) as i32, (top + u(5.0)) as i32, &format!("{i:04}"), Font::Small, 0x555555, 255, k);
        // (flat lines: one tinted, one white)
        if i % 9 == 4 {
            fill(&mut px, strip, top, w, top + lh, 0xdde8f5);
            continue;
        }
        if i % 13 == 6 {
            continue;
        }
        let font = if i % 11 == 0 { Font::Title } else { Font::Body };
        let mut x = strip + u(10.0);
        for j in 0.. {
            let word = WORDS[mix(i, j) % WORDS.len()];
            let (tw, _) = text::measure(word, font, k);
            if x + tw as usize + u(16.0) > w {
                break;
            }
            text::draw(&mut px, bw, bh, x as i32, (top + u(3.0)) as i32, word, font, 0x1a1c21, 255, k);
            x += tw as usize + u(6.0);
        }
    }
    for p in px.chunks_exact_mut(4) {
        p[3] = 255;
    }
    px
}

/// What the window shows of the page scrolled to `at`, `w` px wide (the page's width).
fn view_of(w: usize, h: usize, at: usize) -> Vec<u8> {
    let (pw, rows, px) = PAGE_PX.get().map(|p| (p.0, p.1, &p.2)).expect("the page is made first");
    debug_assert_eq!(w, pw);
    let at = at.min(rows - h);
    px[at * w * 4..(at + h) * w * 4].to_vec()
}

/// How many rows of a joined picture are the page's own, row for row from its top (a row is,
/// when nearly all its pixels are, give or take a little colour matching on the way to the
/// screen and back).
fn like_page(img: &Image) -> usize {
    like_page_at(&img.px, img.w as usize, 0)
}

/// How many rows of a picture `w` px wide are the page scrolled to `at`, row for row.
fn like_page_at(px: &[u8], w: usize, at: usize) -> usize {
    let Some((pw, rows, page)) = PAGE_PX.get().map(|p| (p.0, p.1, &p.2)) else { return 0 };
    if w != pw {
        return 0;
    }
    px.chunks_exact(w * 4)
        .enumerate()
        .take_while(|(y, _)| at + y < rows)
        .filter(|(y, row)| {
            let want = &page[(at + y) * w * 4..(at + y + 1) * w * 4];
            let near = row.chunks_exact(4).zip(want.chunks_exact(4)).filter(|(p, q)| (0..3).all(|c| p[c].abs_diff(q[c]) <= 8));
            near.count() * 100 >= w * 95
        })
        .count()
}

/// How many rows of a picture `w` px wide are, to the byte, those of the page scrolled to
/// `at` as the window was given them. (Only for what the log says: a screen in other colours
/// than sRGB may change them a little; what the joining needs is that the same rows come out
/// the same wherever they are on the screen: `same_moved`.)
fn exact_rows(px: &[u8], w: usize, at: usize) -> usize {
    let Some((pw, rows, page)) = PAGE_PX.get().map(|p| (p.0, p.1, &p.2)) else { return 0 };
    if w != pw {
        return 0;
    }
    px.chunks_exact(w * 4)
        .enumerate()
        .take_while(|(y, _)| at + y < rows)
        .filter(|(y, row)| row.chunks_exact(4).zip(page[(at + y) * w * 4..].chunks_exact(4)).all(|(p, q)| p[..3] == q[..3]))
        .count()
}

/// Of the rows two pictures (`w` px wide) share when the page moved `d` rows between them, how
/// many came out the very same bytes: what the joining needs.
fn same_moved(before: &[u8], after: &[u8], w: usize, d: usize) -> (usize, usize) {
    let row = w * 4;
    let rows = (before.len() / row).saturating_sub(d);
    ((0..rows).filter(|y| after[y * row..(y + 1) * row] == before[(y + d) * row..(y + d + 1) * row]).count(), rows)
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
    let rows = page(pw, rows, k as f32).1;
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
        "whole page test: first look: {} of {ph} rows are the page's; looked at {}; its window {n}: visible {visible}, sharing type {sharing}, kept out of Skyshot's captures {}, among the windows the system can capture {listed:?}",
        seen.map(|(r, e)| format!("{r} ({e} to the byte)")).unwrap_or("none (no picture)".into()),
        lens.depth().words(),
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
    /// The first picture again, with the page at its top: what the looks after it are held
    /// against (do the rows that moved come out the same bytes?).
    top: Option<Vec<u8>>,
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
        let moved = self.top.as_ref().filter(|t| t.len() == px.len() && drawn < rows).map(|t| same_moved(t, &px, pw as usize, drawn));
        super::log(&format!(
            "whole page test: auto look: the page at {at} px (drawn at {drawn}); rows of the picture that are the page there {} of {rows} ({} to the byte); rows that moved {drawn} the same bytes as in the first picture {moved:?}; looked at {}",
            like_page_at(&px, pw as usize, drawn.min(at)),
            exact_rows(&px, pw as usize, drawn.min(at)),
            self.lens.depth().words()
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
        self.top = Some(first.clone());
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
        let mut own = Own { lens: Lens::new(x, y, w, h), first: None, top: None, notch, end: rows - ph };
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
        // (the sound test's window is a test page too)
        super::soundtest::draw(dirty);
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

    /// The page the tests use: as the live test makes it on a Retina screen.
    fn made() -> &'static (usize, usize, Vec<u8>) {
        page(960, 720 * 3 + 1200, 2.0)
    }

    /// A step that the screen made noisy as macOS's eight-bit pictures were in the live trial:
    /// colours other than black and white a step up or down, by a pattern 32 pixels square
    /// that stays where it is on the screen.
    fn stepped(mut px: Vec<u8>, w: usize) -> Vec<u8> {
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % w % 32, i / w % 32);
            let t = (x * 37 + y * 11 + (x * y) % 7) % 5;
            for c in p[..3].iter_mut() {
                if *c != 0 && *c != 255 {
                    *c = match t {
                        0 => c.saturating_sub(1),
                        1 => c.saturating_add(1),
                        _ => *c,
                    };
                }
            }
        }
        px
    }

    #[test]
    fn the_test_page_is_a_page_and_knows_itself() {
        let &(w, rows, _) = made();
        let h = 720;
        let img = Image { w: w as u32, h: h as u32, px: view_of(w, h, 0) };
        assert_eq!(like_page(&img), h);
        assert_eq!(exact_rows(&img.px, w, 0), h);
        // (the page from further down is not the page from its top: some rows are, the blank
        // ones between lines, as on any page)
        assert!(like_page(&Image { w: w as u32, h: h as u32, px: view_of(w, h, 37) }) < h / 2);
        // it is mostly white, with words in antialiased greys, and every line is its own
        let px = &made().2;
        let white = px.chunks_exact(4).filter(|p| p[..3] == [255, 255, 255]).count();
        // (the edges of the letters: neither the paper nor the ink, nor a flat colour)
        let between = px.chunks_exact(4).filter(|p| p[1] > 40 && p[1] < 200).count();
        assert!(white * 2 > rows * w && between > rows * w / 100, "white {white}, edges {between}");
        let lines: Vec<&[u8]> = (0..rows / 52).map(|i| &px[i * 52 * w * 4..(i + 1) * 52 * w * 4]).collect();
        for (i, l) in lines.iter().enumerate() {
            assert!(!lines[..i].contains(l), "line {i} is like one before it");
        }
    }

    /// The automatic capture over the test page, its pictures as the window shows them: the
    /// whole page, every row once. (What the live test adds is the screen in between.)
    #[test]
    fn auto_joins_the_test_page_whole() {
        let &(w, rows, ref px) = made();
        let h = 720;
        struct Over<'a> {
            px: &'a [u8],
            w: usize,
            h: usize,
            at: usize,
            end: usize,
            noisy: bool,
        }
        impl hand::Pager for Over<'_> {
            fn wheel(&mut self, n: i32) {
                self.at = (self.at as i64 + n as i64 * 80).clamp(0, self.end as i64) as usize;
            }
            fn wait(&mut self, _ms: u64) {}
            fn grab(&mut self) -> Option<Vec<u8>> {
                let v = self.px[self.at * self.w * 4..(self.at + self.h) * self.w * 4].to_vec();
                Some(if self.noisy { stepped(v, self.w) } else { v })
            }
            fn stops(&mut self) -> Option<&'static str> {
                None
            }
            fn px_per_notch(&self) -> Option<f64> {
                Some(80.0)
            }
        }
        let mut p = Over { px, w, h, at: 0, end: rows - h, noisy: false };
        let page = hand::auto(&mut p, w, h, 2.0, 60_000, 400).expect("a page");
        assert!(!page.part && page.rows == rows, "{} of {rows} rows, a part {}", page.rows, page.part);
        if page.px != *px {
            let row = w * 4;
            let bad: Vec<usize> = (0..rows).filter(|y| page.px[y * row..(y + 1) * row] != px[y * row..(y + 1) * row]).collect();
            let cols: Vec<usize> = bad.first().map(|y| (0..w).filter(|x| page.px[y * row + x * 4..][..3] != px[y * row + x * 4..][..3]).collect()).unwrap_or_default();
            if let Ok(d) = std::env::var("SKYSHOT_PAGE_DUMP") {
                let _ = std::fs::write(format!("{d}/page.png"), crate::output::encode_png_at(&Image { w: w as u32, h: rows as u32, px: px.clone() }, 100).unwrap_or_default());
                let _ = std::fs::write(format!("{d}/joined.png"), crate::output::encode_png_at(&Image { w: w as u32, h: rows as u32, px: page.px.clone() }, 100).unwrap_or_default());
            }
            panic!("the page itself: {} rows differ, from {:?} to {:?}; in the first, columns {:?}..{:?} ({})", bad.len(), bad.first(), bad.last(), cols.first(), cols.last(), cols.len());
        }
        // Through pictures stepped by where they lie on the screen, as the eight-bit ones of
        // the live trial were, the same page cannot be joined: why the lens looks deeper.
        let mut p = Over { px, w, h, at: 0, end: rows - h, noisy: true };
        let page = hand::auto(&mut p, w, h, 2.0, 60_000, 400).expect("a first picture");
        assert!(page.part && page.rows == h, "stepped pictures do not join: {} rows", page.rows);
        // (unless the page moves by the pattern's own 32 pixels)
        let (a, b) = (stepped(view_of(w, h, 0), w), stepped(view_of(w, h, 64), w));
        assert_eq!(same_moved(&a, &b, w, 64), (h - 64, h - 64));
        let b = stepped(view_of(w, h, 80), w);
        assert!(same_moved(&a, &b, w, 80).0 < (h - 80) / 2);
    }

    /// By hand over the test page, a few rows at a time as a hand scrolls, with pauses: the
    /// page from its top to where it was scrolled, every row once.
    #[test]
    fn by_hand_joins_the_test_page_whole() {
        let &(w, rows, ref px) = made();
        let h = 720;
        let mut j = hand::Joiner::new(view_of(w, h, 0), w, h, 2.0, 60_000, true);
        let (mut at, mut i) = (0, 0usize);
        while at + h + 40 < rows {
            at += [13, 0, 27, 9, 40, 0, 22][i % 7];
            i += 1;
            j.push(view_of(w, h, at), None);
        }
        assert!(!j.lost());
        let (out, got) = j.finish();
        assert_eq!(got, at + h);
        assert!(out == px[..got * w * 4], "the page itself");
    }

    /// By hand as the live test scrolls: down, a rest, a jump further than the area (nothing
    /// in common with the picture before), back, and on. The jump is never joined (lines of
    /// text over other lines fit in their empty strips only), and the page comes out whole.
    #[test]
    fn by_hand_never_joins_a_jump_out_of_reach_over_lines_of_text() {
        let &(w, _, ref px) = made();
        let h = 720;
        let mut j = hand::Joiner::new(view_of(w, h, 0), w, h, 2.0, 60_000, true);
        for at in (14..=560).step_by(14) {
            assert!(matches!(j.push(view_of(w, h, at), None), hand::Step::Added(_) | hand::Step::Same), "at {at}");
        }
        let before = j.height();
        for _ in 0..3 {
            let step = j.push(view_of(w, h, 560 + 2 * h), None);
            assert!(matches!(step, hand::Step::Lost | hand::Step::Unsure), "the jump is not joined: {step:?}");
            assert_eq!(j.height(), before);
        }
        for at in (560..=960).step_by(16) {
            j.push(view_of(w, h, at), None);
        }
        assert!(!j.lost());
        let (out, got) = j.finish();
        assert_eq!(got, 960 + h);
        assert!(out == px[..got * w * 4], "the page itself");
    }
}
