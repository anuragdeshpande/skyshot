//! Lining up two pictures of a scrolled page (for the scrolling capture).

/// How many upright strips a picture is cut into for `row_bands`.
pub const BANDS: usize = 16;

/// How far (in units, points on a Mac) the pointer has to be moved from where the capture
/// keeps it to stop a scrolling capture: a deliberate move, not a hand twitching on the mouse.
pub const STOP_MOVE: f32 = 40.0;

/// One number per upright strip of each row of the picture: the picture is cut into strips
/// of equal width, so that parts of a window that stay in place while the
/// page moves (a sidebar, the window's edges, a scroll bar) only spoil their own strips.
pub fn row_bands(px: &[u8], w: usize, h: usize) -> Vec<[u64; BANDS]> {
    let bw = (w / BANDS).max(1);
    (0..h)
        .map(|y| {
            let mut out = [0u64; BANDS];
            for (i, slot) in out.iter_mut().enumerate() {
                let (x0, x1) = ((i * bw).min(w), ((i + 1) * bw).min(w));
                let mut hash = 0xcbf2_9ce4_8422_2325u64;
                for p in px[(y * w + x0) * 4..(y * w + x1) * 4].chunks_exact(4) {
                    // (the alpha byte is left out)
                    hash = (hash ^ (p[0] as u64 | (p[1] as u64) << 8 | (p[2] as u64) << 16)).wrapping_mul(0x100_0000_01b3);
                }
                *slot = hash;
            }
            out
        })
        .collect()
}

/// How many rows at the bottom of two pictures are the same in both: a bar that stays in
/// place while the page moves under it (0 when the bottom moved like the rest).
pub fn still_bottom(a: &[[u64; BANDS]], b: &[[u64; BANDS]]) -> usize {
    let h = a.len().min(b.len());
    (0..h).rev().take_while(|y| a[*y] == b[*y]).count()
}

/// How many rows the content moved up between two pictures, by their `row_bands`.
///
/// Row y of the new picture should equal row y + d of the old one. Only the strips that changed
/// between the two pictures have a say (a sidebar that stands still has none), and a row counts as moved when most of those strips
/// did. The top eighth is left out (headers that stay in place), so are the last `bottom` rows
/// (a bar that stays at the bottom), and rows that look like their neighbour (blank space) are
/// no evidence. A part of the rows may fail (something that popped up over the page): the
/// shift that most rows agree on wins. `near` is how far the page was asked to move: that
/// neighbourhood is tried first, which is much quicker than trying everything.
pub fn shift_bands(a: &[[u64; BANDS]], b: &[[u64; BANDS]], bottom: usize, near: usize) -> Option<usize> {
    let h = a.len().min(b.len()).saturating_sub(bottom);
    // (an eighth at the top is left out here, so that pictures may overlap by less)
    let y0 = h / 8;
    let top = h.saturating_sub(y0 + 16);
    // The strips in which at least a fifth of the rows changed: the page itself.
    let mut moving = [false; BANDS];
    let mut n_moving = 0;
    for (i, m) in moving.iter_mut().enumerate() {
        let changed = (y0..h).filter(|y| a[*y][i] != b[*y][i]).count();
        *m = changed * 5 >= h - y0;
        n_moving += *m as usize;
    }
    if n_moving == 0 {
        return None;
    }
    let try_range = |from: usize, to: usize| -> Option<usize> {
        let mut best: Option<(usize, usize, usize)> = None; // (d, share of rows in 1/1000, evidence)
        for d in from.max(1)..to.min(top) {
            let (mut same, mut total, mut evidence) = (0usize, 0usize, 0usize);
            for y in y0..h - d {
                total += 1;
                let hits = (0..BANDS).filter(|i| moving[*i] && b[y][*i] == a[y + d][*i]).count();
                if hits * 5 >= n_moving * 3 {
                    same += 1;
                    if y > 0 && b[y] != b[y - 1] {
                        evidence += 1;
                    }
                }
            }
            let share = same * 1000 / total.max(1);
            if total >= 16 && share >= 750 && evidence >= 6 && best.map(|(_, s, e)| (share, evidence) > (s, e)).unwrap_or(true) {
                best = Some((d, share, evidence));
            }
        }
        best.map(|(d, _, _)| d)
    };
    try_range(near.saturating_sub(8), near + 9).or_else(|| try_range(1, top))
}

/// How the page moved between two pictures taken while the user scrolls it by hand.
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum Moved {
    /// Down the page by so many rows (what it shows moved up).
    On(usize),
    /// Back up the page by so many rows.
    Back(usize),
    /// More than one distance fits, and none of them clearly better than the rest (a page that
    /// repeats: a table, a list of rows that look alike).
    Unsure,
    /// No distance fits.
    Nowhere,
}

/// One distance at which two pictures line up, as `shift_sure` found it.
struct Fit {
    /// Row y of the new picture is row y + s of the old one.
    s: isize,
    /// Of the rows that say something (unlike the row above them): how many are the same in
    /// every strip that moves, and how many are not.
    full: usize,
    miss: usize,
}

impl Fit {
    /// How much of what says something does not fit, 0 to 1.
    fn rate(&self) -> f32 {
        self.miss as f32 / (self.full + self.miss).max(1) as f32
    }
}

/// How far the page moved between two pictures when nobody knows how far it was asked to
/// (scrolled by hand), up or down, by their `row_bands`.
///
/// A distance fits as in `shift_bands`. But a page that repeats (rows of a table, a pattern)
/// fits at several distances, and the nearest is not the right one: so every distance that
/// fits is found, both ways, and they are held against each other across all the rows the
/// pictures share, in every strip that moves. What tells the rows of such a page apart (a
/// narrow strip at the side with their numbers) then decides. The one that fits has to beat
/// every other clearly; when none does, the answer is `Unsure`, never the shortest.
pub fn shift_sure(prev: &[[u64; BANDS]], cur: &[[u64; BANDS]], bottom: usize) -> Moved {
    sure(prev, cur, bottom, None)
}

/// How far the page moved on between two pictures when the automatic capture asked it to
/// move about `near` rows: where `shift_bands` finds it near there, but only when no other
/// distance fits as well (`shift_sure`'s look at all of them, the guess among them). On a page
/// that repeats the guess may fit and be wrong (a few rows instead of a whole stretch, or a
/// stretch too many): then the distance that clearly fits better is the one, and with none
/// clearly better the answer is `Unsure`, never the guess. A page that only fits at one
/// distance is lined up as it always was.
pub fn shift_checked(a: &[[u64; BANDS]], b: &[[u64; BANDS]], bottom: usize, near: usize) -> Moved {
    let Some(guess) = shift_bands(a, b, bottom, near) else { return Moved::Nowhere };
    match sure(a, b, bottom, Some(guess)) {
        Moved::On(d) => Moved::On(d),
        // (nothing else to hold it against: as it always was)
        Moved::Nowhere => Moved::On(guess),
        // (the page cannot have gone back up; a match back there means it repeats)
        Moved::Back(_) | Moved::Unsure => Moved::Unsure,
    }
}

/// `shift_sure`, with `guess` (a distance on down the page) held against the others however
/// it does in the first quick look.
fn sure(prev: &[[u64; BANDS]], cur: &[[u64; BANDS]], bottom: usize, guess: Option<usize>) -> Moved {
    let h = prev.len().min(cur.len()).saturating_sub(bottom);
    let y0 = h / 8;
    let top = h.saturating_sub(y0 + 16);
    // The strips in which at least a fifth of the rows changed: the page itself.
    let mut moving = [false; BANDS];
    let mut n_moving = 0;
    for (i, m) in moving.iter_mut().enumerate() {
        let changed = (y0..h).filter(|y| prev[*y][i] != cur[*y][i]).count();
        *m = changed * 5 >= h - y0;
        n_moving += *m as usize;
    }
    if n_moving == 0 {
        return Moved::Nowhere;
    }
    // One number per row for all the strips that move: two rows that are the same there are
    // known at one look.
    let key = |rows: &[[u64; BANDS]]| -> Vec<u64> {
        rows[..h].iter().map(|r| (0..BANDS).filter(|i| moving[*i]).fold(0xcbf2_9ce4_8422_2325u64, |k, i| (k ^ r[i]).wrapping_mul(0x100_0000_01b3))).collect()
    };
    let (kp, kc) = (key(prev), key(cur));
    let cells = |x: &[u64; BANDS], y: &[u64; BANDS]| (0..BANDS).filter(|i| moving[*i] && x[*i] == y[*i]).count();
    let mut fits: Vec<Fit> = Vec::new();
    // (on down the page: the new picture's rows are found further down the old one; back up:
    // the other way round)
    for back in [false, true] {
        let (a, b, ka, kb) = if back { (cur, prev, &kc, &kp) } else { (prev, cur, &kp, &kc) };
        let same = |y: usize, d: usize| kb[y] == ka[y + d] || cells(&b[y], &a[y + d]) * 5 >= n_moving * 3;
        // (the rows that say something: unlike the row above them)
        let saying: Vec<usize> = (y0.max(1)..h).filter(|y| b[*y] != b[*y - 1]).collect();
        for d in 1..top {
            let total = h - d - y0;
            // A look at a few rows first, since most distances fit nowhere: some spread over
            // all of it, of which half must fit, and some of those that say something, of
            // which a quarter must (on a page that is mostly empty the empty rows fit
            // anywhere).
            if back || guess != Some(d) {
                let n = total.min(32);
                let near = (0..n).filter(|i| same(y0 + i * total / n + (i * 7) % (total / n).max(1), d)).count();
                if near * 2 < n {
                    continue;
                }
                let said = saying.partition_point(|y| *y < h - d);
                let n = said.min(32);
                if said < 6 || (0..n).filter(|i| same(saying[i * said / n], d)).count() * 4 < n {
                    continue;
                }
            }
            let (mut ok, mut evidence, mut full, mut miss) = (0usize, 0usize, 0usize, 0usize);
            // (the strips of a row that say something: unlike the same strip of the row above,
            // and of those how many are found there; and the rows with two or more such strips
            // in which at least half are found, and those in which fewer are)
            let (mut told, mut found, mut rows_in, mut rows_out) = (0usize, 0usize, 0usize, 0usize);
            for y in y0..h - d {
                let whole = kb[y] == ka[y + d];
                let says = y > 0 && b[y] != b[y - 1];
                if whole || cells(&b[y], &a[y + d]) * 5 >= n_moving * 3 {
                    ok += 1;
                    evidence += says as usize;
                }
                if says {
                    full += whole as usize;
                    miss += !whole as usize;
                    let (mut t, mut f) = (0usize, 0usize);
                    for i in (0..BANDS).filter(|i| moving[*i] && b[y][*i] != b[y - 1][*i]) {
                        t += 1;
                        f += (b[y][i] == a[y + d][i]) as usize;
                    }
                    (told, found) = (told + t, found + f);
                    if t >= 2 {
                        if (t - f) * 2 <= t {
                            rows_in += 1;
                        } else {
                            rows_out += 1;
                        }
                    }
                }
            }
            // Most of a row may be the same at any distance where it is empty (the space after
            // a short line of text, the margin, a flat band): rows that fit in most strips are
            // no proof then. What has something in it has to be found there too: three in four
            // of such strips in all, and at least half of them in four times as many rows as
            // not. True, all are, or nine in ten where one strip is half under a sidebar with
            // words of its own (it never comes back whole); lines of text laid over other lines
            // are found in their empty strips and at the edges of flat bands, hardly ever in the
            // words or the numbers beside them (in the trial, 30 strips of 341). And short of
            // all of them, as much as four rows full of words: a sliver of flat bands and edges
            // in common at the end of the area's reach, most but not all found, is too little
            // to tell.
            if total >= 16 && ok * 1000 / total >= 750 && evidence >= 6 && (found == told || found >= 4 * n_moving) && found * 4 >= told * 3 && rows_in >= 4 * rows_out {
                fits.push(Fit { s: if back { -(d as isize) } else { d as isize }, full, miss });
            }
        }
    }
    // The one of which the least does not fit, and of those the one with the most that does.
    let Some(best) = fits.iter().min_by(|x, y| x.rate().total_cmp(&y.rate()).then(y.full.cmp(&x.full))) else { return Moved::Nowhere };
    // Whether `best` is clearly better than another: far less of it does not fit; or, in the
    // rows of the new picture that both account for, it is the better one in at least six,
    // and the other in hardly any.
    let beats = |o: &Fit| -> bool {
        if o.miss >= 6 && o.rate() >= best.rate() + 0.3 {
            return true;
        }
        let from = 0.max(-best.s).max(-o.s);
        let to = (h as isize).min(h as isize - best.s).min(h as isize - o.s);
        let (mut mine, mut theirs) = (0usize, 0usize);
        for y in from..to.max(from) {
            let (y, p, q) = (y as usize, (y + best.s) as usize, (y + o.s) as usize);
            if kp[p] == kp[q] {
                continue;
            }
            let (c, d) = (cells(&cur[y], &prev[p]), cells(&cur[y], &prev[q]));
            mine += (c > d) as usize;
            theirs += (d > c) as usize;
        }
        mine >= 6 && mine >= theirs * 4
    };
    if !fits.iter().all(|o| o.s == best.s || beats(o)) {
        return Moved::Unsure;
    }
    if best.s < 0 {
        Moved::Back(-best.s as usize)
    } else {
        Moved::On(best.s as usize)
    }
}

/// Paints over what stood still at the sides of the area while the page moved (a sidebar, the
/// window's own edges) in the rows just added from `cur`, so that it shows once, at the top,
/// instead of over and over down the picture. `rows` is the height of the part that moves;
/// `gap` is how wide a stretch that does move (a scroll bar at the very edge) may be without
/// ending a side.
#[allow(dead_code)] // (one of the two systems does not use it yet)
pub fn clear_sides(prev: &[u8], cur: &[u8], added: &mut [u8], w: usize, rows: usize, gap: usize) {
    let (left, right) = still_sides(prev, cur, w, rows, gap);
    paint_sides(cur, added, w, rows, left, right);
}

/// How many columns at the left and at the right of the area stood still between two pictures
/// while the page moved: (left, right), 0 where there is no such side.
pub fn still_sides(prev: &[u8], cur: &[u8], w: usize, rows: usize, gap: usize) -> (usize, usize) {
    // Which columns stood still: at most four rows in a hundred changed (a sidebar that marks
    // where the reader is changes a little).
    let mut changed = vec![0u32; w];
    for y in 0..rows {
        let (ra, rb) = (&prev[y * w * 4..(y + 1) * w * 4], &cur[y * w * 4..(y + 1) * w * 4]);
        for (x, (p, q)) in ra.chunks_exact(4).zip(rb.chunks_exact(4)).enumerate() {
            changed[x] += (p[..3] != q[..3]) as u32;
        }
    }
    let still: Vec<bool> = changed.iter().map(|n| *n as usize * 25 <= rows).collect();
    // How far the still part reaches in from each edge. The columns that moved on the way
    // count together, not each stretch alone: a scroll bar at the very edge is one stretch,
    // while a gutter of line numbers moves in many narrow stretches with still columns
    // between its digits (which alone would never end it), and is the page's.
    let reach = |cols: &mut dyn Iterator<Item = usize>| -> usize {
        let (mut reach, mut moving, mut n) = (0, 0, 0);
        for x in cols {
            n += 1;
            if still[x] {
                reach = n;
            } else {
                moving += 1;
                if moving > gap {
                    break;
                }
            }
        }
        reach
    };
    // A side has to end in a clean gutter: a stretch where nothing changed at all. Without
    // this the ends of the page's own lines of text, which change only here and there, would
    // count as part of the side and be painted over.
    let clean = |n: usize, col: &dyn Fn(usize) -> usize| -> usize {
        let mut n = n;
        while n > 0 && !(n >= 16 && (n - 16..n).all(|i| changed[col(i)] == 0)) {
            n -= 1;
        }
        n
    };
    let left = clean(reach(&mut (0..w)), &|i| i);
    let right = clean(reach(&mut (0..w).rev()), &|i| w - 1 - i);
    // (a page that did not move at all has no sides; a few pixels of edge are not worth it)
    if left + right >= w {
        return (0, 0);
    }
    (if left >= 40 { left } else { 0 }, if right >= 40 { right } else { 0 })
}

/// Paints the first `left` and the last `right` columns of the rows in `added` plain, each
/// column in the colour most of it has in `cur`.
pub fn paint_sides(cur: &[u8], added: &mut [u8], w: usize, rows: usize, left: usize, right: usize) {
    for x in (0..left).chain(w - right..w) {
        let c = column_colour(cur, w, rows, x);
        for row in added.chunks_exact_mut(w * 4) {
            row[x * 4..x * 4 + 3].copy_from_slice(&c);
        }
    }
}

/// The colour most of a column has: its background. (Every fourth row is plenty.)
fn column_colour(cur: &[u8], w: usize, rows: usize, x: usize) -> [u8; 3] {
    let mut seen: std::collections::HashMap<[u8; 3], u32> = std::collections::HashMap::new();
    for y in (0..rows).step_by(4) {
        let i = (y * w + x) * 4;
        *seen.entry([cur[i], cur[i + 1], cur[i + 2]]).or_insert(0) += 1;
    }
    seen.into_iter().max_by_key(|(_, n)| *n).map(|(c, _)| c).unwrap_or([255; 3])
}

/// A sidebar that stood still and then starts to leave (at the end of the page it is pushed
/// up with the page) would show a piece of itself once more. `still` is the last picture in
/// which the side stood still, in the columns `x0..x1`. This finds how far up the side has
/// gone since then, and paints plain the rows of `added` (the last `d` rows of `cur`) that
/// lie within it. Rows below the side (a footer as wide as the page) are left alone.
#[allow(dead_code)] // (one of the two systems does not use it yet)
pub fn clear_leaving_side(still: &[u8], cur: &[u8], added: &mut [u8], w: usize, rows: usize, d: usize, x0: usize, x1: usize) {
    if x1 <= x0 || d == 0 || d > rows {
        return;
    }
    // One number per row of the strip, and whether the row has anything in it.
    let strip = |px: &[u8]| -> Vec<(u64, bool)> {
        (0..rows)
            .map(|y| {
                let r = &px[(y * w + x0) * 4..(y * w + x1) * 4];
                let mut hash = 0xcbf2_9ce4_8422_2325u64;
                let mut plain = true;
                for p in r.chunks_exact(4) {
                    hash = (hash ^ (p[0] as u64 | (p[1] as u64) << 8 | (p[2] as u64) << 16)).wrapping_mul(0x100_0000_01b3);
                    plain &= p[..3] == r[..3];
                }
                (hash, !plain)
            })
            .collect()
    };
    let (a, b) = (strip(still), strip(cur));
    // From where to where the side reached when it stood still.
    let (Some(first), Some(last)) = (a.iter().position(|r| r.1), a.iter().rposition(|r| r.1)) else { return };
    // How far up it has gone: the shift at which the most rows with something in them are the
    // same in both pictures.
    let mut best = (0usize, 0usize);
    for m in 0..rows.saturating_sub(24) {
        let n = (0..rows - m).filter(|y| b[*y].1 && b[*y].0 == a[*y + m].0).count();
        if n > best.1 {
            best = (m, n);
        }
    }
    let (m, n) = best;
    if n < 24 {
        return;
    }
    let colours: Vec<[u8; 3]> = (x0..x1).map(|x| column_colour(cur, w, rows, x)).collect();
    for (k, row) in added.chunks_exact_mut(w * 4).enumerate() {
        let y = rows - d + k;
        if (first..=last).contains(&(y + m)) {
            for (x, c) in (x0..x1).zip(&colours) {
                row[x * 4..x * 4 + 3].copy_from_slice(c);
            }
        }
    }
}

/// Whether two pictures are the same but for a few rows (a blinking caret, a spinner).
pub fn settled(a: &[u8], b: &[u8], w: usize) -> bool {
    let row = w * 4;
    let rows = a.len() / row;
    a.len() == b.len() && a.chunks_exact(row).zip(b.chunks_exact(row)).filter(|(p, q)| p != q).count() * 50 <= rows
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture `w` by `rows` whose pixel at (x, y) is `f(x, y)` (a grey).
    fn pic(w: usize, rows: usize, f: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        let mut px = Vec::with_capacity(w * rows * 4);
        for y in 0..rows {
            for x in 0..w {
                let v = f(x, y);
                px.extend_from_slice(&[v, v, v, 255]);
            }
        }
        px
    }

    /// The page's own text, moving: a grey from where on the page it is.
    fn text(x: usize, y: usize) -> u8 {
        ((x as u32 * 7 + y as u32 * 131) % 251) as u8
    }

    #[test]
    fn a_gutter_of_line_numbers_is_the_pages_and_a_sidebar_beside_a_scroll_bar_stands_still() {
        let (w, rows, d, gap) = (400, 300, 40, 36);
        // Line numbers at the left: a grey gutter 100 wide with four digits in it, each 12
        // wide with 4 still columns between them (a still column between every two would
        // alone never end a side), on lines 26 rows high; the page moves on by `d` rows.
        let gutter = |x: usize, y: usize| {
            if x >= 100 {
                text(x, y)
            } else if (10..74).contains(&x) && (x - 10) % 16 < 12 && y % 26 >= 8 && y % 26 < 18 && (x + y) % 3 != 0 {
                60
            } else {
                238
            }
        };
        let (a, b) = (pic(w, rows, gutter), pic(w, rows, |x, y| gutter(x, y + d)));
        assert_eq!(still_sides(&a, &b, w, rows, gap).0, 0, "the gutter moves with the page");
        // A sidebar 100 wide that stands still, with a scroll bar 14 wide at the very edge that
        // moves: the sidebar is a side.
        let side = |x: usize, y: usize, at: usize| if x < 14 { ((y + at) % 9) as u8 * 20 } else if x < 100 { 238 - (y % 50 == 0) as u8 * 100 } else { text(x, y + at) };
        let (a, b) = (pic(w, rows, |x, y| side(x, y, 0)), pic(w, rows, |x, y| side(x, y, d)));
        assert_eq!(still_sides(&a, &b, w, rows, gap).0, 100);
    }

    /// A page of lines of text, `w` wide and `rows` high: lines 52 rows apart, each with its
    /// number in a grey gutter at the left, words in dark marks on white (lines of all
    /// lengths, so the right of many is empty), a tinted flat line every ninth, an empty one
    /// every thirteenth.
    fn lines(w: usize, rows: usize) -> Vec<u8> {
        let mix = |a: usize, b: usize, c: usize| {
            let mut z = ((a as u64) << 40 ^ (b as u64) << 20 ^ c as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            (z ^ (z >> 31)) as usize
        };
        pic(w, rows, |x, y| {
            let (i, r) = (y / 52, y % 52);
            if x < 112 {
                // (the line's number: four digits, each a pattern of its own value)
                let k = (x.saturating_sub(16)) / 14;
                let digit = i / 10usize.pow(3 - k.min(3) as u32) % 10;
                let on = (16..72).contains(&x) && (14..34).contains(&r) && mix(digit, (x - 16) % 14 / 3, (r - 14) / 4) % 3 == 0;
                return if on { 80 } else { 238 };
            }
            if i % 9 == 4 {
                return 214;
            }
            if i % 13 == 6 || !(12..40).contains(&r) {
                return 255;
            }
            let end = 112 + 200 + mix(i, 0, 0) % (w - 340);
            if x >= end || (x - 112) % (40 + mix(i, x / 97, 1) % 60) < 10 {
                return 255;
            }
            if mix(i * 52 + r, x / 3, 7) % 4 == 0 { 30 } else { 255 }
        })
    }

    #[test]
    fn lines_of_text_over_other_lines_are_no_fit() {
        let (w, rows, h) = (960, 3700, 720);
        let page = lines(w, rows);
        let at = |y: usize| row_bands(&page[y * w * 4..(y + h) * w * 4], w, h);
        // what truly moved is found, by any distance the area shares
        for (from, to) in [(0, 13), (560, 600), (300, 520), (560, 1000), (900, 1400)] {
            assert_eq!(shift_sure(&at(from), &at(to), 48), Moved::On(to - from), "{from} to {to}");
            assert_eq!(shift_sure(&at(to), &at(from), 48), Moved::Back(to - from), "{to} back to {from}");
        }
        // and nothing for a jump further than the area, either way, from anywhere: its empty
        // strips, its flat bands and their edges fit here and there (before, dozens of these were
        // joined at a wrong distance)
        for jump in [800usize, 1000, 1440] {
            for from in (0..1500).step_by(3) {
                for (a, b) in [(from, from + jump), (from + jump, from)] {
                    let got = shift_sure(&at(a), &at(b), 48);
                    assert!(matches!(got, Moved::Nowhere | Moved::Unsure), "{a} to {b}: {got:?}");
                }
            }
        }
    }

    #[test]
    fn a_page_beside_a_sidebar_half_over_a_strip_still_fits() {
        // (the sidebar ends in the middle of the second strip: in that strip, rows of the page
        // never come back whole)
        let (w, rows, h) = (960, 3000, 720);
        let page = lines(w, rows);
        let view = |y: usize| {
            let mut v = page[y * w * 4..(y + h) * w * 4].to_vec();
            for (r, row) in v.chunks_exact_mut(w * 4).enumerate() {
                // (its own lines of words, standing still)
                for x in 0..90 {
                    let g = if (8..20).contains(&(r % 26)) && x >= 8 && (x * 7 + r * 13) % 5 < 2 { 40 } else { 245 };
                    row[x * 4..x * 4 + 3].copy_from_slice(&[g; 3]);
                }
            }
            v
        };
        let at = |y: usize| row_bands(&view(y), w, h);
        for (from, to) in [(0, 13), (560, 600), (300, 520), (100, 600)] {
            assert_eq!(shift_sure(&at(from), &at(to), 48), Moved::On(to - from), "{from} to {to}");
        }
    }
}

