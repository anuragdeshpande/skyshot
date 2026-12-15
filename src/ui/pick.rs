//! A short list to pick one thing from, in Skyshot's glass: a title and a row for each choice
//! (the computers of the group a pinned picture can be pinned on). Here is how it is measured
//! and drawn; its window is each system's own, and closes on a pick, on Esc and on a click
//! anywhere else.

use crate::draw::*;
use crate::glass;
use crate::text::{self, Font};
use tiny_skia::{Pixmap, PixmapMut};

/// The list's width, in design units.
pub const W: f32 = 232.0;
/// Room around it for its shadow.
pub const M: f32 = 30.0;
const HEAD_H: f32 = 34.0;
const ROW_H: f32 = 36.0;
const PAD: f32 = 6.0;
/// The most rows it shows.
pub const MAX: usize = 12;

/// The tile under the row the pointer is on, gliding from row to row as Devices' and the
/// panel's do (120 ms; it fades in over 90 and out over 120), and a row held down (firmer at
/// once). Only while the list is open (its window calls `opened` and `closed`, and draws again
/// while `animating`); without, the tile stands under the row at once. The arrow keys move it
/// at once: the keyboard's place is never late.
struct Motion {
    y: crate::ui::anim::Glide,
    on: crate::ui::anim::Glide,
    hot: crate::ui::panel::Hot<usize>,
    /// The next frame puts the tile where it goes at once (`View::step`).
    snap: bool,
}

thread_local! {
    static MOTION: std::cell::RefCell<Option<Motion>> = const { std::cell::RefCell::new(None) };
}

pub fn opened() {
    use crate::ui::anim::Glide;
    MOTION.with(|m| *m.borrow_mut() = Some(Motion { y: Glide::at(0.0), on: Glide::at(0.0), hot: crate::ui::panel::Hot::new(), snap: false }));
}

pub fn closed() {
    MOTION.with(|m| *m.borrow_mut() = None);
}

/// True while the tile still moves, fades or eases back from a press.
pub fn animating() -> bool {
    !crate::ui::anim::reduced() && MOTION.with(|m| m.borrow().as_ref().is_some_and(|m| m.y.busy() || m.on.busy() || m.hot.busy()))
}

/// A row goes down under the pointer (`None`: none there): it shows pressed at once; the pick
/// still waits for the button to come up.
pub fn press(row: Option<usize>) {
    MOTION.with(|m| {
        if let Some(mo) = m.borrow_mut().as_mut() {
            mo.hot.down(row);
        }
    });
}

/// The button came up, or the press was given up: the row eases back.
pub fn release() {
    MOTION.with(|m| {
        if let Some(mo) = m.borrow_mut().as_mut() {
            mo.hot.up();
        }
    });
}

/// Where the tile is drawn now (y, how much it shows), going to row `to`'s top (or away).
fn glide_tile(to: Option<f32>, row: Option<usize>) -> Option<(f32, f32)> {
    MOTION.with(|m| match m.borrow_mut().as_mut() {
        Some(mo) if !crate::ui::anim::reduced() => {
            mo.hot.track(row);
            let snap = std::mem::take(&mut mo.snap);
            match to {
                Some(y) => {
                    if snap || mo.on.val() <= 0.0 {
                        mo.y = crate::ui::anim::Glide::at(y);
                    }
                    if snap {
                        mo.on = crate::ui::anim::Glide::at(1.0);
                    }
                    mo.y.go(y, 0.12, true);
                    mo.on.go(1.0, crate::ui::anim::HOVER_IN, true);
                }
                None => mo.on.go(0.0, crate::ui::anim::HOVER_OUT, true),
            }
            let down = row.map(|r| mo.hot.down_of(r)).unwrap_or(0.0);
            Some((mo.y.val(), crate::ui::anim::lit(mo.on.val(), down)))
        }
        _ => to.map(|y| (y, 1.0)),
    })
}

pub struct View {
    pub title: String,
    pub rows: Vec<String>,
    pub hover: Option<usize>,
    /// The rows that carry a tick (the computers the picture is pinned on already); a row
    /// beyond its end carries none.
    pub marks: Vec<bool>,
}

impl View {
    pub fn new(title: &str, rows: &[String]) -> View {
        View { title: title.to_string(), rows: rows.iter().take(MAX).cloned().collect(), hover: None, marks: Vec::new() }
    }

    /// Says which rows carry a tick.
    pub fn with_marks(mut self, marks: &[bool]) -> View {
        self.marks = marks.iter().take(MAX).copied().collect();
        self
    }

    fn marked(&self, i: usize) -> bool {
        self.marks.get(i).copied().unwrap_or(false)
    }

    /// The list's height, in design units.
    pub fn height(&self) -> f32 {
        HEAD_H + self.rows.len() as f32 * ROW_H + PAD
    }

    /// The row at (x, y), in design units from the list's top left corner.
    pub fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        if !(PAD..W - PAD).contains(&x) || y < HEAD_H {
            return None;
        }
        let i = ((y - HEAD_H) / ROW_H) as usize;
        (i < self.rows.len()).then_some(i)
    }

    /// An arrow key: the row above or below the one lit (from none: the first, or the last).
    pub fn step(&mut self, down: bool) {
        let n = self.rows.len();
        if n == 0 {
            return;
        }
        self.hover = Some(match (self.hover, down) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        });
        // (the keyboard's place shows at once, not gliding there)
        MOTION.with(|m| {
            if let Some(mo) = m.borrow_mut().as_mut() {
                mo.snap = true;
            }
        });
    }
}

/// Draws the list into a premultiplied BGRA buffer of lw x lh pixels (the list and the room
/// for its shadow). `bd` is the blurred screen behind it.
pub fn draw(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, bd: Option<&Pixmap>) {
    buf.fill(0);
    let o = (M * s).round();
    let u = |x: f32| o + x * s;
    let th = |f: Font| text::measure("Ag", f, s).1 as f32 / s;
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        glass::panel(&mut pm, bd, o, o, W * s, (v.height() * s).round(), 12.0 * s, s * 0.8, 150);
        fill_rect(&mut pm, u(0.0) + 1.0, u(HEAD_H - 2.0).round(), W * s - 2.0, 1.0, layer(), la(18));
        // (the tile glides from row to row)
        if let Some((ty, on)) = glide_tile(v.hover.map(|i| HEAD_H + i as f32 * ROW_H), v.hover) {
            hover_tile(&mut pm, u(PAD), u(ty + 2.0), (W - 2.0 * PAD) * s, (ROW_H - 4.0) * s, 7.0 * s, on, false, false, s);
        }
        for (i, _) in v.rows.iter().enumerate() {
            let y = HEAD_H + i as f32 * ROW_H;
            draw_icon(&mut pm, Icon::Monitor, u(PAD + 18.0), u(y + ROW_H / 2.0), 15.0 * s, if v.hover == Some(i) { ACCENT } else { soft() });
            if v.marked(i) {
                draw_icon(&mut pm, Icon::Check, u(W - PAD - 16.0), u(y + ROW_H / 2.0), 13.0 * s, 0x7fd9a4);
            }
        }
    }
    let title = crate::ui::panel::fit_end(&v.title, W - 28.0, Font::Small, s);
    text::draw(buf, lw, lh, (o + 14.0 * s).round() as i32, (o + (HEAD_H - 2.0 - th(Font::Small)) / 2.0 * s).round() as i32, &title, Font::Small, muted(), 255, s);
    for (i, name) in v.rows.iter().enumerate() {
        let y = HEAD_H + i as f32 * ROW_H;
        let name = crate::ui::panel::fit_end(name, W - PAD - 36.0 - 14.0 - if v.marked(i) { 20.0 } else { 0.0 }, Font::Body, s);
        text::draw(buf, lw, lh, (o + (PAD + 36.0) * s).round() as i32, (o + (y + (ROW_H - th(Font::Body)) / 2.0) * s).round() as i32, &name, Font::Body, if v.hover == Some(i) { ink() } else { soft() }, 255, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(n: usize) -> View {
        View::new("Pin on", &(0..n).map(|i| format!("Computer {i}")).collect::<Vec<_>>())
    }

    #[test]
    fn a_row_is_hit_where_it_is_drawn_and_nothing_else_is_one() {
        let v = view(3);
        assert_eq!(v.row_at(W / 2.0, HEAD_H + 1.0), Some(0));
        assert_eq!(v.row_at(W / 2.0, HEAD_H + ROW_H + ROW_H / 2.0), Some(1));
        assert_eq!(v.row_at(W / 2.0, HEAD_H + 3.0 * ROW_H - 1.0), Some(2));
        assert_eq!(v.row_at(W / 2.0, HEAD_H + 3.0 * ROW_H + 1.0), None);
        assert_eq!(v.row_at(W / 2.0, HEAD_H - 1.0), None);
        assert_eq!(v.row_at(2.0, HEAD_H + 10.0), None);
        assert_eq!(v.row_at(W + 5.0, HEAD_H + 10.0), None);
        assert!((v.height() - (HEAD_H + 3.0 * ROW_H + PAD)).abs() < 0.01);
    }

    #[test]
    fn no_more_rows_than_fit_are_shown() {
        assert_eq!(view(40).rows.len(), MAX);
        assert_eq!(view(0).row_at(W / 2.0, HEAD_H + 5.0), None);
    }

    #[test]
    fn the_arrow_keys_go_round_the_rows() {
        let mut v = view(3);
        v.step(true);
        assert_eq!(v.hover, Some(0));
        v.step(false);
        assert_eq!(v.hover, Some(2));
        v.step(true);
        assert_eq!(v.hover, Some(0));
        let mut v = view(3);
        v.step(false);
        assert_eq!(v.hover, Some(2));
        let mut none = view(0);
        none.step(true);
        assert_eq!(none.hover, None);
    }

    #[test]
    fn a_row_chosen_before_carries_a_tick() {
        let s = 1.0;
        let plain = view(3);
        let ticked = view(3).with_marks(&[false, true]);
        assert!(!ticked.marked(0) && ticked.marked(1) && !ticked.marked(2) && !plain.marked(1));
        let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((plain.height() + 2.0 * M) * s).round() as i32);
        let (mut a, mut b) = (vec![0u8; (lw * lh * 4) as usize], vec![0u8; (lw * lh * 4) as usize]);
        draw(&mut a, lw, lh, s, &plain, None);
        draw(&mut b, lw, lh, s, &ticked, None);
        // (the two differ only in the second row, at its right end)
        let row = |buf: &[u8], i: usize| {
            let (y0, y1) = (((M + HEAD_H + i as f32 * ROW_H) * s) as usize, ((M + HEAD_H + (i + 1) as f32 * ROW_H) * s) as usize);
            buf[y0 * lw as usize * 4..y1 * lw as usize * 4].to_vec()
        };
        assert!(row(&a, 0) == row(&b, 0) && row(&a, 2) == row(&b, 2));
        assert!(row(&a, 1) != row(&b, 1), "no tick was drawn");
    }

    #[test]
    fn the_list_is_drawn_whole() {
        for s in [1.0f32, 1.5, 2.0] {
            let mut v = View::new("Pin on", &["Office PC".to_string(), "A MacBook with a very long name indeed, longer than the list".to_string()]);
            v.hover = Some(1);
            let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((v.height() + 2.0 * M) * s).round() as i32);
            let mut buf = vec![0u8; (lw * lh * 4) as usize];
            draw(&mut buf, lw, lh, s, &v, None);
            let at = |x: f32, y: f32| buf[((((M + y) * s) as i32 * lw + ((M + x) * s) as i32) * 4 + 3) as usize];
            assert!(at(W / 2.0, HEAD_H + ROW_H / 2.0) > 150);
            assert!(at(W / 2.0, v.height() - 2.0) > 100);
            assert_eq!(buf[3], 0);
            // (nothing is drawn beyond the list's right edge, however long a name is)
            assert!(at(W + M - 2.0, HEAD_H + ROW_H * 1.5) < 60);
        }
    }
}

#[cfg(test)]
mod motion_tests {
    use super::*;
    use crate::ui::anim::{test_clock, test_reduced};

    fn frame(v: &View, s: f32) -> Vec<u8> {
        let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((v.height() + 2.0 * M) * s).round() as i32);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        draw(&mut buf, lw, lh, s, v, None);
        buf
    }

    fn still(v: &View, s: f32) -> Vec<u8> {
        let kept = MOTION.with(|m| m.borrow_mut().take());
        let out = frame(v, s);
        MOTION.with(|m| *m.borrow_mut() = kept);
        out
    }

    #[test]
    fn the_tile_glides_to_the_row_pointed_at_and_the_keys_move_it_at_once() {
        let s = 1.25;
        test_clock(Some(50_000_000));
        opened();
        let mut v = View::new("Pin on", &["Office PC".to_string(), "MacBook".to_string(), "Studio".to_string()]);
        v.hover = Some(0);
        frame(&v, s);
        test_clock(Some(50_000_000 + 200_000));
        assert!(frame(&v, s) == still(&v, s));
        // the pointer goes two rows down: the tile is on its way there
        v.hover = Some(2);
        assert!(frame(&v, s) != still(&v, s));
        assert!(animating());
        test_clock(Some(50_000_000 + 400_000));
        assert!(frame(&v, s) == still(&v, s), "there after 120 ms");
        // an arrow key: the tile is on the row at once
        v.step(false);
        assert_eq!(v.hover, Some(1));
        assert!(frame(&v, s) == still(&v, s), "the keyboard's place is never late");
        // held down: firmer; let go: back in 90 ms
        press(Some(1));
        assert!(frame(&v, s) != still(&v, s));
        release();
        test_clock(Some(50_000_000 + 600_000));
        assert!(frame(&v, s) == still(&v, s));
        // the pointer leaves: the tile fades out over 120 ms
        v.hover = None;
        assert!(frame(&v, s) != still(&v, s));
        test_clock(Some(50_000_000 + 800_000));
        assert!(frame(&v, s) == still(&v, s));
        // with less motion: at once
        test_reduced(Some(true));
        v.hover = Some(2);
        assert!(frame(&v, s) == still(&v, s));
        test_reduced(None);
        closed();
        test_clock(None);
    }
}
