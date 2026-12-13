//! A picture marked up again: one that was captured earlier (an entry of the clipboard
//! history) is laid over the screen and opens selected in the capture overlay, where every
//! tool works on it and Copy and Save give it back with the new marks.
//!
//! The picture lies in the middle of the screen the pointer is on, pixel for pixel whenever it
//! fits there. One larger than that screen is shown smaller; what is copied and saved is still
//! the whole picture, with the marks made as much larger as the picture was shown smaller
//! (`Overlay::picture`). The picture's frame is locked (`Overlay::frame_locked`): the selection
//! is the picture and stays the picture. It is not moved, by its label, a drag inside it or the
//! arrow keys; it has no handles and is not resized by its edges; and no new area is drawn
//! beside it or chosen from the menu. Everything else works as in any capture.
//!
//! What the screen is now has no part in it, so the commands that take the screen again
//! (Whole page, Delay capture, Record, GIF) are not offered (`Overlay::live_ok`).
//!
//! A picture with see-through pixels (a freeform area, a see-through backdrop, a window with its
//! shadow) keeps them: it is shown laid on white, and what goes out is made from its own pixels,
//! alpha and all, so that a picture marked up with nothing new is the picture it was.
//!
//! This is a part of the overlay (a child module: it reaches the overlay's own fields).

use super::*;
use crate::output::Image;

/// The picture being marked up: all of it, and where it lies in the overlay's picture.
pub struct Laid {
    /// As it came, its see-through pixels kept.
    pub full: Image,
    pub rect: R,
    /// It has see-through pixels.
    pub clear: bool,
    /// A see-through picture shown smaller: as it is shown, its alpha kept (the backdrop shown
    /// smaller is made of it). None for any other.
    pub seen: Option<Image>,
}

/// Whether a picture has see-through pixels.
pub fn see_through(img: &Image) -> bool {
    img.px.chunks_exact(4).any(|p| p[3] < 255)
}

/// A pixel with its colour multiplied by its alpha (as tiny-skia draws), and back.
#[inline]
fn premul(p: &[u8]) -> [u8; 4] {
    let a = p[3] as u32;
    [((p[0] as u32 * a + 127) / 255) as u8, ((p[1] as u32 * a + 127) / 255) as u8, ((p[2] as u32 * a + 127) / 255) as u8, p[3]]
}

#[inline]
fn unpremul(p: &[u8]) -> [u8; 4] {
    let a = p[3] as u32;
    if a == 0 {
        // (see-through pixels are white, as `output::cut_out` leaves them)
        return [255, 255, 255, 0];
    }
    let c = |v: u8| ((v as u32 * 255 + a / 2) / a).min(255) as u8;
    [c(p[0]), c(p[1]), c(p[2]), p[3]]
}

/// A see-through picture made smaller to w x h, its alpha kept (averaged as light is: a pixel
/// half see-through counts half).
fn smaller_clear(img: &Image, w: u32, h: u32) -> Image {
    let pre = Image { w: img.w, h: img.h, px: img.px.chunks_exact(4).flat_map(premul).collect() };
    let mut out = backdrop::smaller(&pre, w, h);
    for p in out.px.chunks_exact_mut(4) {
        let q = unpremul(p);
        p.copy_from_slice(&q);
    }
    out
}

/// Draws the marks `on` (in the picture's own pixels) on `img`. A see-through picture keeps
/// its alpha: the marks are drawn on it with its colours multiplied by their alpha, as tiny-skia
/// draws, and only the pixels they changed are taken back from that; every other pixel stays
/// as it was, byte for byte.
pub(super) fn draw_marks(img: &mut Image, on: &[Mark], clear: bool) {
    if on.is_empty() {
        return;
    }
    let (w, h) = (img.w, img.h);
    let draw = |px: &mut [u8]| {
        if let Some(mut pm) = tiny_skia::PixmapMut::from_bytes(px, w, h) {
            crate::draw::draw_spots(&mut pm, on, (0.0, 0.0, w as f32, h as f32), 0.0, 0.0, 1.0);
            for m in on {
                crate::draw::draw_mark_in(&mut pm, m, 0.0, 0.0, 1.0, None);
            }
        }
    };
    if !clear {
        draw(&mut img.px);
        return;
    }
    let mut px: Vec<u8> = img.px.chunks_exact(4).flat_map(premul).collect();
    draw(&mut px);
    for (o, n) in img.px.chunks_exact_mut(4).zip(px.chunks_exact(4)) {
        if premul(o) != [n[0], n[1], n[2], n[3]] {
            o.copy_from_slice(&unpremul(n));
        }
    }
}

/// Where a picture of w x h lies in `area` (the part of a screen that is free): in its middle,
/// at its own size when it fits, else as large as fits with its proportions kept.
pub fn place(w: u32, h: u32, area: R) -> R {
    let (aw, ah) = (area.w().max(1), area.h().max(1));
    let (w, h) = (w.max(1), h.max(1));
    let (pw, ph) = if w as i64 <= aw as i64 && h as i64 <= ah as i64 {
        (w as i32, h as i32)
    } else {
        // (as `output::shrink` sizes it: the picture shown is made by it)
        let k = (aw as f64 / w as f64).min(ah as f64 / h as f64);
        (((w as f64 * k).round() as i32).clamp(1, aw), ((h as f64 * k).round() as i32).clamp(1, ah))
    };
    let (l, t) = (area.l + (aw - pw) / 2, area.t + (ah - ph) / 2);
    R { l, t, r: l + pw, b: t + ph }
}

/// Lays the picture over the shot, in the middle of `area` (in the shot's coordinates; kept to
/// the shot), and says where it lies. A see-through picture (a freeform area) is shown on white
/// (the picture itself keeps its alpha: `Laid`).
pub fn lay(shot: &mut Shot, img: &Image, area: R) -> R {
    let whole = R { l: 0, t: 0, r: shot.w, b: shot.h };
    let area = R { l: area.l.max(0), t: area.t.max(0), r: area.r.min(shot.w), b: area.b.min(shot.h) };
    let area = if area.w() > 0 && area.h() > 0 { area } else { whole };
    let rect = place(img.w, img.h, area);
    let flat;
    let img = if see_through(img) {
        flat = crate::output::on_white(img);
        &flat
    } else {
        img
    };
    let small;
    let src = if rect.w() as u32 == img.w && rect.h() as u32 == img.h {
        img
    } else {
        small = crate::output::shrink(img, rect.w() as u32, rect.h() as u32);
        &small
    };
    let (sw, w) = (shot.w as usize, (rect.w() as usize).min(src.w as usize));
    for y in 0..(rect.h() as usize).min(src.h as usize) {
        let (d, s) = (((rect.t as usize + y) * sw + rect.l as usize) * 4, y * src.w as usize * 4);
        shot.px[d..d + w * 4].copy_from_slice(&src.px[s..s + w * 4]);
        for p in shot.px[d..d + w * 4].chunks_exact_mut(4) {
            p[3] = 255;
        }
    }
    rect
}

impl Overlay {
    /// An overlay over `shot` with the picture `img` laid on it, in the free part `area` of
    /// the screen the pointer is on: the picture is the selection, and the menu is open on it.
    pub fn with_picture(mut shot: Shot, img: Image, area: R, scale: f32, wins: Vec<R>, monitors: Vec<R>, color: u32, width: f32) -> Overlay {
        let rect = lay(&mut shot, &img, area);
        let clear = see_through(&img);
        let smaller = (rect.w() as u32, rect.h() as u32) != (img.w, img.h);
        let seen = (clear && smaller).then(|| smaller_clear(&img, rect.w() as u32, rect.h() as u32));
        let mut o = Overlay::bare(shot, scale, false, Some(rect), wins, monitors, color, width);
        // ("Copy text" or "Freeform area" asked for the next capture are not for this one)
        (o.text, o.free) = (false, false);
        o.laid = Some(Laid { full: img, rect, clear, seen });
        o.open_ring((rect.l + rect.r) / 2, (rect.t + rect.b) / 2);
        o
    }

    /// Whether the selection's frame is locked: a picture marked up again is the selection,
    /// and stays it (see the top of this file).
    pub fn frame_locked(&self) -> bool {
        self.laid.is_some()
    }

    /// Whether what takes the screen again can be asked for: not over a picture that is
    /// marked up again, where the screen as it is now has no part.
    pub fn live_ok(&self) -> bool {
        self.laid.is_none()
    }

    /// The picture being marked up, whole, when it was shown smaller and the selection is
    /// still all of it: (the picture, how much larger it is than shown, across and down).
    pub(super) fn laid_whole(&self) -> Option<(&Laid, f32, f32)> {
        let p = self.laid.as_ref()?;
        let whole = self.sel == Some(p.rect) && self.shape.is_none();
        let smaller = p.rect.w() as u32 != p.full.w || p.rect.h() as u32 != p.full.h;
        (whole && smaller).then(|| (p, p.full.w as f32 / p.rect.w() as f32, p.full.h as f32 / p.rect.h() as f32))
    }

    /// The picture being marked up, whole, when what goes out is made from its own pixels: it
    /// was shown smaller, or it has see-through pixels (the overlay's picture shows it on
    /// white); and the selection is still all of it. (the picture, how much larger it is than
    /// shown, across and down)
    fn laid_own(&self) -> Option<(&Laid, f32, f32)> {
        if let Some(w) = self.laid_whole() {
            return Some(w);
        }
        let p = self.laid.as_ref().filter(|p| p.clear)?;
        (self.sel == Some(p.rect) && self.shape.is_none()).then_some((p, 1.0, 1.0))
    }

    /// Whether the picture marked up again has see-through pixels, kept in what goes out.
    pub(super) fn laid_clear(&self) -> bool {
        self.laid_own().is_some_and(|(p, _, _)| p.clear)
    }

    /// The alpha of a see-through picture marked up again at its own size: its shape, for the
    /// backdrop's shadow around it.
    pub(super) fn laid_alpha(&self) -> Option<Vec<u8>> {
        let (p, _, _) = self.laid_own().filter(|(p, _, _)| p.clear && self.laid_whole().is_none())?;
        Some(p.full.px.chunks_exact(4).map(|q| q[3]).collect())
    }

    /// The size of what is copied when that is not the selection's: a picture marked up again
    /// that is shown smaller.
    pub(super) fn out_size(&self) -> Option<(i32, i32)> {
        self.laid_whole().map(|(p, _, _)| (p.full.w as i32, p.full.h as i32))
    }

    /// The whole of a picture marked up again, from its own pixels (`laid_own`), with the marks
    /// at its own size; None when the selection is an area of the overlay's picture as in any
    /// capture.
    pub(super) fn laid_picture(&self, marks: bool) -> Option<Image> {
        let (p, kx, ky) = self.laid_own()?;
        let mut img = p.full.clone();
        if marks && !self.marks.is_empty() {
            let on: Vec<Mark> = self.marks.iter().map(|m| m.scaled(p.rect.l as f32, p.rect.t as f32, kx, ky)).collect();
            draw_marks(&mut img, &on, p.clear);
        }
        Some(img)
    }

    /// A picture marked up again that is shown smaller, with its marks, as it is seen (the
    /// size it is shown at, its see-through pixels kept), and how much smaller than the
    /// picture that is: for the backdrop shown smaller, made at the size it is seen.
    pub(super) fn laid_seen(&self) -> Option<(Image, f32)> {
        let (p, kx, _) = self.laid_whole()?;
        let r = p.rect;
        let img = match &p.seen {
            Some(seen) => {
                let mut img = seen.clone();
                let on: Vec<Mark> = self.marks.iter().map(|m| m.scaled(r.l as f32, r.t as f32, 1.0, 1.0)).collect();
                draw_marks(&mut img, &on, true);
                img
            }
            // (what the screen shows of it, the marks as they are drawn there)
            None => crate::output::crop(&self.shot, r.l, r.t, r.r, r.b, &self.marks)?,
        };
        Some((img, 1.0 / kx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: R = R { l: 0, t: 0, r: 1600, b: 1000 };
    /// The free part of the screen: all of it but a taskbar.
    const AREA: R = R { l: 0, t: 0, r: 1600, b: 952 };

    fn shot() -> Shot {
        Shot { x: 0, y: 0, w: 1600, h: 1000, px: (0..1600 * 1000).flat_map(|i| [(i % 251) as u8, (i / 1600 % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() }
    }

    /// A picture with something different in every pixel (and unlike the screen's).
    fn pic(w: u32, h: u32) -> Image {
        Image { w, h, px: (0..w * h).flat_map(|i| [(i % 199) as u8, 255 - (i / w % 211) as u8, ((i * 3) % 233) as u8, 255]).collect() }
    }

    fn open(img: &Image) -> Overlay {
        Overlay::with_picture(shot(), img.clone(), AREA, 1.0, Vec::new(), vec![SCREEN], COLORS[0], 5.0)
    }

    #[test]
    fn a_picture_that_fits_lies_in_the_middle_pixel_for_pixel() {
        for (w, h) in [(640, 400), (1, 1), (1600, 952), (333, 951)] {
            let r = place(w, h, AREA);
            assert_eq!((r.w() as u32, r.h() as u32), (w, h), "{w} x {h} was scaled");
            assert!(((r.l - AREA.l) - (AREA.r - r.r)).abs() <= 1 && ((r.t - AREA.t) - (AREA.b - r.b)).abs() <= 1, "{w} x {h} is not in the middle: {r:?}");
        }
        // (on the screen the pointer is on, wherever that screen lies)
        let second = R { l: 1600, t: -200, r: 3520, b: 880 };
        let r = place(800, 600, second);
        assert_eq!((r.l, r.t, r.w(), r.h()), (1600 + 560, -200 + 240, 800, 600));
    }

    #[test]
    fn the_picture_is_the_selection_and_the_screen_shows_it_as_it_is() {
        let img = pic(640, 400);
        let o = open(&img);
        let rect = place(640, 400, AREA);
        assert_eq!(o.sel, Some(rect));
        assert_eq!(o.laid.as_ref().map(|p| p.rect), Some(rect));
        // (every pixel of it, and the screen around it untouched)
        let was = shot();
        for (x, y) in [(rect.l, rect.t), (rect.r - 1, rect.b - 1), (rect.l + 311, rect.t + 207)] {
            let (i, j) = (((y * 1600 + x) * 4) as usize, (((y - rect.t) * 640 + x - rect.l) * 4) as usize);
            assert_eq!(o.shot.px[i..i + 4], img.px[j..j + 4]);
        }
        for (x, y) in [(rect.l - 1, rect.t), (rect.r, rect.b - 1), (0, 0), (1599, 999)] {
            let i = ((y * 1600 + x) * 4) as usize;
            assert_eq!(o.shot.px[i..i + 4], was.px[i..i + 4]);
        }
        // (with nothing drawn, what is copied is the picture itself)
        let out = o.picture(true).expect("a picture");
        assert_eq!((out.w, out.h), (640, 400));
        assert!(out.px == img.px);
    }

    #[test]
    fn the_menu_opens_on_the_picture_as_the_user_chose_it() {
        let img = pic(640, 400);
        let o = open(&img);
        // (the toolbar or the ring, by the setting: one of the two is there to be used)
        if o.ring_mode() {
            assert!(o.ring.is_some(), "the ring did not open on the picture");
        } else {
            assert!(o.layout().is_some(), "no toolbar on the picture");
        }
    }

    #[test]
    fn copy_gives_the_picture_with_the_new_marks() {
        let img = pic(640, 400);
        let mut o = open(&img);
        let r = o.sel.unwrap();
        o.marks.push(Mark::Rect { l: (r.l + 100) as f32, t: (r.t + 80) as f32, r: (r.l + 300) as f32, b: (r.t + 200) as f32, color: 0xff0000, width: 6.0 });
        let out = o.picture(true).expect("a picture");
        assert_eq!((out.w, out.h), (640, 400));
        let at = |x: usize, y: usize| &out.px[(y * 640 + x) * 4..(y * 640 + x) * 4 + 3];
        // (the mark where it was drawn, the picture everywhere else)
        assert_eq!(at(200, 80), [0, 0, 255], "no mark in what is copied");
        assert_eq!(at(100, 140), [0, 0, 255]);
        for (x, y) in [(10, 10), (200, 140), (500, 300), (639, 399)] {
            assert_eq!(at(x, y), &img.px[(y * 640 + x) * 4..(y * 640 + x) * 4 + 3], "the picture changed at {x}, {y}");
        }
        // (and without the marks, the picture as it came)
        assert!(o.picture(false).unwrap().px == img.px);
    }

    #[test]
    fn a_picture_larger_than_the_screen_is_shown_smaller_and_copied_whole() {
        let img = pic(3200, 1904);
        let mut o = open(&img);
        let r = o.sel.unwrap();
        // (shown as large as fits, its proportions kept, in the middle)
        assert_eq!((r.w(), r.h()), (1600, 952));
        assert_eq!((r.l, r.t), (0, 0));
        // (a mark drawn on what is shown...)
        o.marks.push(Mark::Rect { l: (r.l + 100) as f32, t: (r.t + 80) as f32, r: (r.l + 300) as f32, b: (r.t + 200) as f32, color: 0xff0000, width: 6.0 });
        let out = o.picture(true).expect("a picture");
        // (...is on the whole picture, twice as far in and twice as thick)
        assert_eq!((out.w, out.h), (3200, 1904));
        let at = |x: usize, y: usize| &out.px[(y * 3200 + x) * 4..(y * 3200 + x) * 4 + 3];
        assert_eq!(at(400, 160), [0, 0, 255]);
        assert_eq!(at(200, 280), [0, 0, 255]);
        // (twice as thick as it was drawn: 7.2 pixels where it showed as 3.6)
        assert_eq!(at(400, 162), [0, 0, 255]);
        assert_eq!(at(400, 157), [0, 0, 255]);
        assert_ne!(at(400, 165), [0, 0, 255]);
        let shown = crate::output::crop(&o.shot, r.l, r.t, r.r, r.b, &o.marks).unwrap();
        assert_eq!(shown.px[(80 * 1600 + 200) * 4..(80 * 1600 + 200) * 4 + 3], [0, 0, 255]);
        assert_ne!(shown.px[(83 * 1600 + 200) * 4..(83 * 1600 + 200) * 4 + 3], [0, 0, 255]);
        for (x, y) in [(20, 20), (400, 280), (3199, 1903)] {
            assert_eq!(at(x, y), &img.px[(y * 3200 + x) * 4..(y * 3200 + x) * 4 + 3], "the picture changed at {x}, {y}");
        }
        assert!(o.picture(false).unwrap().px == img.px, "the picture lost quality");
        // (the size shown is the size copied)
        assert_eq!(o.out_size(), Some((3200, 1904)));
        assert_eq!(open(&pic(640, 400)).out_size(), None);
        // (a tall one: as high as the free part of the screen)
        let tall = open(&pic(500, 4000));
        let r = tall.sel.unwrap();
        assert_eq!((r.w(), r.h()), (119, 952));
        assert_eq!(tall.picture(true).map(|i| (i.w, i.h)), Some((500, 4000)));
    }

    /// The frame of a picture marked up again is locked: nothing the hand does moves it,
    /// resizes it or replaces it, on the toolbar and on both rings; the drawing tools and the
    /// commands work as ever.
    #[test]
    fn the_frame_of_a_picture_is_locked() {
        let img = pic(640, 400);
        for kind in [None, Some(radial::Kind::One), Some(radial::Kind::Two)] {
            let mut o = open(&img);
            o.ring_kind = kind;
            o.ring = None;
            let rect = o.sel.unwrap();
            let (mx, my) = ((rect.l + rect.r) / 2, (rect.t + rect.b) / 2);
            let drag = |o: &mut Overlay, a: (i32, i32), z: (i32, i32)| {
                o.mouse_move(a.0, a.1);
                o.lbutton_down(a.0, a.1);
                o.mouse_move((a.0 + z.0) / 2, (a.1 + z.1) / 2);
                o.mouse_move(z.0, z.1);
                o.lbutton_up(z.0, z.1)
            };
            // a drag inside it, with no tool
            drag(&mut o, (mx, my), (mx + 90, my + 60));
            assert_eq!(o.sel, Some(rect), "{kind:?}: moved by a drag inside");
            // its label
            let l = o.label_rect(rect).0;
            drag(&mut o, ((l.l + l.r) / 2, (l.t + l.b) / 2), (l.l + 120, l.t + 80));
            assert_eq!(o.sel, Some(rect), "{kind:?}: moved by its label");
            // every edge and corner: no resize, and no resize cursor
            for (x, y) in [(rect.l, rect.t), (mx, rect.t), (rect.r, rect.t), (rect.l, my), (rect.r, my), (rect.l, rect.b), (mx, rect.b), (rect.r, rect.b)] {
                o.mouse_move(x, y);
                assert!(!matches!(o.cursor(), Cursor::SizeNS | Cursor::SizeWE | Cursor::SizeNWSE | Cursor::SizeNESW | Cursor::Move), "{kind:?}: {:?} at the frame", o.cursor());
                drag(&mut o, (x, y), (x + 40, y + 30));
                assert_eq!(o.sel, Some(rect), "{kind:?}: resized at {x}, {y}");
            }
            // no new area beside it, no quick one with Ctrl, none from the menu or the keys
            drag(&mut o, (20, 20), (200, 120));
            assert_eq!(o.sel, Some(rect), "{kind:?}: a new area was drawn");
            o.cmd = true;
            drag(&mut o, (30, 700), (300, 900));
            o.cmd = false;
            assert_eq!(o.sel, Some(rect));
            assert!(!o.menu_enabled(Mi::Full));
            o.menu_pick(Mi::Full);
            o.key_down(Key::Letter(b'A'), true, false);
            for k in [Key::Left, Key::Right, Key::Up, Key::Down] {
                o.key_down(k, false, false);
                o.key_down(k, false, true);
            }
            assert_eq!(o.sel, Some(rect), "{kind:?}: the keys or the menu changed it");
            o.mouse_move(mx, my);
            assert_eq!(o.cursor(), Cursor::Arrow, "{kind:?}: nothing to move inside");
            // "Clear" takes the marks and leaves the picture
            o.marks.push(Mark::Rect { l: (rect.l + 10) as f32, t: (rect.t + 10) as f32, r: (rect.l + 90) as f32, b: (rect.t + 70) as f32, color: 0xff0000, width: 4.0 });
            o.menu_pick(Mi::Clear);
            assert!(o.sel == Some(rect) && o.marks.is_empty());
            // the tools draw as ever, and what is copied is the picture with the mark
            o.ring = None;
            o.tool = Tool::Shape;
            drag(&mut o, (rect.l + 40, rect.t + 40), (rect.l + 200, rect.t + 160));
            assert_eq!(o.marks.len(), 1, "{kind:?}: the rectangle was not drawn");
            assert_eq!(o.sel, Some(rect));
            let out = o.picture(true).unwrap();
            assert_eq!((out.w, out.h), (640, 400));
            assert!(out.px != img.px);
        }
        // (an ordinary capture is moved and resized as ever)
        let mut o = Overlay::new(shot(), 1.0, false, Some(R { l: 200, t: 150, r: 1200, b: 650 }), Vec::new(), vec![SCREEN], COLORS[0], 5.0);
        o.ring_kind = None;
        o.ring = None;
        assert!(!o.frame_locked());
        o.mouse_move(700, 400);
        assert_eq!(o.cursor(), Cursor::Move);
        o.lbutton_down(700, 400);
        o.mouse_move(720, 410);
        o.mouse_move(740, 420);
        o.lbutton_up(740, 420);
        assert_eq!(o.sel, Some(R { l: 240, t: 170, r: 1240, b: 670 }));
    }

    /// What is copied from a picture marked up again is the picture alone, from its own full
    /// pixels, whatever the keys and the mouse did on the way: over a background unlike it in
    /// every pixel, not one pixel of the background is in it, it has its full size, and a mark
    /// is on it as much larger as the picture was shown smaller. A selected mark still moves
    /// with the arrow keys.
    #[test]
    fn a_picture_is_exported_from_its_own_pixels_and_never_the_background() {
        // (the background: one colour no pixel of the picture has; the picture: larger than
        // the screen, so that it is shown smaller)
        let bg = [255u8, 0, 255, 255];
        let screen = Shot { x: 0, y: 0, w: 1600, h: 1000, px: bg.repeat(1600 * 1000) };
        let img = Image { w: 2400, h: 1500, px: (0..2400u32 * 1500).flat_map(|i| [(i % 199) as u8, 40 + (i / 2400 % 180) as u8, ((i * 3) % 200) as u8, 255]).collect() };
        let mut o = Overlay::with_picture(screen, img.clone(), AREA, 1.0, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
        o.ring_kind = None;
        o.ring = None;
        let rect = o.sel.unwrap();
        assert!(rect.w() < 2400);
        // everything that used to move, resize or replace the frame
        for k in [Key::Down, Key::Right, Key::Up, Key::Left] {
            o.key_down(k, false, false);
            o.key_down(k, false, true);
        }
        o.key_down(Key::Letter(b'A'), true, false);
        for (a, z) in [((rect.l + 200, rect.t + 200), (rect.l + 330, rect.t + 290)), ((rect.l, rect.t), (rect.l + 60, rect.t + 50)), ((rect.r, rect.b - 1), (rect.r - 80, rect.b - 90)), ((5, 5), (300, 200))] {
            o.mouse_move(a.0, a.1);
            o.lbutton_down(a.0, a.1);
            o.mouse_move((a.0 + z.0) / 2, (a.1 + z.1) / 2);
            o.mouse_move(z.0, z.1);
            o.lbutton_up(z.0, z.1);
        }
        assert_eq!(o.sel, Some(rect));
        o.ring = None;
        let out = o.picture(true).expect("a picture");
        assert_eq!((out.w, out.h), (2400, 1500));
        assert!(out.px == img.px, "not the picture's own pixels");
        assert_eq!(out.px.chunks_exact(4).filter(|p| p[0] == 255 && p[1] == 0 && p[2] == 255).count(), 0, "pixels of the background");
        // a mark: on the whole picture, as much larger as it was shown smaller
        let k = 2400.0 / rect.w() as f32;
        o.marks.push(Mark::Rect { l: rect.l as f32 + 100.0, t: rect.t as f32 + 80.0, r: rect.l as f32 + 300.0, b: rect.t as f32 + 200.0, color: 0x00ff00, width: 6.0 });
        // (selected, the arrow keys move it, and not the frame)
        o.selected = Some(0);
        o.key_down(Key::Right, false, false);
        assert_eq!(o.sel, Some(rect));
        assert!(matches!(o.marks[0], Mark::Rect { l, .. } if l == rect.l as f32 + 101.0), "the selected mark moves with the arrow keys");
        o.key_down(Key::Left, false, false);
        let out = o.picture(true).expect("a picture");
        assert_eq!((out.w, out.h), (2400, 1500));
        assert_eq!(out.px.chunks_exact(4).filter(|p| p[0] == 255 && p[1] == 0 && p[2] == 255).count(), 0);
        let at = |x: f32, y: f32| {
            let i = ((y.round() as usize) * 2400 + x.round() as usize) * 4;
            [out.px[i], out.px[i + 1], out.px[i + 2]]
        };
        assert_eq!(at(200.0 * k, 80.0 * k), [0, 255, 0], "the mark's top edge, scaled");
        assert_eq!(at(100.0 * k, 140.0 * k), [0, 255, 0], "its left edge");
        assert_ne!(at(200.0 * k, 140.0 * k), [0, 255, 0], "its inside is the picture");
        // (its line is as much thicker: 3.6 pixels shown for a width of 6, 3.6 * k in the picture)
        assert_eq!(at(200.0 * k, 80.0 * k + 1.8 * k - 1.5), [0, 255, 0]);
        assert_ne!(at(200.0 * k, 80.0 * k + 1.8 * k + 2.5), [0, 255, 0]);
    }

    /// The picture drawn for the overlay has no handles on a locked frame.
    #[test]
    fn a_locked_frame_shows_no_handles() {
        let mut o = open(&pic(640, 400));
        o.ring_kind = None;
        o.ring = None;
        let rect = o.sel.unwrap();
        let mut frame = vec![0u8; o.shot.px.len()];
        o.compose(&mut frame, o.bounds());
        // (a handle is a white dot on the corner: the corner's pixel is the frame's blue or
        // the picture, never white)
        let at = |x: i32, y: i32| {
            let i = ((y * 1600 + x) * 4) as usize;
            [frame[i], frame[i + 1], frame[i + 2]]
        };
        for (x, y) in [(rect.l, rect.t), (rect.r, rect.b), ((rect.l + rect.r) / 2, rect.t), (rect.l, (rect.t + rect.b) / 2)] {
            assert!(at(x - 1, y - 1).iter().any(|v| *v < 200), "a handle at {x}, {y}");
        }
        let mut plain = Overlay::new(shot(), 1.0, false, Some(rect), Vec::new(), vec![SCREEN], COLORS[0], 5.0);
        plain.ring_kind = None;
        plain.ring = None;
        plain.compose(&mut frame, plain.bounds());
        let i = (((rect.t - 1) * 1600 + rect.l - 1) * 4) as usize;
        assert!(frame[i..i + 3].iter().all(|v| *v > 200), "(an ordinary frame has them)");
    }

    #[test]
    fn what_takes_the_screen_again_is_not_offered_over_a_picture() {
        let mut o = open(&pic(640, 400));
        let live = [Btn::Scroll, Btn::Delay, Btn::Record, Btn::Gif];
        assert!(o.groups_all().iter().flatten().all(|b| !live.contains(b)), "the toolbar offers a live command");
        for kind in [radial::Kind::One, radial::Kind::Two] {
            assert!(o.ring_acts(kind).iter().all(|b| !live.contains(b)), "the ring offers a live command");
            assert!(o.ring_acts(kind).contains(&Btn::Copy) && o.ring_acts(kind).contains(&Btn::Save));
        }
        for m in [Mi::Scroll, Mi::Record, Mi::Gif] {
            assert!(!o.menu_enabled(m));
        }
        for c in [b'R', b'L', b'G', b'D'] {
            assert!(o.key_down(Key::Letter(c), true, false) == Action::None, "Ctrl+{} did something", c as char);
        }
        // (an ordinary capture offers them as ever)
        let plain = Overlay::new(shot(), 1.0, false, Some(R { l: 200, t: 150, r: 1200, b: 650 }), Vec::new(), vec![SCREEN], COLORS[0], 5.0);
        assert!(plain.groups_all().iter().flatten().any(|b| *b == Btn::Record));
        assert!(plain.menu_enabled(Mi::Record));
    }

    /// A see-through picture (a freeform area, a see-through backdrop) with a soft edge: an
    /// orange middle, a margin that is see-through but for a soft shadow.
    fn clear_pic(w: u32, h: u32) -> Image {
        let m = 24;
        let px = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                let d = x.min(y).min(w - 1 - x).min(h - 1 - y);
                if d >= m {
                    [40, 140, 250, 255]
                } else if d >= m - 6 {
                    [0, 0, 0, (d - (m - 6)) as u8 * 30 + 20]
                } else {
                    [255, 255, 255, 0]
                }
            })
            .collect();
        Image { w, h, px }
    }

    /// Mark up keeps a picture's see-through pixels: with nothing new drawn, what goes out is
    /// the picture as it came, byte for byte, at its own size and shown smaller; it is shown on
    /// white; a mark drawn over the see-through part is solid there, and nothing else changes.
    #[test]
    fn a_see_through_picture_keeps_its_alpha() {
        let img = clear_pic(448, 318);
        // (as it comes back from a PNG, the way the card and the history give it)
        let (img, clear) = crate::output::decode_png_clear(&crate::output::encode_png_clear(&img).unwrap()).unwrap();
        assert!(clear);
        for big in [false, true] {
            let img = if big { clear_pic(3200, 1904) } else { img.clone() };
            let mut o = open(&img);
            let r = o.sel.unwrap();
            assert_eq!(big, (r.w() as u32, r.h() as u32) != (img.w, img.h));
            assert!(o.clear(), "it is not copied with its alpha");
            let out = o.picture(true).unwrap();
            assert!((out.w, out.h) == (img.w, img.h) && out.px == img.px, "big {big}: the picture changed");
            assert_eq!(out.px[3], 0, "its corner is see-through");
            // (shown on white)
            let i = ((r.t * 1600 + r.l) * 4) as usize;
            assert_eq!(o.shot.px[i..i + 4], [255, 255, 255, 255]);
            // (a mark across the corner: solid where drawn, the rest as it was)
            o.marks.push(Mark::Rect { l: (r.l + 2) as f32, t: (r.t + 2) as f32, r: (r.l + 120) as f32, b: (r.t + 90) as f32, color: 0x00ff00, width: 6.0 });
            let out = o.picture(true).unwrap();
            let k = img.w as f32 / r.w() as f32;
            let at = |x: f32, y: f32| {
                let j = ((y.round() as u32 * img.w + x.round() as u32) * 4) as usize;
                (out.px[j..j + 4].to_vec(), img.px[j..j + 4].to_vec())
            };
            let (mark, _) = at(60.0 * k, 2.0 * k);
            assert_eq!(mark, [0, 255, 0, 255], "big {big}");
            for (x, y) in [(img.w as f32 - 2.0, img.h as f32 - 2.0), (img.w as f32 / 2.0, img.h as f32 / 2.0), (5.0, img.h as f32 - 5.0)] {
                let (now, was) = at(x, y);
                assert_eq!(now, was, "big {big}: ({x}, {y}) changed");
            }
            // (on a backdrop, its see-through margin shows the ground, not white)
            o.marks.clear();
            o.backdrop = Some(backdrop::Choice { kind: 0, pad: 1 });
            assert!(!o.clear());
            let out = o.picture(true).unwrap();
            let p = (out.w - img.w) / 2;
            let j = (((p + img.h / 2) * out.w + p + 2) * 4) as usize;
            assert!(out.px[j..j + 3] != [255, 255, 255] && out.px[j + 3] == 255, "big {big}: {:?}", &out.px[j..j + 4]);
            o.backdrop = Some(backdrop::Choice { kind: backdrop::CLEAR, pad: 1 });
            let out = o.picture(true).unwrap();
            assert!(o.clear() && out.px[(((p + 2) * out.w + p + 2) * 4 + 3) as usize] < 255);
        }
        // (an opaque picture is as it always was: not see-through, from the screen it lies on)
        let o = open(&pic(640, 400));
        assert!(!o.clear() && o.laid.as_ref().is_some_and(|p| !p.clear && p.seen.is_none()));
    }

    #[test]
    fn marks_grow_with_the_picture() {
        let a = Mark::Arrow(Arrow::new(110.0, 120.0, 210.0, 220.0, 0xff0000, 5.0)).scaled(100.0, 100.0, 2.0, 2.0);
        assert!(a == Mark::Arrow(Arrow::new(20.0, 40.0, 220.0, 240.0, 0xff0000, 10.0)));
        let t = Mark::Text { x: 150.0, y: 130.0, text: "a".into(), color: 1, px: 18.0 }.scaled(100.0, 100.0, 3.0, 3.0);
        assert!(t == Mark::Text { x: 150.0, y: 90.0, text: "a".into(), color: 1, px: 54.0 });
        let b = Mark::Blur { l: 100.0, t: 100.0, r: 200.0, b: 150.0, k: 1.0 }.scaled(100.0, 100.0, 2.0, 2.0);
        assert!(b == Mark::Blur { l: 0.0, t: 0.0, r: 200.0, b: 100.0, k: 2.0 });
        // (a pen's line comes out as much thicker as the picture is larger)
        for marker in [false, true] {
            let Mark::Pen { width, .. } = (Mark::Pen { pts: vec![(0.0, 0.0), (9.0, 9.0)], color: 1, width: 5.0, marker }).scaled(0.0, 0.0, 2.0, 2.0) else { panic!() };
            assert!((crate::draw::pen_width(width, marker) - 2.0 * crate::draw::pen_width(5.0, marker)).abs() < 0.01);
        }
    }
}
