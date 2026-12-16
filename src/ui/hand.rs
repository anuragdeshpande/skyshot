//! Whole page, scrolled by hand: the user scrolls the page (the wheel, the scroll bar, the
//! keys), the chosen area is photographed again and again, and what passes is joined into one
//! picture with the same matching as the automatic scrolling capture (ui/stitch.rs).
//!
//! Here is everything that is the same on every system: the joining (`Joiner`), what a click
//! and a key mean while it runs (`Clicks`, `Keys`), and the small control beside the area (a
//! capsule with the picture's height and Done). Photographing the area, the control's window
//! (left out of what is captured, never taking the keyboard) and seeing the mouse and the keys
//! without taking them from the page are the platform's (src/win/scroll.rs).

use crate::draw::*;
use crate::text::{self, Font};
use crate::ui::stitch::{clear_leaving_side, paint_sides, row_bands, settled, settled_fuzzy, shift_checked, shift_fuzzy, shift_sure, still_bottom, still_bottom_fuzzy, still_sides, Moved, BANDS};
use std::collections::HashMap;
use tiny_skia::PixmapMut;

/// What one more picture of the area did to the joined picture.
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum Step {
    /// The page did not move (a pause): nothing was added.
    Same,
    /// The page moved on by so many rows, and they were added.
    Added(usize),
    /// The page was scrolled back up, to rows that are already there: nothing was added.
    Back,
    /// The picture could not be lined up with the last one joined (scrolled too far at once,
    /// or the page changed): nothing was added, and the place is kept for when it comes back.
    Lost,
    /// The picture lines up with the last one joined at more than one distance, and nothing
    /// tells which is the right one (a page that repeats): nothing was added, as when lost,
    /// rather than rows be left out or shown twice without a word.
    Unsure,
    /// The picture is as tall as it may be: nothing more is added.
    Full,
}

impl Step {
    /// What it was, in words, for the log.
    pub fn words(self) -> &'static str {
        match self {
            Step::Same => "the page did not move",
            Step::Added(_) => "joined",
            Step::Back => "back up the page",
            Step::Lost => "no distance fits",
            Step::Unsure => "more than one distance fits, none clearly",
            Step::Full => "at the height limit",
        }
    }
}

/// Joins the pictures of the area as the page moves under it.
///
/// The picture joined last is the place kept: a new one is lined up with it. Moved on, its
/// new rows are added and it becomes the place kept; the same or scrolled back, nothing is
/// added and the place stays, so nothing is ever added twice.
///
/// The automatic scrolling capture joins its pictures with this too (`by_hand` false): it
/// only ever moves on, by about as far as it asked the page to, a good stretch every time.
pub struct Joiner {
    by_hand: bool,
    w: usize,
    h: usize,
    row: usize,
    max_rows: usize,
    /// The rows at the bottom that stand still (a bar, a window's rounded corners): kept back
    /// and added once at the end. How high it is shows when the page first moves.
    bottom: usize,
    started: bool,
    out: Vec<u8>,
    prev: Vec<u8>,
    prev_bands: Vec<[u64; BANDS]>,
    full: bool,
    lost: bool,
    // What stands still at the sides (a sidebar) is shown once, at the top, as in the
    // automatic capture. It is looked for across a good stretch of page (a third of the
    // area), never between two pictures a few rows apart, where a margin with little in it
    // would pass for one: the picture that stretch began with, and where its rows begin.
    gap: usize,
    side_from: Vec<u8>,
    side_at: usize,
    last_at: usize,
    sides: (usize, usize),
    steady: (usize, usize),
    seen: (HashMap<usize, u32>, HashMap<usize, u32>),
    still: (Option<Vec<u8>>, Option<Vec<u8>>),
}

impl Joiner {
    /// Begins with the first picture of the area (`w` by `h`, four bytes a pixel). `max_rows`:
    /// the tallest the joined picture may get.
    pub fn new(first: Vec<u8>, w: usize, h: usize, scale: f32, max_rows: usize, by_hand: bool) -> Joiner {
        let row = w * 4;
        let bottom = ((24.0 * scale) as usize).min(h / 4);
        let out = first[..(h - bottom) * row].to_vec();
        Joiner {
            by_hand,
            w,
            h,
            row,
            max_rows,
            bottom,
            started: false,
            prev_bands: row_bands(&first, w, h),
            side_from: first.clone(),
            side_at: out.len(),
            last_at: out.len(),
            out,
            prev: first,
            full: false,
            lost: false,
            gap: (18.0 * scale) as usize,
            sides: (0, 0),
            steady: (0, 0),
            seen: Default::default(),
            still: (None, None),
        }
    }

    /// How tall the joined picture is now, with the bottom edge that is added at the end.
    pub fn height(&self) -> usize {
        self.out.len() / self.row + self.bottom
    }

    /// How many rows are joined so far, without the bottom edge, and how high that edge is.
    pub fn rows(&self) -> (usize, usize) {
        (self.out.len() / self.row, self.bottom)
    }

    /// How wide the still sides were in the last stretch, and the width they had most often.
    pub fn sides(&self) -> ((usize, usize), (usize, usize)) {
        (self.sides, self.steady)
    }

    /// Whether this picture is the one joined last, but for a few rows: the page did not move.
    pub fn same(&self, cur: &[u8]) -> bool {
        settled(cur, &self.prev, self.w)
    }

    /// The picture joined last: the next one is lined up with it.
    pub fn last(&self) -> &[u8] {
        &self.prev
    }

    /// Whether it stopped at the height limit.
    pub fn full(&self) -> bool {
        self.full
    }

    /// Whether the last picture could not be lined up (the picture ends where it last could).
    pub fn lost(&self) -> bool {
        self.lost
    }

    /// One more picture of the area. `near`: how far the page was asked to move. By hand
    /// nobody asked: every distance is looked at, up and down, and one that is not clearly
    /// the right one (a page that repeats) is not taken (`Step::Unsure`).
    pub fn push(&mut self, cur: Vec<u8>, near: Option<usize>) -> Step {
        if self.full {
            return Step::Full;
        }
        if cur.len() != self.prev.len() {
            return Step::Lost;
        }
        if self.same(&cur) {
            self.lost = false;
            return Step::Same;
        }
        let bands = row_bands(&cur, self.w, self.h);
        // (the first time the page moves shows how much of the bottom stands still)
        let mut bottom = if self.started { self.bottom } else { self.bottom.max(still_bottom(&self.prev_bands, &bands).min(self.h / 3)) };
        // (the automatic capture only ever moves on, by about as far as it asked the page to;
        // and on a page that repeats, a guess that fits is not yet the distance: `Unsure`)
        let exact = if self.by_hand {
            shift_sure(&self.prev_bands, &bands, bottom)
        } else {
            shift_checked(&self.prev_bands, &bands, bottom, near.unwrap_or(0))
        };
        let moved = match exact {
            Moved::Nowhere => {
                if settled_fuzzy(&self.prev, &cur, self.w) {
                    self.lost = false;
                    return Step::Same;
                }
                if !self.started {
                    bottom = self.bottom.max(still_bottom_fuzzy(&self.prev, &cur, self.w, self.h).min(self.h / 3));
                }
                let fuzzy = shift_fuzzy(&self.prev, &cur, self.w, self.h, bottom);
                if !self.by_hand && matches!(fuzzy, Moved::Back(_)) {
                    Moved::Nowhere
                } else {
                    fuzzy
                }
            }
            m => m,
        };
        let (d, back) = match moved {
            Moved::On(d) => (d, false),
            Moved::Back(d) => (d, true),
            Moved::Unsure | Moved::Nowhere => {
                self.lost = true;
                return if moved == Moved::Unsure { Step::Unsure } else { Step::Lost };
            }
        };
        self.lost = false;
        if back {
            // (rows that are there already: the place kept stays where the picture ends)
            return Step::Back;
        }
        if !self.started {
            self.started = true;
            self.bottom = bottom;
            self.out.truncate((self.h - bottom) * self.row);
            (self.side_at, self.last_at) = (self.out.len(), self.out.len());
        }
        // (room is kept for the bottom edge: the limit is the whole picture's)
        if self.out.len() / self.row + d + self.bottom > self.max_rows {
            self.full = true;
            return Step::Full;
        }
        // The last d rows of the new picture (above its bottom edge) are new.
        let content = self.h - self.bottom;
        self.out.extend_from_slice(&cur[(content - d) * self.row..content * self.row]);
        self.prev = cur;
        self.prev_bands = bands;
        // (by hand the page comes a few rows at a time: the sides are looked for across a
        // third of the area; the automatic capture moves that far every time)
        if !self.by_hand || (self.out.len() - self.side_at) / self.row >= content / 3 {
            self.seal();
        }
        Step::Added(d)
    }

    /// What stood still at the sides since `side_from` is left plain in the rows added since
    /// (it was shown at the top), as each step of the automatic capture does.
    fn seal(&mut self) {
        let (w, content, at) = (self.w, self.h - self.bottom, self.side_at);
        let d = (self.out.len() - at) / self.row;
        let cur = &self.prev;
        let (mut left, mut right) = still_sides(&self.side_from, cur, w, content, self.gap);
        // Scrolled by hand the page may have moved by just as far as it repeats (rows of a
        // table that look alike): then most of it seems to have stood still, and is the page
        // all the same. A column that is found again that many rows up moved with the page,
        // or cannot be told from it: a side reaches no further in than the last column that
        // is not. (The automatic capture joins as it always did.)
        if self.by_hand && d + 16 <= content && left + right > 0 {
            let row = self.row;
            let stood = |x: usize| (0..content - d).filter(|y| cur[y * row + x * 4..][..3] != self.side_from[(y + d) * row + x * 4..][..3]).count() >= 4;
            left = (0..left).rev().find(|x| stood(*x)).map(|x| x + 1).unwrap_or(0);
            right = (w - right..w).find(|x| stood(*x)).map(|x| w - x).unwrap_or(0);
        }
        paint_sides(cur, &mut self.out[at..], w, content, left, right);
        // A sidebar that only comes to rest after a while was caught on its way by the stretch
        // before, and would show a second time there.
        if left > self.sides.0 || right > self.sides.1 {
            paint_sides(cur, &mut self.out[self.last_at..at], w, content, left.max(self.sides.0), right.max(self.sides.1));
        }
        // And one that stood still and now leaves is not shown again on its way out.
        match &self.still.0 {
            Some(pic) if left + 2 < self.steady.0 => clear_leaving_side(pic, cur, &mut self.out[at..], w, content, d, left, self.steady.0),
            _ => {}
        }
        match &self.still.1 {
            Some(pic) if right + 2 < self.steady.1 => clear_leaving_side(pic, cur, &mut self.out[at..], w, content, d, w - self.steady.1, w - right),
            _ => {}
        }
        // (the width a side had most often)
        for (width, seen, usual) in [(left, &mut self.seen.0, &mut self.steady.0), (right, &mut self.seen.1, &mut self.steady.1)] {
            if width > 0 {
                *seen.entry(width / 4).or_insert(0u32) += 1;
                let most = seen.iter().max_by_key(|(k, n)| (**n, **k)).map(|(k, _)| *k).unwrap_or(0);
                if most == width / 4 {
                    *usual = width;
                }
            }
        }
        if left > 0 && left + 2 >= self.steady.0 {
            self.still.0 = Some(cur.clone());
        }
        if right > 0 && right + 2 >= self.steady.1 {
            self.still.1 = Some(cur.clone());
        }
        self.sides = (left, right);
        self.last_at = at;
        self.side_from = cur.clone();
        self.side_at = self.out.len();
    }

    /// The joined picture: its bytes and its height.
    pub fn finish(mut self) -> (Vec<u8>, usize) {
        let content = self.h - self.bottom;
        let tail = (self.out.len() - self.side_at) / self.row;
        if tail >= (content / 8).max(16) {
            self.seal();
        } else if tail > 0 {
            // (too short a stretch to look for sides in: those of the stretch before)
            paint_sides(&self.prev, &mut self.out[self.side_at..], self.w, content, self.sides.0, self.sides.1);
        }
        self.out.extend_from_slice(&self.prev[content * self.row..]);
        let h = self.out.len() / self.row;
        (self.out, h)
    }

    /// Downsamples the stitched image so far (including the pinned bottom edge) into a
    /// compact BGRX preview `(pw, ph, px)` of width `target_w` and at most `max_h` rows.
    /// Once taller than `max_h`, anchors to the newest bottom rows at crisp `target_w`.
    pub fn render_preview(&self, target_w: usize, max_h: usize) -> Option<(usize, usize, Vec<u8>)> {
        if self.w == 0 || target_w == 0 || max_h == 0 || self.row == 0 {
            return None;
        }
        let out_rows = self.out.len() / self.row;
        let total_h = out_rows + self.bottom;
        if total_h == 0 {
            return None;
        }
        let scale = target_w as f64 / self.w as f64;
        let full_scaled_h = ((total_h as f64 * scale).round() as usize).max(1);
        let (src_start, src_span, out_h) = if full_scaled_h <= max_h {
            (0usize, total_h, full_scaled_h)
        } else {
            let span = ((max_h as f64 / scale).round() as usize).clamp(1, total_h);
            (total_h - span, span, max_h)
        };
        let row_slice = |sy: usize| -> &[u8] {
            if sy < out_rows {
                &self.out[sy * self.row..(sy + 1) * self.row]
            } else {
                let by = self.h - self.bottom + (sy - out_rows);
                &self.prev[by * self.row..(by + 1) * self.row]
            }
        };
        let mut px = vec![0u8; target_w * out_h * 4];
        for dy in 0..out_h {
            let y0 = src_start + (dy * src_span) / out_h;
            let y1 = (src_start + ((dy + 1) * src_span) / out_h).max(y0 + 1).min(total_h);
            let ym = (y0 + y1) / 2;
            let r0 = row_slice(y0);
            let rm = row_slice(ym);
            let dst = &mut px[dy * target_w * 4..(dy + 1) * target_w * 4];
            for dx in 0..target_w {
                let x0 = (dx * self.w) / target_w;
                let x1 = (((dx + 1) * self.w) / target_w).max(x0 + 1).min(self.w);
                let xm = (x0 + x1) / 2;
                let p0 = &r0[x0 * 4..x0 * 4 + 4];
                let p1 = &r0[xm * 4..xm * 4 + 4];
                let p2 = &rm[x0 * 4..x0 * 4 + 4];
                let p3 = &rm[xm * 4..xm * 4 + 4];
                let di = dx * 4;
                for c in 0..3 {
                    dst[di + c] = ((p0[c] as u16 + p1[c] as u16 + p2[c] as u16 + p3[c] as u16 + 2) >> 2) as u8;
                }
                dst[di + 3] = 255;
            }
        }
        Some((target_w, out_h, px))
    }
}

/// How scrolling by hand ends.
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum End {
    /// A click or Enter: the picture is joined and goes out as any whole page does.
    Done,
    /// Esc: nothing is kept.
    Cancel,
}

/// What becomes of something the mouse did while the page is scrolled by hand.
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum Pass {
    /// It is the page's.
    Through,
    /// The page never sees it.
    Swallow,
    /// It is the page's, and before it the button is pressed for the page where it really
    /// went down: what looked like a click became a drag (the scroll bar's thumb).
    Press(i32, i32),
    /// The page never sees it: it was the click that ends the capture.
    Finish,
}

/// The left button while the page is scrolled by hand. A click anywhere ends the capture and
/// never reaches the page; a drag is the page's (its scroll bar is dragged to scroll it). The
/// press is held back until it is known which of the two it is.
#[derive(Default)]
pub struct Clicks {
    held: Option<(i32, i32)>,
    dragging: bool,
}

impl Clicks {
    pub fn down(&mut self, x: i32, y: i32) -> Pass {
        self.held = Some((x, y));
        self.dragging = false;
        Pass::Swallow
    }

    /// The pointer moved; `far`: how far from the press (in pixels) makes it a drag.
    pub fn moved(&mut self, x: i32, y: i32, far: i32) -> Pass {
        match self.held {
            Some((px, py)) if (x - px).abs() > far || (y - py).abs() > far => {
                self.held = None;
                self.dragging = true;
                Pass::Press(px, py)
            }
            _ => Pass::Through,
        }
    }

    /// The wheel. Until the first picture of the page is taken (`ready`) it is kept from the
    /// page: no row is scrolled away before it was seen.
    pub fn wheel(&self, ready: bool) -> Pass {
        if ready {
            Pass::Through
        } else {
            Pass::Swallow
        }
    }

    /// Whether the page is being dragged (its scroll bar's thumb).
    pub fn dragging(&self) -> bool {
        self.dragging
    }

    pub fn up(&mut self) -> Pass {
        if self.held.take().is_some() {
            Pass::Finish
        } else if std::mem::take(&mut self.dragging) {
            // (the end of a drag the page was given)
            Pass::Through
        } else {
            // (the end of a press from before it began, the click that chose "By hand")
            Pass::Through
        }
    }
}

/// Enter and Esc while the page is scrolled by hand: Enter ends it, Esc cancels it, and
/// neither reaches the page (Enter would follow a link there). A key that was already down
/// when it began (the Enter that chose "By hand") means nothing until it has been let go, and
/// with Ctrl, Alt or the system's key held both are the system's own shortcuts.
pub struct Keys {
    /// Enter and Esc: whether each may mean something (it has been seen up).
    armed: [bool; 2],
    /// The key whose press was taken: its release is taken too.
    took: [bool; 2],
}

impl Keys {
    /// `enter_down`, `esc_down`: whether they are held as it begins.
    pub fn new(enter_down: bool, esc_down: bool) -> Keys {
        Keys { armed: [!enter_down, !esc_down], took: [false; 2] }
    }

    /// A key went down or up (`esc`: Esc, else Enter); `mods`: with Ctrl, Alt or the system's
    /// key held. Whether the page is kept from seeing it, and what it ends.
    pub fn key(&mut self, esc: bool, down: bool, mods: bool) -> (bool, Option<End>) {
        let k = esc as usize;
        if !down {
            self.armed[k] = true;
            return (std::mem::take(&mut self.took[k]), None);
        }
        if !self.armed[k] || mods {
            return (false, None);
        }
        // (held down it repeats: taken every time, and it ended it the first time)
        let first = !std::mem::replace(&mut self.took[k], true);
        (true, first.then_some(if esc { End::Cancel } else { End::Done }))
    }
}

/// What scrolling by hand needs before it may begin, in the order it is got: the control's
/// window, the picture it is drawn into, the clock that draws it, and the watch on the mouse
/// and on the keys. Without any one of them there would be no way to end it.
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum Need {
    Window,
    Surface,
    Timer,
    Mouse,
    Keys,
}

pub const NEEDS: [Need; 5] = [Need::Window, Need::Surface, Need::Timer, Need::Mouse, Need::Keys];

/// Gets and gives back what scrolling by hand needs (the platform's; a made-up one in tests).
pub trait Setup {
    /// Gets it; whether it is there.
    fn get(&mut self, need: Need) -> bool;
    /// Gives back what was got.
    fn free(&mut self, need: Need);
}

/// Gets everything scrolling by hand needs, before anything is photographed. Should one of
/// them not be had, what was got before it is given back (the last first), and it is told
/// which: nothing is left behind, and nothing may begin.
pub fn set_up(s: &mut impl Setup) -> Result<(), Need> {
    for (i, need) in NEEDS.iter().enumerate() {
        if !s.get(*need) {
            for got in NEEDS[..i].iter().rev() {
                s.free(*got);
            }
            return Err(*need);
        }
    }
    Ok(())
}

/// What the capture needs of the system while it runs (the platform's; a made-up one, with a
/// clock of its own, in tests).
pub trait Rig {
    /// The time, in ms.
    fn now(&mut self) -> u64;
    fn wait(&mut self, ms: u64);
    /// Whether what was on the screen before (the overlay the area was chosen on) has left it.
    fn clear(&mut self) -> bool;
    /// A picture of the area, if the screen can be photographed just now.
    fn grab(&mut self) -> Option<Vec<u8>>;
    /// Whether the user ended it, and how.
    fn end(&mut self) -> Option<End>;
    /// Whether what lets the user end it (the control, the watch on the mouse and the keys)
    /// is still there.
    fn owned(&mut self) -> bool;
    /// What the control is to say.
    fn tell(&mut self, says: Says);
    /// A picture was joined; `still`: the page had not moved. (A control that has to leave
    /// the screen for every look comes back here, while the page rests.)
    fn rest(&mut self, _still: bool) {}
    /// Called with the updated `Joiner` after initial capture and whenever new rows are added.
    fn preview(&mut self, _join: &Joiner) {}
}

/// How scrolling by hand came out.
pub enum Outcome {
    /// Esc: nothing is kept.
    Cancelled,
    /// Not even a first picture of the page could be taken.
    Failed,
    /// The joined picture and its height. `part`: it ends before the user's last look at the
    /// page (not lined up there, the screen could no longer be photographed, or whatever
    /// could end it was gone); `cut`: it stopped at the height limit.
    Page { px: Vec<u8>, rows: usize, part: bool, cut: bool },
}

/// For how long what was on the screen before is waited for to leave it (ms).
const FENCE_MS: u64 = 600;
/// From one look at the page to the next (ms): about thirty a second, since the page may be
/// flung and two looks in a row must overlap.
const LOOK_MS: u64 = 30;
/// After so many looks in a row that gave no picture it ends with what there is.
const BLIND: u32 = 10;

/// Scrolling by hand from beginning to end: the first picture of the page is taken as soon
/// as the screen is clear (and only then does the control say how tall it is: until then it
/// says "Preparing…", and the wheel is kept from the page), then the area is looked at again
/// and again while the user scrolls, until it is ended.
///
/// Esc before the first picture: nothing is read at all. A look that gives no picture later
/// on (the screen locked, a display changing) loses nothing: what was joined until then is
/// kept, and is said to be a part. And should whatever lets the user end it be gone, it ends
/// by itself, with what there is.
pub fn session(rig: &mut impl Rig, w: usize, h: usize, scale: f32, max_rows: usize) -> Outcome {
    rig.tell(Says::Preparing);
    let began = rig.now();
    loop {
        if rig.end() == Some(End::Cancel) {
            return Outcome::Cancelled;
        }
        if !rig.owned() {
            return Outcome::Failed;
        }
        if rig.clear() || rig.now().saturating_sub(began) >= FENCE_MS {
            break;
        }
        rig.wait(10);
    }
    let Some(first) = rig.grab().filter(|px| px.len() == w * h * 4) else { return Outcome::Failed };
    let mut join = Joiner::new(first, w, h, scale, max_rows, true);
    rig.preview(&join);
    rig.tell(Says::Height(join.height()));
    let (mut blind, mut fault) = (0, false);
    loop {
        let end = rig.end();
        if end == Some(End::Cancel) {
            return Outcome::Cancelled;
        }
        // (ended: the page as it stands now is looked at once more)
        let gone = end.is_none() && !rig.owned();
        let over = end.is_some() || gone;
        fault |= gone;
        let t0 = rig.now();
        match rig.grab() {
            Some(px) => {
                blind = 0;
                let step = join.push(px, None);
                if matches!(step, Step::Added(_)) {
                    rig.preview(&join);
                }
                rig.tell(if join.full() {
                    Says::Full
                } else if join.lost() {
                    Says::Lost
                } else {
                    Says::Height(join.height())
                });
                if !over {
                    rig.rest(step == Step::Same);
                }
            }
            None => {
                blind += 1;
                if over || blind >= BLIND {
                    fault = true;
                    break;
                }
            }
        }
        if over {
            break;
        }
        let took = rig.now().saturating_sub(t0);
        rig.wait(LOOK_MS.saturating_sub(took).max(4));
    }
    let (part, cut) = (join.lost() || fault, join.full());
    let (px, rows) = join.finish();
    Outcome::Page { px, rows, part, cut }
}

// ------------------------------------------------------------------ scrolled by the wheel

/// What the automatic scrolling capture needs of the system (the platform's; a made-up page in
/// tests).
pub trait Pager {
    /// Turns the wheel over the area by so many notches: down the page, or up when negative.
    fn wheel(&mut self, notches: i32);
    fn wait(&mut self, ms: u64);
    /// A picture of the area, if the screen can be photographed just now.
    fn grab(&mut self) -> Option<Vec<u8>>;
    /// Whether the user wants it to stop (Esc, a click, the mouse moved), and why.
    fn stops(&mut self) -> Option<&'static str>;
    /// What each step did, for `SKYSHOT_LOG`.
    fn log(&mut self, _line: &str) {}
    /// How many rows of the area one notch moves the page, when the system knows it (a Mac's
    /// wheel is posted in points: a notch is as many as it posts). Else the first step finds
    /// out, from a guess of 100 at 100 % (three lines of a Windows wheel).
    fn px_per_notch(&self) -> Option<f64> {
        None
    }
    /// Whether the two pictures of a step that could not be joined are wanted (`unjoined`):
    /// for looking into it in a test, never in an ordinary run.
    fn keeps_unjoined(&self) -> bool {
        false
    }
    /// The picture joined last and the one that could not be joined to it (`w` by `h`).
    fn unjoined(&mut self, _prev: &[u8], _cur: &[u8], _w: usize, _h: usize) {}
}

/// A page the automatic capture joined: its bytes and height. `part`: it ends before the end
/// of the page (a step that could not be lined up for sure, a look at the screen that gave no
/// picture, the most steps); `cut`: at the height limit; `stopped`: by the user.
pub struct Paged {
    pub px: Vec<u8>,
    pub rows: usize,
    pub part: bool,
    pub cut: bool,
    pub stopped: bool,
}

/// Turns the wheel and returns the area's picture once the page has come to rest: smooth
/// scrolling has settled when two pictures in a row are (all but) the same. (Only a few
/// looks: a page with something that never stops moving, a spinner or a film, must not hold
/// every step up.)
fn wheel_and_look(p: &mut impl Pager, w: usize, notches: i32) -> Option<Vec<u8>> {
    p.wheel(notches);
    p.wait(150);
    let mut cur = p.grab()?;
    for _ in 0..4 {
        p.wait(60);
        let again = p.grab()?;
        let done = settled(&again, &cur, w);
        cur = again;
        if done {
            break;
        }
    }
    Some(cur)
}

/// The automatic scrolling capture from its first picture to the end of the page: the wheel
/// turns, the area is photographed, and each picture is joined to the last (`Joiner`, told how
/// far the page was asked to move). None only when not even a first picture could be had.
///
/// How far one notch moves the page is not known beforehand (it differs from program to
/// program): the first step is a single notch and is measured; after that each step takes as
/// many notches as make about two thirds of the area: few pictures, and two in a row still
/// overlap enough to be lined up.
///
/// On a page that repeats a step may line up at more than one distance (`Step::Unsure`): the
/// wheel goes back up as far, and the page is moved on by half as many notches, where what
/// tells its rows apart may decide; still unsure at a single notch, the page ends with the
/// rows that were sure, said to be a part. And a look at the screen that gives no picture
/// once the page has moved on loses nothing: what was joined until then is kept, as a part.
pub fn auto(p: &mut impl Pager, w: usize, h: usize, scale: f32, max_rows: usize, max_steps: usize) -> Option<Paged> {
    let first = p.grab().filter(|px| px.len() == w * h * 4)?;
    let mut join = Joiner::new(first, w, h, scale, max_rows, false);
    let mut notches = 1;
    let mut per_notch = p.px_per_notch().filter(|n| *n >= 1.0).unwrap_or(100.0 * scale as f64);
    let (mut part, mut cut, mut stopped) = (false, false, false);
    // (whether the page has moved on yet: before, a look that fails fails it all, as ever)
    let mut on = false;
    for i in 0..=max_steps {
        if i == max_steps {
            p.log("scroll: the most steps were taken: stopped");
            part = true;
            break;
        }
        // (the first look comes after the pointer was put in place)
        if let Some(why) = p.stops() {
            p.log(&format!("scroll: stopped by {why}"));
            stopped = true;
            break;
        }
        // (room is kept for one more strip and the bottom edge: the limit is the whole picture's)
        if i > 0 && join.rows().0 + h >= max_rows {
            p.log("scroll: stopped at the height limit");
            cut = true;
            break;
        }
        let mut cur = wheel_and_look(p, w, notches);
        if cur.as_ref().map(|c| join.same(c)).unwrap_or(false) {
            // Nothing moved. Before calling it the end of the page, try once more: the pointer
            // may have been moved off the page in the meantime.
            cur = wheel_and_look(p, w, notches);
            if cur.as_ref().map(|c| join.same(c)).unwrap_or(false) {
                p.log("scroll: nothing moved twice: the end of the page");
                break;
            }
        }
        let Some(cur) = cur else {
            if !on {
                p.log("scroll: the screen could not be photographed: nothing was captured");
                return None;
            }
            p.log("scroll: the screen could not be photographed: stopped, the part so far is kept");
            part = true;
            break;
        };
        let near = (per_notch * notches as f64).round() as usize;
        let kept = p.keeps_unjoined().then(|| (join.last().to_vec(), cur.clone()));
        let step = join.push(cur, Some(near));
        if let (Some((prev, cur)), Step::Unsure | Step::Lost) = (&kept, step) {
            p.unjoined(prev, cur, w, h);
        }
        let (_, bottom) = join.rows();
        p.log(&format!("scroll: {notches} notch(es), picture {w}x{h}, bottom {bottom} px, expected {near} px, content moved {:?} px ({})", if let Step::Added(d) = step { Some(d) } else { None }, step.words()));
        match step {
            Step::Added(d) => {
                let ((left, right), steady) = join.sides();
                p.log(&format!("scroll: still sides {left} and {right} px (settled at {} and {})", steady.0, steady.1));
                // (a step cut short by the end of the page says nothing about the wheel)
                if d as f64 >= per_notch * notches as f64 * 0.6 || !on {
                    per_notch = d as f64 / notches as f64;
                }
                on = true;
                notches = (((h - bottom) as f64 * 0.66 / per_notch).floor() as i32).clamp(1, 40);
            }
            Step::Unsure if notches > 1 => {
                // (back to where the last picture joined was taken, and on by less)
                p.log("scroll: this step lines up at more than one distance: back up, and a shorter step");
                if wheel_and_look(p, w, -notches).is_none() {
                    p.log("scroll: the screen could not be photographed: stopped, the part so far is kept");
                    part = true;
                    break;
                }
                notches = (notches / 2).max(1);
            }
            _ => {
                p.log("scroll: this step could not be lined up with the last one for sure: stopped, the part so far is kept");
                part = true;
                break;
            }
        }
    }
    let (px, rows) = join.finish();
    Some(Paged { px, rows, part, cut, stopped })
}

// The control, in design units: as high as the recording's, with the same shadow round it.
pub const PW: f32 = 214.0;
pub use crate::ui::recpill::{PH, PM};
/// The Done button: from where to where along the control, and how high.
const DONE: (f32, f32, f32) = (PW - 62.0, PW - 6.0, 28.0);
/// Interactive macOS capsule dimensions (adds a compact Cancel button beside Done so
/// manual scrolling works with Screen Recording permission alone, no global event taps).
pub const PW_INTERACTIVE: f32 = 248.0;
const DONE_I: (f32, f32, f32) = (PW_INTERACTIVE - 94.0, PW_INTERACTIVE - 38.0, 28.0);
const CANCEL_I: (f32, f32, f32) = (PW_INTERACTIVE - 34.0, PW_INTERACTIVE - 6.0, 28.0);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PillHover {
    None,
    Done,
    Cancel,
}
/// How long the control takes to come in (s); with less motion it is there at once.
pub const ARRIVE: f32 = 0.18;

/// Where the control stands against the area.
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum Spot {
    Below,
    Above,
    /// Inside the area, at its bottom edge: only where the control's window is known to be
    /// left out of what is captured.
    Inside,
    /// To the right or the left of the area.
    Beside,
    /// Over the area for want of room anywhere else, and not left out of what is captured: it
    /// is taken off the screen whenever the area is looked at (`shows`).
    Aside,
}

/// The size of the control's window at this scaling (the capsule and its shadow).
pub fn size(s: f32) -> (i32, i32) {
    (((PW + 2.0 * PM) * s).round() as i32, ((PH + 2.0 * PM) * s).round() as i32)
}

/// The size of the interactive macOS control (with Done + Cancel).
pub fn size_interactive(s: f32) -> (i32, i32) {
    (((PW_INTERACTIVE + 2.0 * PM) * s).round() as i32, ((PH + 2.0 * PM) * s).round() as i32)
}

/// Where the control's window (`ww` by `wh`) goes: just under the area (l, t, r, b), else
/// just above it, else inside it at its bottom edge; kept on the screen `m` sideways.
///
/// `left_out`: whether the window is known to be left out of what is captured (the system
/// said so; before Windows 10 2004 it cannot be). Where it is not, the control never stands
/// in the area while it is looked at: beside the area then, and with no room there either,
/// over it but taken away for every look (`Spot::Aside`).
pub fn place(area: (i32, i32, i32, i32), m: (i32, i32, i32, i32), ww: i32, wh: i32, left_out: bool) -> (i32, i32, Spot) {
    let (l, t, r, b) = area;
    let x = ((l + r) / 2 - ww / 2).min(m.2 - ww).max(m.0);
    if b + wh <= m.3 {
        return (x, b, Spot::Below);
    }
    if t - wh >= m.1 {
        return (x, t - wh, Spot::Above);
    }
    if left_out {
        return (x, b - wh, Spot::Inside);
    }
    let y = ((t + b) / 2 - wh / 2).min(m.3 - wh).max(m.1);
    if r + ww <= m.2 {
        (r, y, Spot::Beside)
    } else if l - ww >= m.0 {
        (l - ww, y, Spot::Beside)
    } else {
        (x, b - wh, Spot::Aside)
    }
}

/// Whether the control is on the screen: always, but for the one that stands over the area
/// without being left out of what is captured, while the area is looked at (`looking`).
pub fn shows(spot: Spot, looking: bool) -> bool {
    spot != Spot::Aside || !looking
}

/// Whether a point of the control's window (pixels) is on Done.
pub fn on_done(px: i32, py: i32, s: f32) -> bool {
    let o = (PM * s).round();
    let (x, y) = ((px as f32 - o) / s, (py as f32 - o) / s);
    x >= DONE.0 && x < DONE.1 && (y - PH / 2.0).abs() <= DONE.2 / 2.0
}

/// Hit-tests the interactive macOS capsule (`Done` or `Cancel`).
pub fn hit_interactive(px: i32, py: i32, s: f32) -> PillHover {
    let o = (PM * s).round();
    let (x, y) = ((px as f32 - o) / s, (py as f32 - o) / s);
    if (y - PH / 2.0).abs() > DONE_I.2 / 2.0 {
        return PillHover::None;
    }
    if x >= DONE_I.0 && x < DONE_I.1 {
        PillHover::Done
    } else if x >= CANCEL_I.0 && x < CANCEL_I.1 {
        PillHover::Cancel
    } else {
        PillHover::None
    }
}

/// What the control says.
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum Says {
    /// How tall the joined picture is, in pixels.
    Height(usize),
    /// The page was scrolled too far at once to be lined up.
    Lost,
    /// The picture is as tall as it may be.
    Full,
    /// It is over: the picture is being put together.
    Saving,
    /// It has only begun: the first picture of the page is not taken yet.
    Preparing,
}

/// The words of the control: "3 240 px".
pub fn words(says: Says) -> String {
    match says {
        // (the thousands set apart; it never reaches a million: the limit is far below)
        Says::Height(n) if n >= 1000 => format!("{} {:03} px", n / 1000, n % 1000),
        Says::Height(n) => format!("{n} px"),
        Says::Lost => "Scroll back a bit".into(),
        Says::Full => "Height limit".into(),
        Says::Saving => "Saving…".into(),
        Says::Preparing => "Preparing…".into(),
    }
}

/// The room between the words and Done, in units (no word ever comes closer to it).
const GAP: f32 = 8.0;
/// Where the words begin, beside the arrow (or the warning).
const WORDS_X: f32 = 38.0;

/// The words of the control as they fit before Done at this scaling: a warning too long for its
/// room says the same in fewer words (the fonts differ from system to system).
pub fn fitted(says: Says, s: f32) -> String {
    let w = words(says);
    let room = (DONE.0 - GAP - WORDS_X) * s;
    if says == Says::Saving || (text::measure(&w, Font::Strong, s).0 as f32) <= room {
        return w;
    }
    match says {
        Says::Lost => "Scroll back".into(),
        Says::Full => "At limit".into(),
        _ => w,
    }
}

/// Whether the control warns (the page could not be lined up, the limit is reached): then a
/// warning sign in `draw::warn` stands where the arrow of Whole page stands, so that a warning
/// is never taken for the height.
pub fn warns(says: Says) -> bool {
    matches!(says, Says::Lost | Says::Full)
}

/// The control: the arrow of Whole page, what it says, and Done (`hover`: pointed at).
pub fn render(buf: &mut [u8], lw: i32, lh: i32, s: f32, says: Says, hover: bool) {
    render_with(buf, lw, lh, s, says, if hover { 1.0 } else { 0.0 });
}

/// The control with Done `hot` lit (0 to 1, eased in and out by the host; up to 1.5 held down).
pub fn render_with(buf: &mut [u8], lw: i32, lh: i32, s: f32, says: Says, hot: f32) {
    let label = fitted(says, s);
    let saving = says == Says::Saving;
    buf.fill(0);
    let o = (PM * s).round();
    let u = |v: f32| o + v * s;
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        crate::ui::recpill::capsule(&mut pm, o, PW, s);
        if !saving {
            if warns(says) {
                draw_icon(&mut pm, Icon::Warn, u(22.0), u(PH / 2.0), 18.0 * s, warn());
            } else {
                draw_icon(&mut pm, Icon::Scroll, u(22.0), u(PH / 2.0), 18.0 * s, ink());
            }
            let (x, y, w, h) = (u(DONE.0), u((PH - DONE.2) / 2.0), (DONE.1 - DONE.0) * s, DONE.2 * s);
            fill_rrect(&mut pm, x, y, w, h, h / 2.0, layer(), la(32));
            hover_tile(&mut pm, x, y, w, h, h / 2.0, hot, false, true, s);
        }
    }
    let (tw, th) = text::measure(&label, Font::Strong, s);
    let mid = (o + PH * s / 2.0).round() as i32 - th / 2;
    // ("Saving…" sits in the middle; the height beside the arrow)
    let tx = if saving { o + (PW * s - tw as f32) / 2.0 } else { u(WORDS_X) };
    text::draw(buf, lw, lh, tx.round() as i32, mid, &label, Font::Strong, ink(), 255, s);
    if !saving {
        let (dw, dh) = text::measure("Done", Font::Strong, s);
        let dx = u((DONE.0 + DONE.1) / 2.0) - dw as f32 / 2.0;
        text::draw(buf, lw, lh, dx.round() as i32, (o + PH * s / 2.0).round() as i32 - dh / 2, "Done", Font::Strong, if hot > 0.5 { lit_ink(false) } else { ink() }, 255, s);
    }
}

/// How long the control takes to go once the page is put together, as the recording's does
/// (only its strength: nothing of it moves over the page).
pub const LEAVE: f32 = 0.16;

/// How much of the control still shows `t` seconds after the page was put together (from 255);
/// None once it is gone, and at once with less motion.
pub fn leave(t: f32, reduced: bool) -> Option<u8> {
    if reduced || t >= LEAVE {
        return None;
    }
    Some(((1.0 - crate::ui::anim::ease_out(t / LEAVE)) * 255.0).round() as u8)
}

/// Interactive macOS capsule with `Done` and `×` (`Cancel`) buttons.
pub fn render_interactive(buf: &mut [u8], lw: i32, lh: i32, s: f32, says: Says, hover: PillHover) {
    let label = words(says);
    let saving = says == Says::Saving;
    buf.fill(0);
    let o = (PM * s).round();
    let u = |v: f32| o + v * s;
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        crate::ui::recpill::capsule(&mut pm, o, PW_INTERACTIVE, s);
        if !saving {
            draw_icon(&mut pm, Icon::Scroll, u(22.0), u(PH / 2.0), 18.0 * s, ink());
            let (dx, dy, dw, dh) = (u(DONE_I.0), u((PH - DONE_I.2) / 2.0), (DONE_I.1 - DONE_I.0) * s, DONE_I.2 * s);
            fill_rrect(&mut pm, dx, dy, dw, dh, dh / 2.0, layer(), la(32));
            if hover == PillHover::Done {
                hover_tile(&mut pm, dx, dy, dw, dh, dh / 2.0, 1.0, false, true, s);
            }
            let (cx, cy, cw, ch) = (u(CANCEL_I.0), u((PH - CANCEL_I.2) / 2.0), (CANCEL_I.1 - CANCEL_I.0) * s, CANCEL_I.2 * s);
            fill_rrect(&mut pm, cx, cy, cw, ch, ch / 2.0, layer(), la(22));
            if hover == PillHover::Cancel {
                hover_tile(&mut pm, cx, cy, cw, ch, ch / 2.0, 1.0, true, true, s);
            }
            let cancel_ink = if hover == PillHover::Cancel { lit_ink(true) } else { soft() };
            draw_icon(&mut pm, Icon::Close, u((CANCEL_I.0 + CANCEL_I.1) / 2.0), u(PH / 2.0), 14.0 * s, cancel_ink);
        }
    }
    let (tw, th) = text::measure(&label, Font::Strong, s);
    let mid = (o + PH * s / 2.0).round() as i32 - th / 2;
    let tx = if saving { o + (PW_INTERACTIVE * s - tw as f32) / 2.0 } else { u(38.0) };
    text::draw(buf, lw, lh, tx.round() as i32, mid, &label, Font::Strong, ink(), 255, s);
    if !saving {
        let (dw, dh) = text::measure("Done", Font::Strong, s);
        let dx = u((DONE_I.0 + DONE_I.1) / 2.0) - dw as f32 / 2.0;
        let done_ink = if hover == PillHover::Done { lit_ink(false) } else { ink() };
        text::draw(buf, lw, lh, dx.round() as i32, (o + PH * s / 2.0).round() as i32 - dh / 2, "Done", Font::Strong, done_ink, 255, s);
    }
}

/// Outer margin of the live side stitched preview window (for its drop shadow).
pub const PREVIEW_W: f32 = 196.0;
pub const PREVIEW_M: f32 = 14.0;
pub const PREVIEW_PAD: f32 = 8.0;

/// Draws the persistent capture boundary around the chosen rectangle `(pad, pad, aw, ah)`
/// so the user always sees what area is being recorded while scrolling.
pub fn render_frame(buf: &mut [u8], lw: i32, lh: i32, pad: i32, aw: i32, ah: i32, s: f32) {
    buf.fill(0);
    let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
    let bw = (2.0 * s).round().max(2.0);
    let halo = (1.0 * s).round().max(1.0);
    let (ox, oy, fw, fh) = (pad as f32 - bw - halo, pad as f32 - bw - halo, aw as f32 + 2.0 * (bw + halo), ah as f32 + 2.0 * (bw + halo));
    stroke_rrect(&mut pm, ox, oy, fw, fh, 3.0 * s, halo, 0x000000, 110);
    let (bx, by, bw_w, bw_h) = (pad as f32 - bw, pad as f32 - bw, aw as f32 + 2.0 * bw, ah as f32 + 2.0 * bw);
    fill_rect(&mut pm, bx, by, bw_w, bw, ACCENT, 240);
    fill_rect(&mut pm, bx, by + bw_h - bw, bw_w, bw, ACCENT, 240);
    fill_rect(&mut pm, bx, by + bw, bw, bw_h - 2.0 * bw, ACCENT, 240);
    fill_rect(&mut pm, bx + bw_w - bw, by + bw, bw, bw_h - 2.0 * bw, ACCENT, 240);
    let rim = (1.0 * s).round().max(1.0);
    stroke_rrect(&mut pm, pad as f32 - rim * 0.5, pad as f32 - rim * 0.5, aw as f32 + rim, ah as f32 + rim, 2.0 * s, rim, 0xffffff, 180);
}

/// Positions the side preview panel (`pw` x `ph` points) right beside the captured rectangle
/// `(l, t, r, b)` inside screen bounds `m`, falling back left or inset on full-width areas.
pub fn place_preview(area: (i32, i32, i32, i32), m: (i32, i32, i32, i32), pw: i32, ph: i32) -> (i32, i32) {
    let (l, t, r, _) = area;
    let gap = 12;
    let y = t.clamp(m.1, (m.3 - ph).max(m.1));
    if r + gap + pw <= m.2 {
        (r + gap, y)
    } else if l - gap - pw >= m.0 {
        (l - gap - pw, y)
    } else {
        ((m.2 - pw - 8).max(m.0), y)
    }
}

/// Renders the live stitched preview card into premultiplied BGRA `buf` (`lw` x `lh`), returning
/// the rendered image bounds `[x, y, w, h]` in window-local design units for fly-out targeting.
pub fn render_preview_panel(buf: &mut [u8], lw: i32, lh: i32, s: f32, img: Option<(usize, usize, &[u8])>, total_rows: usize) -> [f32; 4] {
    buf.fill(0);
    let card_w = lw as f32 / s - 2.0 * PREVIEW_M;
    let card_h = lh as f32 / s - 2.0 * PREVIEW_M;
    let o = (PREVIEW_M * s).round();
    let rad = 12.0 * s;
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else {
            return [PREVIEW_M + PREVIEW_PAD, PREVIEW_M + PREVIEW_PAD, 10.0, 10.0];
        };
        for i in (1..=8).rev() {
            let g = i as f32 * 1.5 * s;
            let f = 1.0 - i as f32 / 9.0;
            fill_rrect(&mut pm, o - g, o - g + 3.0 * s, card_w * s + 2.0 * g, card_h * s + 2.0 * g, rad + g, 0x000000, (14.0 * f * f).round().max(1.0) as u8);
        }
        fill_rrect(&mut pm, o, o, card_w * s, card_h * s, rad, glass_rgb(), 238);
        stroke_rrect(&mut pm, o, o, card_w * s, card_h * s, rad, 1.0, layer(), la(42));
    }

    let inner_x = o + PREVIEW_PAD * s;
    let inner_y = o + PREVIEW_PAD * s;
    let inner_w = ((card_w - 2.0 * PREVIEW_PAD) * s).max(1.0);
    let mut drawn = [PREVIEW_M + PREVIEW_PAD, PREVIEW_M + PREVIEW_PAD, (card_w - 2.0 * PREVIEW_PAD).max(1.0), (card_h - 2.0 * PREVIEW_PAD).max(1.0)];

    if let Some((iw, ih, px)) = img {
        if iw > 0 && ih > 0 && px.len() >= iw * ih * 4 {
            let max_dh = ((card_h - 2.0 * PREVIEW_PAD) * s).round() as usize;
            let (dw, dh) = (inner_w.round().max(1.0) as usize, ih.min(max_dh.max(1)));
            let x0 = inner_x.round() as i32;
            let y0 = inner_y.round() as i32;
            let irad = 6.0 * s;
            let copy_w = dw.min(iw);
            for y in 0..dh {
                let py = y0 + y as i32;
                if py < 0 || py >= lh {
                    continue;
                }
                for x in 0..copy_w {
                    let px_x = x0 + x as i32;
                    if px_x < 0 || px_x >= lw {
                        continue;
                    }
                    // Soft rounded-corner coverage at 6pt radius.
                    let cx = if (x as f32) < irad { irad - x as f32 } else if (x as f32) > copy_w as f32 - irad { x as f32 - (copy_w as f32 - irad) } else { 0.0 };
                    let cy = if (y as f32) < irad { irad - y as f32 } else if (y as f32) > dh as f32 - irad { y as f32 - (dh as f32 - irad) } else { 0.0 };
                    if cx > 0.0 && cy > 0.0 && cx * cx + cy * cy > irad * irad {
                        continue;
                    }
                    let si = (y * iw + x) * 4;
                    let di = (py as usize * lw as usize + px_x as usize) * 4;
                    buf[di..di + 4].copy_from_slice(&px[si..si + 4]);
                }
            }
            if let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) {
                stroke_rrect(&mut pm, x0 as f32 - 0.5, y0 as f32 - 0.5, copy_w as f32 + 1.0, dh as f32 + 1.0, irad, 1.0, layer(), la(45));
                // Subtle bottom-left height badge.
                let label = if total_rows >= 1000 { format!("{} {:03} px", total_rows / 1000, total_rows % 1000) } else { format!("{total_rows} px") };
                let (tw, th) = text::measure(&label, Font::Small, s);
                let pw_b = tw as f32 + 12.0 * s;
                let ph_b = th as f32 + 6.0 * s;
                let bx = (x0 as f32 + 6.0 * s).round();
                let by = ((y0 + dh as i32) as f32 - ph_b - 6.0 * s).round().max(y0 as f32 + 4.0 * s);
                fill_rrect(&mut pm, bx, by, pw_b, ph_b, ph_b / 2.0, 0x000000, 165);
                let tx = (bx + 6.0 * s).round() as i32;
                let ty = (by + 3.0 * s).round() as i32;
                drop(pm);
                text::draw(buf, lw, lh, tx, ty, &label, Font::Small, 0xffffff, 240, s);
            }
            drawn = [x0 as f32 / s, y0 as f32 / s, copy_w as f32 / s, dh as f32 / s];
        }
    }
    drawn
}

/// How the control comes in, `t` seconds after it was shown: how much of it shows (0 to 255)
/// and how far below its place it still is (pixels). With less motion it is there at once.
pub fn arrive(t: f32, s: f32, reduced: bool) -> (u8, i32) {
    if reduced || t >= ARRIVE {
        return (255, 0);
    }
    let k = crate::ui::anim::ease_out((t / ARRIVE).clamp(0.0, 1.0));
    ((k * 255.0) as u8, ((1.0 - k) * 6.0 * s).round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every word the control says stands 8 units clear of Done at every scaling, the longest
    /// warning too; a warning shows the warning sign, the height the arrow, and the two are
    /// different pictures where the arrow stands (R06, V15).
    #[test]
    fn the_words_keep_clear_of_done_and_a_warning_looks_like_one() {
        for s in [1.0f32, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
            for says in [Says::Height(999_999), Says::Height(12_345), Says::Lost, Says::Full, Says::Preparing] {
                let w = text::measure(&fitted(says, s), Font::Strong, s).0 as f32;
                assert!(w <= (DONE.0 - GAP - WORDS_X) * s, "{says:?} at {s}: {w}");
            }
        }
        assert!(warns(Says::Lost) && warns(Says::Full) && !warns(Says::Height(10)));
        let s = 2.0;
        let (w, h) = size(s);
        let arrow = |says: Says| {
            let mut b = vec![0u8; (w * h * 4) as usize];
            render(&mut b, w, h, s, says, false);
            let (o, r) = ((PM * s).round() as i32, (10.0 * s) as i32);
            let (cx, cy) = (o + (22.0 * s) as i32, o + (PH / 2.0 * s) as i32);
            (cy - r..cy + r).flat_map(|y| (cx - r..cx + r).map(move |x| ((y * w + x) * 4) as usize)).flat_map(|k| b[k..k + 3].to_vec()).collect::<Vec<u8>>()
        };
        assert!(arrow(Says::Lost) != arrow(Says::Height(400)));
        assert!(arrow(Says::Full) == arrow(Says::Lost));
        // Done eases: half lit is between unlit and lit
        let done = |hot: f32| {
            let mut b = vec![0u8; (w * h * 4) as usize];
            render_with(&mut b, w, h, s, Says::Height(400), hot);
            b.iter().map(|v| *v as u64).sum::<u64>()
        };
        let (off, half, on) = (done(0.0), done(0.5), done(1.0));
        assert!((off < half && half < on) || (off > half && half > on), "{off} {half} {on}");
    }

    /// Once the page is put together the control fades in 160 ms as the recording's does, and
    /// is gone at once with less motion (R05).
    #[test]
    fn the_control_fades_out_once_the_page_is_put_together() {
        assert_eq!(leave(0.0, false), Some(255));
        let mid = leave(0.08, false).unwrap();
        assert!(mid > 0 && mid < 100, "{mid}");
        assert_eq!(leave(LEAVE, false), None);
        assert_eq!(leave(0.0, true), None);
    }

    /// A page `w` wide and `rows` high in which no two rows are alike, and no row is plain.
    fn page(w: usize, rows: usize) -> Vec<u8> {
        let mut px = Vec::with_capacity(w * rows * 4);
        for y in 0..rows {
            for x in 0..w {
                let v = (y as u32).wrapping_mul(2654435761).wrapping_add((x as u32 / 7).wrapping_mul(40503)) >> 8;
                px.extend_from_slice(&[v as u8, (v >> 8) as u8, (v >> 16) as u8, 255]);
            }
        }
        px
    }

    /// What the area (`h` high) shows of the page scrolled to `at`.
    fn view(page: &[u8], w: usize, h: usize, at: usize) -> Vec<u8> {
        page[at * w * 4..(at + h) * w * 4].to_vec()
    }

    const W: usize = 320;
    const H: usize = 240;

    #[test]
    fn what_the_user_scrolls_past_is_joined_once() {
        let pg = page(W, 2000);
        let mut j = Joiner::new(view(&pg, W, H, 0), W, H, 1.0, 60_000, true);
        assert_eq!(j.height(), H);
        // (a pause before anything moved)
        assert_eq!(j.push(view(&pg, W, H, 0), None), Step::Same);
        assert_eq!(j.height(), H, "a pause adds nothing");
        let mut top = 0;
        // down in steps of every size, with pauses, and back up a little in between
        for (at, want) in [
            (60, Step::Added(60)),
            (60, Step::Same),
            (63, Step::Added(3)),
            (180, Step::Added(117)),
            (150, Step::Back),
            // (a pause up there: still rows that are already in the picture)
            (150, Step::Back),
            (120, Step::Back),
            (170, Step::Back),
            (180, Step::Same),
            (200, Step::Added(20)),
            (330, Step::Added(130)),
            (300, Step::Back),
            (420, Step::Added(90)),
            (420, Step::Same),
        ] {
            let before = j.height();
            assert_eq!(j.push(view(&pg, W, H, at), None), want, "scrolled to {at}");
            top = top.max(at);
            assert_eq!(j.height(), top + H, "at {at}: as tall as the page seen so far");
            if !matches!(want, Step::Added(_)) {
                assert_eq!(j.height(), before, "nothing is added by a pause or a scroll back up");
            }
        }
        assert!(!j.lost() && !j.full());
        let (px, h) = j.finish();
        assert_eq!(h, 420 + H);
        assert!(px == pg[..h * W * 4], "the joined picture is the page itself: no row twice, none missing");
    }

    #[test]
    fn scrolled_too_far_at_once_keeps_the_place_until_the_page_comes_back() {
        let pg = page(W, 3000);
        let mut j = Joiner::new(view(&pg, W, H, 0), W, H, 1.0, 60_000, true);
        assert_eq!(j.push(view(&pg, W, H, 100), None), Step::Added(100));
        // (a jump of more than the area: nothing in common with the picture before)
        assert_eq!(j.push(view(&pg, W, H, 900), None), Step::Lost);
        assert!(j.lost());
        assert_eq!(j.height(), 100 + H, "nothing is added from a picture that cannot be lined up");
        assert_eq!(j.push(view(&pg, W, H, 1500), None), Step::Lost);
        // back to where it can be lined up, and on from there
        assert_eq!(j.push(view(&pg, W, H, 160), None), Step::Added(60));
        assert!(!j.lost());
        let (px, h) = j.finish();
        assert!(h == 160 + H && px == pg[..h * W * 4]);
    }

    #[test]
    fn a_bar_at_the_bottom_shows_once_at_the_end() {
        let pg = page(W, 2000);
        // (a bar 30 rows high that stays in place: plain, with a line through it)
        let with_bar = |at: usize| {
            let mut v = view(&pg, W, H, at);
            for y in H - 30..H {
                for x in 0..W {
                    let c = if y == H - 15 { 40 } else { 200 };
                    v[(y * W + x) * 4..(y * W + x) * 4 + 3].copy_from_slice(&[c, c, c]);
                }
            }
            v
        };
        let mut j = Joiner::new(with_bar(0), W, H, 1.0, 60_000, true);
        for at in [50, 50, 120, 100, 200] {
            j.push(with_bar(at), None);
        }
        let (px, h) = j.finish();
        assert_eq!(h, 200 + H, "the page seen, and the bar once");
        let content = H - 30;
        assert!(px[..(200 + content) * W * 4] == pg[..(200 + content) * W * 4], "the page above the bar, whole");
        assert!(px[(200 + content) * W * 4..] == with_bar(200)[content * W * 4..], "then the bar");
    }

    #[test]
    fn it_stops_at_the_height_limit_and_says_so() {
        let pg = page(W, 2000);
        let mut j = Joiner::new(view(&pg, W, H, 0), W, H, 1.0, 500, true);
        assert_eq!(j.push(view(&pg, W, H, 150), None), Step::Added(150));
        assert_eq!(j.push(view(&pg, W, H, 300), None), Step::Full, "150 more would be past 500");
        assert!(j.full());
        assert_eq!(j.push(view(&pg, W, H, 310), None), Step::Full);
        let (px, h) = j.finish();
        assert!(h == 150 + H && h <= 500 && px == pg[..h * W * 4], "whole up to where it stopped");
    }

    /// The automatic capture joins with the same code: it is told how far the page was asked
    /// to move, looks for the sides at every step, and never looks for a scroll back up.
    #[test]
    fn the_automatic_capture_joins_its_steps_the_same_way() {
        let pg = page(W, 2000);
        let mut j = Joiner::new(view(&pg, W, H, 0), W, H, 1.0, 60_000, false);
        assert!(j.same(&view(&pg, W, H, 0)) && !j.same(&view(&pg, W, H, 100)));
        assert_eq!(j.push(view(&pg, W, H, 100), Some(100)), Step::Added(100));
        // (the page moved less than it was asked to, at its end: found all the same)
        assert_eq!(j.push(view(&pg, W, H, 240), Some(150)), Step::Added(140));
        assert_eq!(j.rows(), (240 + H - 24, 24));
        // a picture from further up is not lined up: the capture ends there, as it did
        assert_eq!(j.push(view(&pg, W, H, 200), Some(150)), Step::Lost);
        let (px, h) = j.finish();
        assert!(h == 240 + H && px == pg[..h * W * 4]);
    }

    /// A page that repeats every 40 rows (a rule, a band of blocks, plain in between), all
    /// but a strip 32 wide at the left whose shade tells the groups of rows apart: what is
    /// seen `h` high from row `base` on. (The page an outside review lost rows on.)
    fn rows_alike(w: usize, h: usize, base: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(w * h * 4);
        for y in base..base + h {
            for x in 0..w {
                let n = y % 40;
                let c = if x < 32 {
                    ((y / 40) * 43 + 52) as u8
                } else if n < 2 {
                    50
                } else if n > 10 && n < 26 && x % 37 > 9 {
                    ((n * 7 + x / 37 * 11) % 100 + 70) as u8
                } else {
                    225
                };
                v.extend([c, c, c, 255]);
            }
        }
        v
    }

    const SHIFTS: [usize; 20] = [60, 75, 120, 121, 39, 41, 80, 165, 180, 240, 35, 8, 32, 88, 125, 235, 25, 20, 144, 85];

    /// One picture, then the page that far on: the rows that were joined (`None`: said to be
    /// only a part, and nothing added).
    fn joined(mut j: Joiner, next: Vec<u8>, near: Option<usize>) -> (Option<Vec<u8>>, usize) {
        let before = j.height();
        let step = j.push(next, near);
        if j.lost() {
            assert!(matches!(step, Step::Lost | Step::Unsure) && j.height() == before, "not lined up adds nothing");
            return (None, before);
        }
        let (px, rows) = j.finish();
        (Some(px), rows)
    }

    #[test]
    fn a_page_that_repeats_is_joined_whole_or_said_to_be_a_part() {
        let (w, h) = (480, 320);
        let mut whole = 0;
        for shift in SHIFTS {
            let j = Joiner::new(rows_alike(w, h, 0), w, h, 1.0, 60_000, true);
            let (px, rows) = joined(j, rows_alike(w, h, shift), None);
            // (never a shorter page without a word: all of it, or nothing and "scroll back")
            if let Some(px) = px {
                assert_eq!(rows, h + shift, "moved {shift}");
                assert!(px == rows_alike(w, h + shift, 0), "moved {shift}: the page itself");
                whole += 1;
            }
        }
        assert_eq!(whole, SHIFTS.len(), "the strip at the side tells every one of them");
        // The same back up the page: nothing is added, and it is known to be back.
        for shift in SHIFTS {
            let mut j = Joiner::new(rows_alike(w, h, 400), w, h, 1.0, 60_000, true);
            assert_eq!(j.push(rows_alike(w, h, 400 - shift), None), Step::Back, "back {shift}");
            assert_eq!(j.height(), h);
            // (and on from there, past where it was)
            assert_eq!(j.push(rows_alike(w, h, 400 + shift), None), Step::Added(shift), "on {shift}");
        }
    }

    #[test]
    fn a_page_that_repeats_with_nothing_to_tell_its_rows_apart_is_not_guessed() {
        let (w, h) = (480, 320);
        // (the same page without its strip: every 40 rows are the same all the way across)
        let plain = |base: usize| {
            let mut v = rows_alike(w, h, base);
            for px in v.chunks_exact_mut(w * 4) {
                for x in 0..32 {
                    px[x * 4..x * 4 + 3].copy_from_slice(&[225; 3]);
                }
            }
            v
        };
        for shift in [1usize, 21, 61, 121, 139] {
            let mut j = Joiner::new(plain(0), w, h, 1.0, 60_000, true);
            assert_eq!(j.push(plain(shift), None), Step::Unsure, "moved {shift}");
            assert!(j.lost() && j.height() == h, "the last good picture is kept, and it says so");
            // back where it was it is lined up again
            assert_eq!(j.push(plain(0), None), Step::Same);
            assert!(!j.lost());
        }
    }

    #[test]
    fn a_page_that_repeats_scrolled_with_pauses_a_bar_below_and_a_sidebar() {
        let (w, h) = (480, 320);
        // In steps, with pauses and a way back up in between.
        let mut j = Joiner::new(rows_alike(w, h, 0), w, h, 1.0, 60_000, true);
        let mut top = 0;
        for at in [121, 121, 121, 160, 40, 40, 100, 160, 285, 285, 300, 179, 421] {
            let before = j.height();
            let step = j.push(rows_alike(w, h, at), None);
            if at > top {
                assert_eq!(step, Step::Added(at - top), "to {at}");
                top = at;
            } else {
                assert!(matches!(step, Step::Same | Step::Back), "to {at}: {step:?}");
                assert_eq!(j.height(), before);
            }
        }
        let (px, rows) = j.finish();
        assert!(rows == 421 + h && px == rows_alike(w, 421 + h, 0));

        // A bar 30 rows high that stays at the bottom, and a sidebar 96 wide that stays at
        // the right (plain at its edge, lines of its own further in).
        let framed = |base: usize| {
            let mut v = rows_alike(w, h, base);
            for y in 0..h {
                for x in 0..w {
                    let c = if y >= h - 30 {
                        if y == h - 15 { 40 } else { 200 }
                    } else if x >= w - 96 {
                        if x >= w - 80 && y % 23 < 9 { (60 + y / 23 * 9) as u8 } else { 240 }
                    } else {
                        continue;
                    };
                    v[(y * w + x) * 4..(y * w + x) * 4 + 3].copy_from_slice(&[c; 3]);
                }
            }
            v
        };
        for shift in SHIFTS {
            let j = Joiner::new(framed(0), w, h, 1.0, 60_000, true);
            let (px, rows) = joined(j, framed(shift), None);
            let Some(px) = px else { continue };
            assert_eq!(rows, h + shift, "moved {shift} with a bar and a sidebar");
            // (the page beside the sidebar, above the bar: every row once)
            let truth = rows_alike(w, h + shift, 0);
            for y in 0..h + shift - 30 {
                let at = |x: usize| (y * w + x) * 4;
                assert!(px[at(0)..at(w - 96)] == truth[at(0)..at(w - 96)], "moved {shift}: row {y}");
            }
            assert!(px[(shift + h - 30) * w * 4..] == framed(shift)[(h - 30) * w * 4..], "then the bar, once");
        }
    }

    /// A page that is mostly empty: lines of writing (each its own, 11 rows high, a line
    /// every `pitch` rows, each of its own length) on plain white.
    fn writing(w: usize, rows: usize, pitch: usize) -> Vec<u8> {
        let mut px = vec![255u8; w * rows * 4];
        for y in 0..rows {
            let (line, n) = (y / pitch, y % pitch);
            if n >= 11 {
                continue;
            }
            let len = 40 + (line * 97) % (w - 60);
            for x in 20..len {
                let v = ((line as u32 * 31 + n as u32 * 7 + x as u32 / 5 * 13).wrapping_mul(2654435761) >> 13) as u8;
                if v > 90 {
                    px[(y * w + x) * 4..(y * w + x) * 4 + 3].copy_from_slice(&[v / 3; 3]);
                }
            }
        }
        px
    }

    /// Most rows of such a page are alike (empty), so that it lines up after a fashion at
    /// nearly every distance: the right one is still the one found, every time.
    #[test]
    fn a_page_that_is_mostly_empty_is_lined_up_where_its_writing_fits() {
        for pitch in [30usize, 34, 44] {
            let pg = writing(W, 3000, pitch);
            let mut j = Joiner::new(view(&pg, W, H, 0), W, H, 1.0, 60_000, true);
            let mut top = 0;
            for at in [3, 30, 31, 90, 60, 61, 180, 300, 299, 150, 420, 421, 480, 600, 690, 720, 870] {
                let step = j.push(view(&pg, W, H, at), None);
                if at > top {
                    assert_eq!(step, Step::Added(at - top), "every {pitch}: to {at}");
                    top = at;
                } else {
                    assert_eq!(step, Step::Back, "every {pitch}: back to {at}");
                }
            }
            let (px, rows) = j.finish();
            assert!(rows == 870 + H && px == pg[..rows * W * 4], "every {pitch}: the page itself");
        }
    }

    /// The automatic capture is told how far the page was asked to move: it joins the page
    /// that repeats as it always did (the outside review: all twenty), with the code it
    /// always had.
    #[test]
    fn the_automatic_capture_joins_a_page_that_repeats_as_before() {
        let (w, h) = (480, 320);
        for shift in SHIFTS {
            let j = Joiner::new(rows_alike(w, h, 0), w, h, 1.0, 60_000, false);
            let (px, rows) = joined(j, rows_alike(w, h, shift), Some(shift));
            // (moved by whole groups of rows, all but the strip stood still to it: painted plain
            // as a side would be. As it always did: scrolled by hand that is seen through.)
            assert!(rows == h + shift && (shift % 40 == 0 || px.unwrap() == rows_alike(w, h + shift, 0)), "moved {shift}");
            // (a picture from further up the page is never lined up by it)
            let mut j = Joiner::new(rows_alike(w, h, 400), w, h, 1.0, 60_000, false);
            assert_eq!(j.push(page(w, 2000)[..w * h * 4].to_vec(), Some(shift)), Step::Lost);
        }
    }

    /// One number for everything the automatic capture joins out of made-up pages (the page
    /// that repeats at every distance, told right; a page with a bar and a sidebar; steps of
    /// every size): the number the code had before it learnt to doubt a guess that fits a page
    /// that repeats in more than one place, so that on these it is known unchanged.
    #[test]
    fn the_automatic_capture_joins_exactly_what_it_did() {
        let mut sum = 0xcbf2_9ce4_8422_2325u64;
        let mut add = |bytes: &[u8]| {
            for b in bytes {
                sum = (sum ^ *b as u64).wrapping_mul(0x100_0000_01b3);
            }
        };
        let (w, h) = (480, 320);
        // (told right only: told wrong, the page that repeats was joined wrong without a word,
        // which `auto_never_trusts_a_guess_that_fits_a_page_that_repeats_twice` now covers)
        for shift in SHIFTS {
            for near in [shift] {
                let mut j = Joiner::new(rows_alike(w, h, 0), w, h, 1.0, 60_000, false);
                let step = j.push(rows_alike(w, h, shift), Some(near));
                let step2 = j.push(rows_alike(w, h, shift + 77), Some(77));
                add(&[matches!(step, Step::Added(_)) as u8, matches!(step2, Step::Added(_)) as u8, j.lost() as u8]);
                add(&(j.rows().0 as u32).to_le_bytes());
                add(&(j.sides().0 .0 as u32 + j.sides().0 .1 as u32).to_le_bytes());
                add(&j.finish().0);
            }
        }
        let pg = page(W, 3000);
        for scale in [1.0f32, 2.0] {
            let mut j = Joiner::new(view(&pg, W, H, 0), W, H, scale, 1500, false);
            for (at, near) in [(100, 100), (240, 150), (330, 90), (331, 90), (500, 160), (500, 160), (460, 100), (900, 150), (640, 150), (800, 150), (1000, 200), (1200, 200), (1400, 200)] {
                let step = j.push(view(&pg, W, H, at), Some(near));
                add(&[match step {
                    Step::Same => 0,
                    Step::Added(_) => 1,
                    Step::Back => 2,
                    Step::Full => 4,
                    _ => 3,
                }]);
                add(&(j.height() as u32).to_le_bytes());
            }
            add(&j.finish().0);
        }
        assert_eq!(sum, AUTO_SUM, "{sum:#x}");
    }
    const AUTO_SUM: u64 = 0x91e3_bdb6_223c_7faa;

    /// The outside review's case: the page that repeats every 40 rows, moved on 121, with the
    /// automatic capture's first guess (100 rows a notch, times the display scaling). It took
    /// 1 row at 100 % (120 lost) and 201 at 200 % (80 twice), and said nothing.
    #[test]
    fn auto_never_trusts_a_guess_that_fits_a_page_that_repeats_twice() {
        let (w, h) = (480, 320);
        for (scale, near) in [(1.0f32, 100), (2.0, 200)] {
            let mut j = Joiner::new(rows_alike(w, h, 0), w, h, scale, 60_000, false);
            assert_eq!(j.push(rows_alike(w, h, 121), Some(near)), Step::Added(121), "at {scale}");
            let (px, rows) = j.finish();
            assert!(rows == 441 && px == rows_alike(w, 441, 0), "at {scale}: the page itself, as By hand joins it");
        }
        // Told wrong by a little or by a lot, every distance: the right height, or a step that
        // is said to be unsure. Never a height that is wrong without a word.
        for (plain, scale) in [(false, 1.0f32), (true, 1.0), (false, 2.0)] {
            let pic = |base: usize| {
                let mut v = rows_alike(w, h, base);
                if plain {
                    // (without its strip: nothing tells the rows apart)
                    for px in v.chunks_exact_mut(w * 4) {
                        px[..32 * 4].chunks_exact_mut(4).for_each(|p| p[..3].copy_from_slice(&[225; 3]));
                    }
                }
                v
            };
            let (mut right, mut unsure) = (0, 0);
            for shift in (1..250usize).step_by(3) {
                for near in [shift + 30, shift.saturating_sub(25), 100, 200] {
                    let mut j = Joiner::new(pic(0), w, h, scale, 60_000, false);
                    match j.push(pic(shift), Some(near)) {
                        Step::Added(d) => {
                            assert_eq!(d, shift, "moved {shift}, told {near}, plain {plain}, at {scale}");
                            right += 1;
                        }
                        step => {
                            // (moved by whole groups the plain page is the same picture: a pause)
                            assert!(j.height() == h && (j.lost() || step == Step::Same && plain && shift % 40 == 0), "{step:?}: nothing added");
                            unsure += (step == Step::Unsure) as usize;
                        }
                    }
                }
            }
            // (with the strip nearly every one is told; without it none can be, and it says so)
            if plain {
                assert!(right < 40 && unsure > 230, "plain: {right} right, {unsure} unsure");
            } else {
                assert!(right > 280, "{right} right of 332 at {scale}");
            }
        }
    }

    /// A page made up for the automatic capture: `pg` (`w` wide) under an area `h` high that
    /// the wheel moves `notch` rows a notch, and stops at its end. `fail`: the looks at the
    /// screen (counted from 0, the first picture) that give no picture.
    struct Wheeled {
        pg: Vec<u8>,
        w: usize,
        h: usize,
        notch: usize,
        at: usize,
        fail: Vec<usize>,
        looks: usize,
        wheels: Vec<i32>,
    }

    impl Wheeled {
        fn new(pg: Vec<u8>, w: usize, h: usize, notch: usize) -> Wheeled {
            Wheeled { pg, w, h, notch, at: 0, fail: vec![], looks: 0, wheels: vec![] }
        }
        fn rows(&self) -> usize {
            self.pg.len() / (self.w * 4)
        }
        fn run(&mut self, scale: f32) -> Option<Paged> {
            auto(self, self.w, self.h, scale, 60_000, 400)
        }
    }

    impl Pager for Wheeled {
        fn wheel(&mut self, notches: i32) {
            self.wheels.push(notches);
            let to = self.at as i64 + notches as i64 * self.notch as i64;
            self.at = to.clamp(0, (self.rows() - self.h) as i64) as usize;
        }
        fn wait(&mut self, _ms: u64) {}
        fn grab(&mut self) -> Option<Vec<u8>> {
            self.looks += 1;
            if self.fail.contains(&(self.looks - 1)) {
                return None;
            }
            Some(view(&self.pg, self.w, self.h, self.at))
        }
        fn stops(&mut self) -> Option<&'static str> {
            None
        }
    }

    #[test]
    fn auto_joins_the_page_that_repeats_whole_at_100_and_200() {
        let (w, h) = (480, 320);
        for scale in [1.0f32, 2.0] {
            // (a notch moves it 121 rows: the first step is the review's case)
            let pg = rows_alike(w, 1393, 0);
            let mut f = Wheeled::new(pg.clone(), w, h, 121);
            let out = f.run(scale).expect("a page");
            assert!(!out.part && !out.cut && !out.stopped, "at {scale}");
            assert!(out.rows == 1393 && out.px == pg, "at {scale}: the whole page, every row once");
        }
        // And an ordinary page, as it always was.
        let pg = page(W, 2500);
        let mut f = Wheeled::new(pg.clone(), W, H, 37);
        let out = f.run(1.0).unwrap();
        assert!(!out.part && out.rows == 2500 && out.px == pg);
        assert!(f.wheels.iter().all(|n| *n > 0), "never back up");
    }

    #[test]
    fn auto_unsure_goes_back_up_tries_a_shorter_step_and_else_keeps_the_part_that_was_sure() {
        let (w, h) = (480, 320);
        // A page whose first 390 rows are its own, and that then repeats every 40 rows with
        // nothing to tell them apart. The wheel moves it 20 rows a notch: steps of 9 notches.
        let mut pg = page(w, 390);
        let mut tail = rows_alike(w, 1200, 400);
        for px in tail.chunks_exact_mut(w * 4) {
            px[..32 * 4].chunks_exact_mut(4).for_each(|p| p[..3].copy_from_slice(&[225; 3]));
        }
        pg.extend_from_slice(&tail);
        let mut f = Wheeled::new(pg.clone(), w, h, 20);
        let out = f.run(1.0).unwrap();
        // (from 200 the long step only overlaps rows that repeat; a shorter one still reaches
        // rows of its own, and is joined)
        let back = f.wheels.iter().position(|n| *n < 0).expect("it went back up");
        assert!(f.wheels[back + 1] > 0 && f.wheels[back + 1] < -f.wheels[back], "and on by less: {:?}", f.wheels);
        assert!(out.rows > 200 + h, "the shorter step was joined: {}", out.rows);
        // in the end only the rows it was sure of, said to be a part
        assert!(out.part && out.rows < pg.len() / (w * 4));
        assert!(out.px == pg[..out.rows * w * 4], "every row it kept is the page's own, once");
    }

    #[test]
    fn auto_keeps_what_it_joined_when_a_later_look_fails() {
        let pg = page(W, 1400);
        // (each look at the page is two pictures: the page is at rest at once)
        let run = |fail: &[usize], to_end: bool| {
            let mut f = Wheeled::new(if to_end { pg[..(H + 300) * W * 4].to_vec() } else { pg.clone() }, W, H, 50);
            f.fail = fail.to_vec();
            let out = f.run(1.0);
            (out, f)
        };
        // no first picture: nothing, as before
        assert!(run(&[0], false).0.is_none());
        // a look that fails before the page moved on: nothing to keep, as before
        assert!(run(&[1], false).0.is_none());
        assert!(run(&[2], false).0.is_none());
        // After two steps that moved on (50 rows, then 100): the next look fails, at its first
        // picture or while it settles: the rows so far, said to be a part.
        for fail in [5, 6] {
            let (out, _) = run(&[fail], false);
            let out = out.expect("the page so far is kept");
            assert!(out.part && out.rows == 150 + H && out.px == pg[..out.rows * W * 4], "look {fail}: {}", out.rows);
        }
        // At the end of the page: the look that would make sure it stopped fails. All of it,
        // but it could not make sure: a part.
        let (out, f) = run(&[], true);
        let whole = out.unwrap();
        assert!(!whole.part && whole.rows == 300 + H);
        let last = f.looks - 2;
        let (out, _) = run(&[last], true);
        let out = out.unwrap();
        assert!(out.part && out.rows == 300 + H && out.px == whole.px);
    }

    #[test]
    fn a_click_ends_it_and_a_drag_is_the_pages() {
        // a click: the press and the release are both kept from the page
        let mut c = Clicks::default();
        assert_eq!(c.down(100, 100), Pass::Swallow);
        assert_eq!(c.moved(102, 101, 5), Pass::Through, "a hand that trembles is still a click");
        assert_eq!(c.up(), Pass::Finish);
        // a drag (the scroll bar's thumb): the page gets the press where it went down
        let mut c = Clicks::default();
        assert_eq!(c.down(300, 100), Pass::Swallow);
        assert_eq!(c.moved(300, 104, 5), Pass::Through);
        assert_eq!(c.moved(300, 112, 5), Pass::Press(300, 100));
        assert_eq!(c.moved(300, 160, 5), Pass::Through);
        assert_eq!(c.up(), Pass::Through, "the end of a drag ends nothing");
        // and the next click ends it
        assert_eq!(c.down(50, 50), Pass::Swallow);
        assert_eq!(c.up(), Pass::Finish);
        // the wheel is the page's, once the first picture of the page is taken
        assert_eq!((c.wheel(false), c.wheel(true)), (Pass::Swallow, Pass::Through));
        // (the release of the click that chose "By hand", should it come late)
        assert_eq!(Clicks::default().up(), Pass::Through);
    }

    #[test]
    fn enter_finishes_and_esc_cancels_and_neither_reaches_the_page() {
        let mut k = Keys::new(false, false);
        assert_eq!(k.key(false, true, false), (true, Some(End::Done)));
        assert_eq!(k.key(false, true, false), (true, None), "held down, it ended it once");
        assert_eq!(k.key(false, false, false), (true, None), "its release is taken too");
        let mut k = Keys::new(false, false);
        assert_eq!(k.key(true, true, false), (true, Some(End::Cancel)));
        assert_eq!(k.key(true, false, false), (true, None));
        // the Enter that chose "By hand" is still down: it means nothing until it was let go
        let mut k = Keys::new(true, false);
        assert_eq!(k.key(false, true, false), (false, None));
        assert_eq!(k.key(false, false, false), (false, None));
        assert_eq!(k.key(false, true, false), (true, Some(End::Done)));
        // Ctrl+Esc and Alt+Enter are the system's and the page's
        let mut k = Keys::new(false, false);
        assert_eq!(k.key(true, true, true), (false, None));
        assert_eq!(k.key(true, false, true), (false, None));
        assert_eq!(k.key(false, true, true), (false, None));
    }

    #[test]
    fn the_control_stands_below_the_area_else_above_else_inside() {
        let m = (0, 0, 1920, 1080);
        let (ww, wh) = size(1.0);
        assert_eq!((ww, wh), (242, 68));
        // room below: just under the area, centred on it
        assert_eq!(place((400, 200, 1000, 700), m, ww, wh, true), (700 - ww / 2, 700, Spot::Below));
        // the area reaches the bottom of the screen: above it
        assert_eq!(place((400, 200, 1000, 1060), m, ww, wh, true), (700 - ww / 2, 200 - wh, Spot::Above));
        // no room above either: inside, at its bottom edge
        assert_eq!(place((400, 20, 1000, 1070), m, ww, wh, true), (700 - ww / 2, 1070 - wh, Spot::Inside));
        // (never off the screen sideways)
        assert_eq!(place((0, 200, 100, 700), m, ww, wh, true).0, 0);
        assert_eq!(place((1850, 200, 1920, 700), m, ww, wh, true).0, 1920 - ww);
        // a second screen to the left, with its own edges
        assert_eq!(place((-1800, 100, -1000, 600), (-1920, 0, 0, 1080), ww, wh, true), (-1400 - ww / 2, 600, Spot::Below));
    }

    /// The system would not leave the control's window out of what is captured (or is too
    /// old to): the control never stands in the area while it is looked at.
    #[test]
    fn a_control_that_would_be_in_the_picture_never_stands_in_the_area() {
        let (ww, wh) = size(1.0);
        for m in [(0, 0, 1920, 1080), (-1920, 0, 0, 1080), (0, 0, 1280, 720)] {
            let (mw, mh) = (m.2 - m.0, m.3 - m.1);
            // areas of every kind: small, full height at either side and in the middle, all of it
            for (l, t, r, b) in [
                (m.0 + 400, 200, m.0 + 1000, 700),
                (m.0 + 400, 200, m.0 + 1000, mh - 20),
                (m.0 + 400, 20, m.0 + 1000, mh - 10),
                (m.0, 0, m.0 + 600, mh),
                (m.2 - 600, 0, m.2, mh),
                (m.0 + 100, 10, m.2 - 100, mh - 10),
                (m.0, 0, m.2, mh),
                (m.0 + 120, 0, m.0 + 180, mh),
            ] {
                let (x, y, spot) = place((l, t, r, b), m, ww, wh, false);
                assert!(spot != Spot::Inside, "{:?} on {mw}: never inside", (l, t, r, b));
                let apart = x + ww <= l || x >= r || y + wh <= t || y >= b;
                assert_eq!(apart, spot != Spot::Aside, "{:?} on {mw}: {spot:?} at {x},{y}", (l, t, r, b));
                // (and all of it on the screen)
                assert!(x >= m.0 && x + ww <= m.2 && y >= m.1 && y + wh <= m.3);
                // with room below or above it stands where it would have stood anyway
                if let (_, _, s @ (Spot::Below | Spot::Above)) = place((l, t, r, b), m, ww, wh, true) {
                    assert_eq!(spot, s);
                }
            }
        }
        let m = (0, 0, 1920, 1080);
        // no room below or above: beside the area, to the right first
        assert_eq!(place((400, 20, 1000, 1070), m, ww, wh, false), (1000, 545 - wh / 2, Spot::Beside));
        assert_eq!(place((1300, 20, 1900, 1070), m, ww, wh, false), (1300 - ww, 545 - wh / 2, Spot::Beside));
        // nowhere at all (the whole screen): over the area, and away for every look at it
        let (_, _, spot) = place((0, 0, 1920, 1080), m, ww, wh, false);
        assert_eq!(spot, Spot::Aside);
        assert!(shows(spot, false) && !shows(spot, true));
        for spot in [Spot::Below, Spot::Above, Spot::Inside, Spot::Beside] {
            assert!(shows(spot, true) && shows(spot, false), "{spot:?} stays");
        }
    }

    /// What scrolling by hand needs, made up: `fails` is not to be had.
    struct Shop {
        fails: Option<Need>,
        held: Vec<Need>,
        asked: Vec<Need>,
    }

    impl Setup for Shop {
        fn get(&mut self, need: Need) -> bool {
            self.asked.push(need);
            let ok = self.fails != Some(need);
            if ok {
                self.held.push(need);
            }
            ok
        }
        fn free(&mut self, need: Need) {
            // (given back the last first, and only what was got)
            assert_eq!(self.held.pop(), Some(need));
        }
    }

    #[test]
    fn it_begins_only_with_everything_that_can_end_it() {
        let mut shop = Shop { fails: None, held: vec![], asked: vec![] };
        assert_eq!(set_up(&mut shop), Ok(()));
        assert_eq!(shop.held, NEEDS);
        for (i, need) in NEEDS.into_iter().enumerate() {
            let mut shop = Shop { fails: Some(need), held: vec![], asked: vec![] };
            assert_eq!(set_up(&mut shop), Err(need));
            assert!(shop.held.is_empty(), "without {need:?} nothing is kept: no window, no clock, no watch");
            assert_eq!(shop.asked, NEEDS[..=i], "and nothing more is asked for");
        }
    }

    /// The system, made up, with a clock of its own: a page that the wheel moves at set
    /// times, a screen that is clear from `clear_at` and cannot be photographed from `blind`
    /// to `sees`, the user who ends it, and an owner who is there until `owner_until`.
    struct Fake {
        pg: Vec<u8>,
        t: u64,
        clear_at: u64,
        wheel: Vec<(u64, usize)>,
        at: usize,
        ends: Vec<(u64, End)>,
        blind: u64,
        sees: u64,
        owner_until: u64,
        ready_at: Option<u64>,
        said: Vec<Says>,
        looks: Vec<u64>,
    }

    impl Fake {
        fn new(wheel: &[(u64, usize)], ends: &[(u64, End)]) -> Fake {
            Fake { pg: page(W, 3000), t: 0, clear_at: 30, wheel: wheel.to_vec(), at: 0, ends: ends.to_vec(), blind: u64::MAX, sees: u64::MAX, owner_until: u64::MAX, ready_at: None, said: vec![], looks: vec![] }
        }
        fn run(&mut self) -> Outcome {
            session(self, W, H, 1.0, 60_000)
        }
    }

    impl Rig for Fake {
        fn now(&mut self) -> u64 {
            self.t
        }
        fn wait(&mut self, ms: u64) {
            self.t += ms;
        }
        fn clear(&mut self) -> bool {
            self.t >= self.clear_at
        }
        fn grab(&mut self) -> Option<Vec<u8>> {
            self.looks.push(self.t);
            // (a look takes its time)
            self.t += 6;
            if self.t >= self.blind && self.t < self.sees {
                return None;
            }
            // (the wheel moves the page only once it is let through to it)
            for (when, to) in self.wheel.clone() {
                let ready = self.ready_at.map(|r| when >= r).unwrap_or(false);
                if when <= self.t && Clicks::default().wheel(ready) == Pass::Through {
                    self.at = self.at.max(to);
                }
            }
            Some(view(&self.pg, W, H, self.at))
        }
        fn end(&mut self) -> Option<End> {
            self.ends.iter().find(|(when, _)| *when <= self.t).map(|(_, end)| *end)
        }
        fn owned(&mut self) -> bool {
            self.t < self.owner_until
        }
        fn tell(&mut self, says: Says) {
            if matches!(says, Says::Height(_)) && self.ready_at.is_none() {
                self.ready_at = Some(self.t);
            }
            self.said.push(says);
        }
    }

    fn whole(out: Outcome, pg: &[u8], to: usize) -> bool {
        match out {
            Outcome::Page { px, rows, part, cut } => rows == to + H && !part && !cut && px == pg[..rows * W * 4],
            _ => false,
        }
    }

    #[test]
    fn the_first_rows_are_taken_before_the_page_can_be_scrolled() {
        // The wheel 100 ms after it began, while the overlay is still leaving the screen:
        // the page stays where it is until its first rows were seen.
        let mut f = Fake::new(&[(100, 90), (230, 90), (300, 200), (420, 330)], &[(600, End::Done)]);
        f.clear_at = 150;
        let out = f.run();
        assert!(f.looks[0] >= 150, "no look before the screen is clear");
        assert_eq!(f.said[..2], [Says::Preparing, Says::Height(H)], "it says how tall only once the first picture is taken");
        assert!(f.ready_at.unwrap() < 230 && whole(out, &f.pg, 330), "the page from its very top");
        // The screen clear at once: the first picture is taken long before that wheel.
        let mut f = Fake::new(&[(100, 90), (300, 200)], &[(500, End::Done)]);
        let out = f.run();
        assert!(f.looks[0] >= 30 && f.looks[0] < 100 && f.ready_at.unwrap() < 100);
        assert!(whole(out, &f.pg, 200));
        // (a screen that never says it is clear is not waited for for ever)
        let mut f = Fake::new(&[(900, 120)], &[(1200, End::Done)]);
        f.clear_at = u64::MAX;
        let out = f.run();
        assert!(f.looks[0] >= FENCE_MS && f.looks[0] < FENCE_MS + 50 && whole(out, &f.pg, 120));
        // Done before anything was scrolled: the area as it stands
        let mut f = Fake::new(&[], &[(10, End::Done)]);
        let out = f.run();
        assert!(f.looks[0] >= 30 && whole(out, &f.pg, 0));
    }

    #[test]
    fn esc_before_the_first_picture_reads_nothing() {
        for (esc, clear_at) in [(0, 30), (5, 150), (140, 150)] {
            let mut f = Fake::new(&[(100, 90)], &[(esc, End::Cancel)]);
            f.clear_at = clear_at;
            assert!(matches!(f.run(), Outcome::Cancelled));
            assert!(f.looks.is_empty() && f.said == [Says::Preparing], "Esc at {esc}: the screen was never looked at");
        }
        // (and later on it is as it was: nothing is kept)
        let mut f = Fake::new(&[(100, 90)], &[(300, End::Cancel)]);
        assert!(matches!(f.run(), Outcome::Cancelled));
    }

    #[test]
    fn a_look_that_fails_keeps_what_was_joined_as_a_part() {
        // The last look (Done) gives no picture: the page until then, said to be a part.
        let mut f = Fake::new(&[(100, 90), (200, 210)], &[(400, End::Done)]);
        f.blind = 395;
        let Outcome::Page { px, rows, part, cut } = f.run() else { panic!("the page is not thrown away") };
        assert!(part && !cut && rows == 210 + H && px == f.pg[..rows * W * 4]);
        // The screen gone for good while it runs: it ends by itself, soon, with what there is.
        let mut f = Fake::new(&[(100, 90), (200, 210), (900, 300)], &[]);
        f.blind = 500;
        let Outcome::Page { px, rows, part, .. } = f.run() else { panic!() };
        assert!(part && rows == 210 + H && px == f.pg[..rows * W * 4]);
        assert!(f.t < 500 + 2 * BLIND as u64 * LOOK_MS, "ended at {}", f.t);
        // Gone for a moment only (a display changing): nothing is lost, and it is no part.
        let mut f = Fake::new(&[(100, 90), (200, 210), (420, 300)], &[(700, End::Done)]);
        (f.blind, f.sees) = (300, 400);
        let out = f.run();
        assert!(whole(out, &f.pg, 300));
        // Not even a first picture: there is nothing to keep.
        let mut f = Fake::new(&[], &[(400, End::Done)]);
        f.blind = 0;
        assert!(matches!(f.run(), Outcome::Failed));
    }

    #[test]
    fn it_ends_by_itself_when_whatever_could_end_it_is_gone() {
        // (the control and the watch on the mouse and the keys went away while it ran)
        let mut f = Fake::new(&[(100, 90), (200, 210)], &[]);
        f.owner_until = 350;
        let Outcome::Page { px, rows, part, .. } = f.run() else { panic!() };
        assert!(part && rows == 210 + H && px == f.pg[..rows * W * 4]);
        assert!(f.t < 350 + 2 * LOOK_MS, "ended at {}", f.t);
        // (gone before it began: nothing is looked at)
        let mut f = Fake::new(&[], &[]);
        f.owner_until = 0;
        assert!(matches!(f.run(), Outcome::Failed) && f.looks.is_empty());
        // at the height limit it goes on waiting for Done, and Done still ends it
        let mut f = Fake::new(&[(100, 90), (200, 210), (300, 330)], &[(800, End::Done)]);
        let out = session(&mut f, W, H, 1.0, 400);
        let Outcome::Page { rows, cut, .. } = out else { panic!() };
        assert!(cut && rows == 90 + H && f.said.last() == Some(&Says::Full) && f.t < 900);
    }

    #[test]
    fn the_control_says_the_height_and_done_is_where_it_is_drawn() {
        assert_eq!(words(Says::Height(0)), "0 px");
        assert_eq!(words(Says::Height(980)), "980 px");
        assert_eq!(words(Says::Height(3240)), "3 240 px");
        assert_eq!(words(Says::Height(120_000)), "120 000 px");
        for s in [1.0f32, 1.25, 1.5, 2.0, 3.0] {
            let (lw, lh) = size(s);
            let o = (PM * s).round();
            // everything it can say fits between the arrow and Done
            for says in [Says::Height(120_000), Says::Lost, Says::Full, Says::Preparing] {
                let tw = text::measure(&words(says), Font::Strong, s).0 as f32;
                assert!(38.0 * s + tw <= (DONE.0 - 4.0) * s, "{says:?} at {s}: {tw}");
            }
            assert!(text::measure("Done", Font::Strong, s).0 as f32 <= (DONE.1 - DONE.0 - 12.0) * s);
            // Done is hit where it is, and nowhere else
            let mid = ((o + (DONE.0 + DONE.1) / 2.0 * s) as i32, (o + PH / 2.0 * s) as i32);
            assert!(on_done(mid.0, mid.1, s));
            assert!(!on_done((o + 30.0 * s) as i32, mid.1, s) && !on_done(mid.0, 2, s) && !on_done(lw - 2, mid.1, s));
            // pointed at, only Done changes; and a new height changes the picture
            let pic = |says: Says, hover: bool| {
                let mut buf = vec![0u8; (lw * lh * 4) as usize];
                render(&mut buf, lw, lh, s, says, hover);
                buf
            };
            let (a, b) = (pic(Says::Height(3240), false), pic(Says::Height(3240), true));
            assert!(a != b);
            for (i, (p, q)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
                if p != q {
                    let x = (i as i32 % lw) as f32;
                    assert!(x >= o + (DONE.0 - 14.0) * s, "the hover reached {x} at {s}");
                }
            }
            assert!(a != pic(Says::Height(3300), false));
            // (the capsule's own shadow stays inside its window: the edge is see-through)
            assert!(a[3] == 0 && a[a.len() - 1] == 0);
        }
    }

    #[test]
    fn the_control_comes_in_and_with_less_motion_it_is_there_at_once() {
        assert_eq!(arrive(0.0, 2.0, false), (0, 12));
        let (a, dy) = arrive(ARRIVE / 2.0, 2.0, false);
        assert!(a > 100 && a < 255 && dy > 0 && dy < 12);
        assert_eq!(arrive(ARRIVE, 2.0, false), (255, 0));
        assert_eq!(arrive(0.0, 2.0, true), (255, 0));
    }

    /// How long the control takes to draw at 200 % and 300 %, and how long one more picture of
    /// a 4K-wide area takes to join: for 120 frames a second the control must be under 8.3 ms.
    /// (`cargo test --release hand_frame_time -- --ignored --nocapture`)
    #[test]
    #[ignore]
    fn hand_frame_time() {
        for s in [2.0f32, 3.0] {
            let (lw, lh) = size(s);
            let mut buf = vec![0u8; (lw * lh * 4) as usize];
            let mut times = Vec::new();
            for k in 0..60 {
                let t0 = std::time::Instant::now();
                render(&mut buf, lw, lh, s, Says::Height(3000 + k * 37), k % 2 == 0);
                times.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(|a, b| a.total_cmp(b));
            eprintln!("the control at {s}: median {:.2} ms, worst {:.2} ms", times[times.len() / 2], times[times.len() - 1]);
        }
        let (w, h) = (3840usize, 1800usize);
        let pg = page(w, 6000);
        let mut j = Joiner::new(view(&pg, w, h, 0), w, h, 2.0, 120_000, true);
        let mut times = Vec::new();
        for at in [40, 80, 120, 400, 900, 880, 1500, 1500, 2300] {
            let v = view(&pg, w, h, at);
            let t0 = std::time::Instant::now();
            let step = j.push(v, None);
            times.push((t0.elapsed().as_secs_f64() * 1000.0, step));
        }
        eprintln!("joining 3840 x 1800: {times:.1?}");
        // (a page that is mostly empty lines up after a fashion at nearly every distance, and
        // one that repeats at many: the most there is to hold against each other)
        for (name, pg) in [("mostly empty", writing(w, 6000, 44)), ("repeating", rows_alike(w, 6000, 0))] {
            let mut j = Joiner::new(view(&pg, w, h, 0), w, h, 2.0, 120_000, true);
            let mut times = Vec::new();
            for at in [40, 80, 121, 400, 900, 880, 1500, 1500, 2300] {
                let v = view(&pg, w, h, at);
                let t0 = std::time::Instant::now();
                let step = j.push(v, None);
                times.push((t0.elapsed().as_secs_f64() * 1000.0, step));
            }
            eprintln!("joining 3840 x 1800, {name}: {times:.1?}");
        }
    }

    /// Replays a step of the automatic capture that could not be joined, from the two pictures
    /// a test run kept (`Pager::unjoined`; on a Mac `unjoined-N-prev.png` and `-cur.png` in
    /// `SKYSHOT_OUT_DIR`), and says why:
    /// `SKYSHOT_JOIN_PREV=a.png SKYSHOT_JOIN_CUR=b.png [SKYSHOT_JOIN_SCALE=2] [SKYSHOT_JOIN_NEAR=80]
    /// cargo test --release replay_an_unjoined_step -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn replay_an_unjoined_step() {
        let var = |k: &str| std::env::var(k).ok();
        let (Some(a), Some(b)) = (var("SKYSHOT_JOIN_PREV"), var("SKYSHOT_JOIN_CUR")) else {
            eprintln!("replay: SKYSHOT_JOIN_PREV and SKYSHOT_JOIN_CUR (two PNGs) are needed");
            return;
        };
        let scale: f32 = var("SKYSHOT_JOIN_SCALE").and_then(|v| v.parse().ok()).unwrap_or(2.0);
        let read = |f: &str| crate::output::decode_png(&std::fs::read(f).expect("the PNG can be read")).expect("a PNG");
        let (pa, pb) = (read(&a), read(&b));
        assert_eq!((pa.w, pa.h), (pb.w, pb.h), "the two pictures are the same size");
        let (w, h) = (pa.w as usize, pa.h as usize);
        let near: usize = var("SKYSHOT_JOIN_NEAR").and_then(|v| v.parse().ok()).unwrap_or((100.0 * scale) as usize);
        eprintln!("replay: {w} x {h} at {scale}, told {near} rows");
        eprintln!("replay: the same picture but for a few rows (settled): {}", settled(&pb.px, &pa.px, w));
        let (ba, bb) = (row_bands(&pa.px, w, h), row_bands(&pb.px, w, h));
        let still = still_bottom(&ba, &bb);
        let bottom = ((24.0 * scale) as usize).min(h / 4).max(still.min(h / 3));
        eprintln!("replay: rows that stood still at the bottom {still}, the bottom edge kept back {bottom}");
        let changed = (0..BANDS).map(|i| (h / 8..h - bottom).filter(|y| ba[*y][i] != bb[*y][i]).count()).collect::<Vec<_>>();
        eprintln!("replay: rows changed in each of the {BANDS} strips: {changed:?}");
        eprintln!("replay: shift_bands near {near}: {:?}", crate::ui::stitch::shift_bands(&ba, &bb, bottom, near));
        eprintln!("replay: shift_checked: {:?}; shift_sure (every distance, both ways): {:?}", shift_checked(&ba, &bb, bottom, near), shift_sure(&ba, &bb, bottom));
        // Row y of the new picture against row y + d of the old one: how many are the same to
        // the byte, how many in most strips, for the distances where most are.
        let row = w * 4;
        let content = h - bottom;
        let mut by_d: Vec<(usize, usize, usize)> = (1..content - 16)
            .map(|d| {
                let rows = content - d;
                let exact = (0..rows).filter(|y| pb.px[y * row..(y + 1) * row] == pa.px[(y + d) * row..(y + d + 1) * row]).count();
                let strips = (0..rows).filter(|y| (0..BANDS).filter(|i| bb[*y][*i] == ba[y + d][*i]).count() * 5 >= BANDS * 3).count();
                (d, exact, strips)
            })
            .collect();
        // (the distance at which the pixels are nearest, if not the same: every fourth row)
        let near_px = |d: usize| -> u64 {
            (0..content - d).step_by(4).map(|y| pb.px[y * row..(y + 1) * row].iter().zip(&pa.px[(y + d) * row..(y + d + 1) * row]).map(|(p, q)| p.abs_diff(*q) as u64).sum::<u64>()).sum::<u64>() / ((content - d) as u64 / 4 + 1)
        };
        let closest = (1..content - 16).min_by_key(|d| near_px(*d)).unwrap_or(1);
        by_d.sort_by_key(|(_, e, s)| std::cmp::Reverse((*s, *e)));
        let mut show: Vec<usize> = by_d.iter().take(3).map(|t| t.0).collect();
        for d in [near, closest] {
            if d >= 1 && d < content - 16 && !show.contains(&d) {
                show.push(d);
            }
        }
        for d in show {
            let (_, exact, strips) = by_d.iter().find(|t| t.0 == d).copied().unwrap_or((d, 0, 0));
            // (and how far off the pixels that differ are, and where)
            let (mut off, mut most, mut hist) = (0usize, 0i32, [0usize; 4]);
            for y in 0..content - d {
                for (p, q) in pb.px[y * row..(y + 1) * row].chunks_exact(4).zip(pa.px[(y + d) * row..(y + d + 1) * row].chunks_exact(4)) {
                    let m = (0..3).map(|c| (p[c] as i32 - q[c] as i32).abs()).max().unwrap_or(0);
                    off += (m > 0) as usize;
                    most = most.max(m);
                    hist[(m as usize).min(3)] += 1;
                }
            }
            let tag = if d == near && d == closest { " (told, and nearest)" } else if d == near { " (told)" } else if d == closest { " (nearest)" } else { "" };
            eprintln!("replay: moved {d}{tag}: rows the same to the byte {exact}, in most strips {strips}, of {}; pixels off {off} of {}, by at most {most}; off by 0/1/2/3+: {hist:?}; summed difference a row {}", content - d, (content - d) * w, near_px(d));
        }
        let mut j = Joiner::new(pa.px.clone(), w, h, scale, 60_000, false);
        eprintln!("replay: as the automatic capture joins it: {:?}", j.push(pb.px.clone(), Some(near)));
    }

    #[test]
    fn interactive_control_hits_done_and_cancel_cleanly() {
        for s in [1.0f32, 2.0] {
            let (lw, lh) = size_interactive(s);
            let o = (PM * s).round();
            let done_mid = ((o + (DONE_I.0 + DONE_I.1) / 2.0 * s) as i32, (o + PH / 2.0 * s) as i32);
            let cancel_mid = ((o + (CANCEL_I.0 + CANCEL_I.1) / 2.0 * s) as i32, (o + PH / 2.0 * s) as i32);
            assert_eq!(hit_interactive(done_mid.0, done_mid.1, s), PillHover::Done);
            assert_eq!(hit_interactive(cancel_mid.0, cancel_mid.1, s), PillHover::Cancel);
            assert_eq!(hit_interactive((o + 30.0 * s) as i32, done_mid.1, s), PillHover::None);
            let mut buf = vec![0u8; (lw * lh * 4) as usize];
            render_interactive(&mut buf, lw, lh, s, Says::Height(3240), PillHover::Cancel);
            assert!(buf.iter().any(|&b| b != 0));
        }
    }

    #[test]
    fn joiner_render_preview_scales_and_anchors_to_bottom_when_tall() {
        let (w, h) = (400, 200);
        let first = page(w, h);
        let mut join = Joiner::new(first.clone(), w, h, 1.0, 5000, true);
        let (pw, ph, px) = join.render_preview(100, 300).expect("initial preview");
        assert_eq!((pw, ph), (100, 50));
        assert_eq!(px.len(), pw * ph * 4);

        // Append several strips so scaled height > 80 px and verify preview caps cleanly at 80 px.
        let mut full = first;
        for step in 1..=6 {
            let extra = page(w, h + step * 80);
            let slice = extra[step * 80 * w * 4..(step * 80 + h) * w * 4].to_vec();
            assert_eq!(join.push(slice, None), Step::Added(80));
            full = extra;
        }
        let _ = full;
        let (pw2, ph2, px2) = join.render_preview(100, 80).expect("capped preview");
        assert_eq!((pw2, ph2), (100, 80));
        assert_eq!(px2.len(), pw2 * ph2 * 4);
    }

    #[test]
    fn place_preview_prefers_right_then_left_then_inset() {
        let m = (0, 0, 1440, 900);
        assert_eq!(place_preview((100, 120, 600, 700), m, 224, 500), (612, 120));
        assert_eq!(place_preview((800, 120, 1400, 700), m, 224, 500), (564, 120));
        assert_eq!(place_preview((20, 50, 1420, 850), m, 224, 500), (1208, 50));
    }
}
