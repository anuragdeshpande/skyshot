//! Small pictures of the toolbar and the two round menus, for the welcome's "How should the
//! menu look?". They are not drawings of their own: each is a real capture overlay
//! (`Overlay::preview`) over a made-up screen, drawn large by the program's own code and
//! brought down to the size of a tile, so a picture cannot fall behind what it shows. The
//! look chosen beside them (Glass or Halo, how the far side goes see-through, the favourite)
//! is the look they are drawn with.
//!
//! One of them at a time may move: the menu opens as it does after an area is chosen, then a
//! made-up pointer goes to a command. The rest are kept as finished pictures.

use crate::draw::*;
use crate::output::Shot;
use crate::ui::anim::{ease_in_out, reduced};
use crate::ui::overlay::{radial, Btn, Overlay, R};
use std::cell::RefCell;
use std::time::Instant;
use tiny_skia::{FillRule, FilterQuality, Paint, PathBuilder, Pattern, Pixmap, PixmapMut, SpreadMode, Stroke, Transform};

/// Each picture is drawn this many times larger than it shows and averaged down: the thin
/// lines and small icons of a menu at a quarter of its size stay even.
const OVER: i32 = 3;
/// The made-up screen in the overlay's units: how wide the toolbar's is (the toolbar is long,
/// and has to fit), and how tall the rings' is (the second ring's arc of tools reaches out).
const BAR_W: f32 = 716.0;
const RING_H: f32 = 364.0;
/// The motion, in seconds: the menu opens, the pointer waits, travels to its command, rests.
const WAIT: f32 = 0.62;
const TRAVEL: f32 = 0.5;
const REST: f32 = 0.25;
/// (a picture that for some reason never comes to rest is not played for ever)
const LONGEST: f32 = 4.0;

/// What a finished picture depends on.
#[derive(Clone, Copy, PartialEq)]
struct Key {
    w: i32,
    h: i32,
    theme: u8,
    look: radial::Look,
}

/// The picture that moves.
struct Live {
    which: u8,
    key: Key,
    ov: Overlay,
    frame: Vec<u8>,
    since: Instant,
    from: (i32, i32),
    to: (i32, i32),
}

/// What the welcome showed at its last drawing (see `sync`).
#[derive(Clone, Copy, PartialEq)]
struct Seen {
    hover: Option<u8>,
    chosen: u8,
    time: f32,
    look: radial::Look,
}

#[derive(Default)]
struct State {
    stills: [Option<(Key, Pixmap)>; 3],
    live: Option<Live>,
    /// The picture asked to move (it starts at its next drawing, which knows its size).
    want: Option<u8>,
    seen: Option<Seen>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    /// The pictures of the three presets in Settings > Presets (ui/settings.rs): the same
    /// pictures, each drawn with its preset's own look, kept apart from the welcome's (the
    /// two windows can be open together).
    static PRESETS: RefCell<State> = RefCell::new(State::default());
}

type Kept = &'static std::thread::LocalKey<RefCell<State>>;

/// A made-up screen of w x h pixels: a wallpaper and one window of an app with a list at its
/// side, a heading, a few lines and two pictures. Nothing of a real screen is ever in it.
pub(crate) fn desktop(w: i32, h: i32) -> Vec<u8> {
    let mut px = vec![255u8; (w * h * 4) as usize];
    // (the wallpaper: from a deep blue at the top left to a violet at the bottom right)
    let (a, b) = ([0x1d, 0x3f, 0x8f], [0x8a, 0x5c, 0xc8]);
    for y in 0..h {
        for x in 0..w {
            let t = x as f32 / w as f32 * 0.45 + y as f32 / h as f32 * 0.55;
            let c = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t) as u8;
            let i = ((y * w + x) * 4) as usize;
            px[i..i + 3].copy_from_slice(&[c(2), c(1), c(0)]);
        }
    }
    let Some(mut pm) = PixmapMut::from_bytes(&mut px, w as u32, h as u32) else { return px };
    let (fw, fh) = (w as f32, h as f32);
    // (everything in hundredths of the height, so the three pictures show the same screen)
    let u = fh / 100.0;
    let (x, y, ww, wh) = (fw * 0.08, 7.0 * u, fw * 0.84, 88.0 * u);
    fill_rrect(&mut pm, x, y + 1.5 * u, ww, wh, 3.0 * u, 0x000000, 60);
    fill_rrect(&mut pm, x, y, ww, wh, 3.0 * u, 0xf7f8fa, 255);
    // The title strip with its three dots, and the list at the side.
    fill_rrect(&mut pm, x, y, ww, 8.0 * u, 3.0 * u, 0xe6e9ee, 255);
    fill_rect(&mut pm, x, y + 5.0 * u, ww, 3.0 * u, 0xe6e9ee, 255);
    for (i, c) in [0xff5f57u32, 0xfebc2e, 0x28c840].into_iter().enumerate() {
        fill_circle(&mut pm, x + (4.5 + i as f32 * 3.6) * u, y + 4.0 * u, 1.2 * u, c, 255);
    }
    let side = ww * 0.2;
    fill_rect(&mut pm, x, y + 8.0 * u, side, wh - 11.0 * u, 0xeef0f4, 255);
    for i in 0..6 {
        let on = i == 1;
        fill_rrect(&mut pm, x + 3.0 * u, y + (13.0 + i as f32 * 7.0) * u, side - 6.0 * u, 4.4 * u, 1.4 * u, if on { 0x4a90ff } else { 0xd3d8e0 }, if on { 230 } else { 255 });
    }
    // The page: a heading, lines, two pictures and more lines.
    let (cx, cw) = (x + side + 5.0 * u, ww - side - 10.0 * u);
    fill_rrect(&mut pm, cx, y + 14.0 * u, cw * 0.46, 4.6 * u, 1.6 * u, 0x2a2e35, 255);
    for (i, k) in [0.92, 0.84, 0.6].into_iter().enumerate() {
        fill_rrect(&mut pm, cx, y + (24.0 + i as f32 * 4.6) * u, cw * k, 2.2 * u, 1.1 * u, 0xb9c0cb, 255);
    }
    let pw = (cw - 4.0 * u) / 2.0;
    fill_rrect(&mut pm, cx, y + 41.0 * u, pw, 24.0 * u, 2.0 * u, 0x7dacff, 255);
    fill_circle(&mut pm, cx + pw * 0.28, y + 50.0 * u, 4.5 * u, 0xffffff, 150);
    fill_rrect(&mut pm, cx + pw + 4.0 * u, y + 41.0 * u, pw, 24.0 * u, 2.0 * u, 0xf6809e, 255);
    fill_rrect(&mut pm, cx + pw + 8.0 * u, y + 54.0 * u, pw * 0.5, 6.0 * u, 1.6 * u, 0xffffff, 150);
    for (i, k) in [0.88, 0.7].into_iter().enumerate() {
        fill_rrect(&mut pm, cx, y + (71.0 + i as f32 * 4.6) * u, cw * k, 2.2 * u, 1.1 * u, 0xb9c0cb, 255);
    }
    px
}

/// The made-up screen of w x h pixels, kept by its size (the presets' three pictures are of one
/// size, or two a pixel apart: made anew for each it was a fifth of the time each took).
fn page(w: i32, h: i32) -> Vec<u8> {
    thread_local! {
        static PAGES: RefCell<Vec<((i32, i32), std::rc::Rc<Vec<u8>>)>> = const { RefCell::new(Vec::new()) };
    }
    PAGES.with(|p| {
        let mut p = p.borrow_mut();
        if let Some((_, px)) = p.iter().find(|(k, _)| *k == (w, h)) {
            return px.as_ref().clone();
        }
        let px = std::rc::Rc::new(desktop(w, h));
        if p.len() >= 3 {
            p.remove(0);
        }
        p.push(((w, h), px.clone()));
        px.as_ref().clone()
    })
}

/// The overlay of picture `which` (as `config.capture_menu`) for a tile of that size, and the
/// made-up pointer's way: from where the area was let go to the command it lights.
fn build(which: u8, key: Key, animate: bool) -> (Overlay, (i32, i32), (i32, i32)) {
    let (fw, fh) = (key.w * OVER, key.h * OVER);
    let scale = if which == 0 { fw as f32 / BAR_W } else { fh as f32 / RING_H };
    // (in the overlay's units from here on)
    let (uw, uh) = (fw as f32 / scale, fh as f32 / scale);
    // The area that was chosen, dragged out to its lower right corner: the pointer is there
    // when the toolbar comes, and the ring opens around it.
    let (l, t, r, b) = match which {
        0 => (uw / 2.0 - 150.0, 44.0, uw / 2.0 + 150.0, uh * 0.6),
        1 => (uw * 0.52 - 205.0, uh / 2.0 - 122.0, uw * 0.52, uh / 2.0),
        // (up and to the left, so that the arc of tools, which opens down and to the right
        // of "Mark up", has room)
        _ => (uw / 2.0 - 25.0 - 195.0, uh / 2.0 - 25.0 - 108.0, uw / 2.0 - 25.0, uh / 2.0 - 25.0),
    };
    let p = |v: f32| (v * scale).round() as i32;
    let sel = R { l: p(l), t: p(t), r: p(r), b: p(b) };
    let from = (sel.r, sel.b);
    let shot = Shot { x: 0, y: 0, w: fw, h: fh, px: page(fw, fh) };
    let ov = Overlay::preview(shot, scale, sel, from, which, key.look, animate);
    // (with the favourite under the pointer, the ring's is lit where the pointer is already)
    let to = match which {
        0 => ov.preview_spot(Btn::Copy),
        _ if key.look.fav => None,
        1 => ov.preview_spot(Btn::Copy),
        _ => ov.preview_spot(radial::MARKUP),
    };
    (ov, from, to.unwrap_or(from))
}

/// The overlay's frame, averaged down to the tile's size, with the made-up pointer on it.
fn shrink(frame: &[u8], key: Key, at: (i32, i32), s: f32) -> Option<Pixmap> {
    let (w, h) = (key.w, key.h);
    let mut pm = Pixmap::new(w as u32, h as u32)?;
    let fw = (w * OVER) as usize;
    let n = (OVER * OVER) as u32;
    for (i, d) in pm.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % w as usize, i / w as usize);
        let mut sum = [0u32; 3];
        for dy in 0..OVER as usize {
            let row = ((y * OVER as usize + dy) * fw + x * OVER as usize) * 4;
            for q in frame[row..row + OVER as usize * 4].chunks_exact(4) {
                sum[0] += q[0] as u32;
                sum[1] += q[1] as u32;
                sum[2] += q[2] as u32;
            }
        }
        d.copy_from_slice(&[((sum[0] + n / 2) / n) as u8, ((sum[1] + n / 2) / n) as u8, ((sum[2] + n / 2) / n) as u8, 255]);
    }
    // The pointer: an arrow with a dark outline, its tip where the overlay's mouse is.
    let (x, y, k) = (at.0 as f32 / OVER as f32, at.1 as f32 / OVER as f32, 0.8 * s);
    let mut pb = PathBuilder::new();
    pb.move_to(x, y);
    pb.line_to(x, y + 13.0 * k);
    pb.line_to(x + 3.6 * k, y + 9.6 * k);
    pb.line_to(x + 9.4 * k, y + 9.4 * k);
    pb.close();
    if let Some(p) = pb.finish() {
        let mut m = pm.as_mut();
        m.fill_path(&p, &paint(0xffffff, 255), FillRule::Winding, Transform::identity(), None);
        m.stroke_path(&p, &paint(0x000000, 210), &Stroke { width: 1.0, ..Default::default() }, Transform::identity(), None);
    }
    Some(pm)
}

fn whole(ov: &Overlay) -> R {
    R { l: 0, t: 0, r: ov.shot.w, b: ov.shot.h }
}

/// The finished picture: the menu open and the pointer on its command.
fn still(which: u8, key: Key, s: f32) -> Option<Pixmap> {
    let (mut ov, _, to) = build(which, key, false);
    ov.mouse_move(to.0, to.1);
    ov.refresh();
    let mut frame = vec![0u8; ov.shot.px.len()];
    ov.compose(&mut frame, whole(&ov));
    shrink(&frame, key, to, s)
}

/// The next frame of the picture that moves, and whether it has come to rest.
fn step(l: &mut Live, s: f32) -> (Option<Pixmap>, bool) {
    let t = crate::ui::anim::since(l.since).as_secs_f32();
    let k = ease_in_out((t - WAIT) / TRAVEL);
    let at = (l.from.0 + ((l.to.0 - l.from.0) as f32 * k).round() as i32, l.from.1 + ((l.to.1 - l.from.1) as f32 * k).round() as i32);
    if at != l.ov.mouse {
        l.ov.mouse_move(at.0, at.1);
    }
    l.ov.tick();
    let all = whole(&l.ov);
    l.ov.compose(&mut l.frame, all);
    let arrived = l.from == l.to || t >= WAIT + TRAVEL + REST;
    (shrink(&l.frame, l.key, at, s), (arrived && !l.ov.animating()) || t >= LONGEST)
}

/// Draws picture `which` (0 the toolbar, 1 one ring, 2 two rings) into the rectangle (whole
/// pixels) with rounded corners; `s` is the display scaling.
pub fn show(pm: &mut PixmapMut, which: u8, x: i32, y: i32, w: i32, h: i32, r: f32, s: f32) {
    // (the pictures show the menu at its own size, whatever size is chosen for it: they are
    // small pictures of a fixed size, and the welcome does not offer the size)
    show_in(&STATE, pm, which, radial::Look { size: 1.0, ..radial::look() }, x, y, w, h, r, s)
}

/// The picture of the preset whose menu is `which` (each preset has its own kind of menu),
/// drawn with the preset's own `look`, its size too.
pub fn show_preset(pm: &mut PixmapMut, which: u8, look: radial::Look, x: i32, y: i32, w: i32, h: i32, r: f32, s: f32) {
    show_in(&PRESETS, pm, which, look, x, y, w, h, r, s)
}

/// Settings tells which preset's tile the pointer is on, each time it draws them: the one it
/// came onto plays (its menu opens, the pointer goes to a command).
pub fn point_preset(hover: Option<u8>) {
    let before = PRESETS.with(|st| st.borrow_mut().seen.replace(Seen { hover, chosen: 0, time: 0.0, look: radial::Look::default() }));
    if let Some(h) = hover.filter(|h| before.map(|b| b.hover != Some(*h)).unwrap_or(true)) {
        if !reduced() {
            PRESETS.with(|st| st.borrow_mut().want = Some(h.min(2)));
        }
    }
}

/// Makes the picture of preset `which` (see `show_preset`) for a tile w x h when it is not
/// kept yet, so that the frame that first shows it need not: true when one was made. (Each
/// took 5 to 10 ms, and the first frame of the Presets tab made all three.)
pub fn warm_preset(which: u8, look: radial::Look, w: i32, h: i32, s: f32) -> bool {
    if w < 8 || h < 8 || which > 2 {
        return false;
    }
    let key = Key { w, h, theme: theme(), look };
    PRESETS.with(|st| {
        let Ok(mut st) = st.try_borrow_mut() else { return false };
        let i = which as usize;
        if st.stills[i].as_ref().map(|(k, _)| *k == key).unwrap_or(false) {
            return false;
        }
        st.stills[i] = still(which, key, s).map(|p| (key, p));
        true
    })
}

/// True while a preset's picture moves or is about to.
pub fn presets_moving() -> bool {
    PRESETS.with(|st| st.try_borrow().map(|st| st.live.is_some() || st.want.is_some()).unwrap_or(false))
}

/// Settings shows another tab: a picture that plays stops there (it moves only while its
/// tile is drawn, and would otherwise count as moving for ever, and the window give frames for
/// it). The pictures made are kept; one pointed at again plays again.
pub fn presets_rest() {
    PRESETS.with(|st| {
        if let Ok(mut st) = st.try_borrow_mut() {
            (st.live, st.want, st.seen) = (None, None, None);
        }
    });
}

/// Settings is gone: nothing of the presets' pictures is kept.
pub fn presets_leave() {
    PRESETS.with(|st| {
        if let Ok(mut st) = st.try_borrow_mut() {
            *st = State::default();
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn show_in(kept: Kept, pm: &mut PixmapMut, which: u8, look: radial::Look, x: i32, y: i32, w: i32, h: i32, r: f32, s: f32) {
    if w < 8 || h < 8 || which > 2 {
        return;
    }
    let key = Key { w, h, theme: theme(), look };
    kept.with(|st| {
        let mut st = st.borrow_mut();
        let i = which as usize;
        // (asked to move: it starts here, where its size is known; and one that moves starts
        // again when what it shows was changed under it)
        if st.live.as_ref().map(|l| l.which == which && l.key != key).unwrap_or(false) {
            st.live = None;
            st.want = Some(which);
        }
        if st.want == Some(which) {
            st.want = None;
            let (ov, from, to) = build(which, key, true);
            let frame = vec![0u8; ov.shot.px.len()];
            st.live = Some(Live { which, key, ov, frame, since: crate::ui::anim::now(), from, to });
        }
        let mut moving = None;
        if let Some(l) = st.live.as_mut().filter(|l| l.which == which) {
            let (pic, done) = step(l, s);
            moving = pic;
            if done {
                st.live = None;
            }
        }
        if moving.is_none() && st.stills[i].as_ref().map(|(k, _)| *k != key).unwrap_or(true) {
            st.stills[i] = still(which, key, s).map(|p| (key, p));
        }
        let Some(pic) = moving.as_ref().or(st.stills[i].as_ref().map(|(_, p)| p)) else { return };
        let mut p = Paint::default();
        p.anti_alias = true;
        p.shader = Pattern::new(pic.as_ref(), SpreadMode::Pad, FilterQuality::Nearest, 1.0, Transform::from_translate(x as f32, y as f32));
        if let Some(path) = rrect(x as f32, y as f32, w as f32, h as f32, r) {
            pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
    });
}

/// Asks picture `which` to play its motion (not with less motion asked for).
pub fn play(which: u8) {
    if !reduced() {
        STATE.with(|st| st.borrow_mut().want = Some(which.min(2)));
    }
}

/// True while a picture moves or is about to: the window gives frames meanwhile.
pub fn moving() -> bool {
    STATE.with(|st| st.try_borrow().map(|st| st.live.is_some() || st.want.is_some()).unwrap_or(false))
}

/// The welcome tells what it shows, each time it draws the step with the pictures: the tile
/// under the pointer, the choice, the step's time and the look. A picture plays when the step
/// comes up (the chosen one), when the pointer comes onto its tile, when it is chosen, and the
/// chosen one again when its look is changed. With `still` (less motion asked for, or a
/// render of the step as it ends) nothing plays.
pub fn sync(hover: Option<u8>, chosen: u8, time: f32, still: bool) {
    let now = Seen { hover, chosen, time, look: radial::Look { size: 1.0, ..radial::look() } };
    let before = STATE.with(|st| st.borrow_mut().seen.replace(now));
    if still || reduced() {
        STATE.with(|st| {
            let mut st = st.borrow_mut();
            st.live = None;
            st.want = None;
        });
        return;
    }
    match before {
        // (the step has just come up, or come up again: its clock began anew; with the pointer
        // on a tile already, that one)
        None => play(hover.unwrap_or(chosen)),
        Some(b) if time < b.time => play(hover.unwrap_or(chosen)),
        Some(b) if hover.is_some() && hover != b.hover => play(hover.unwrap_or(0)),
        Some(b) if chosen != b.chosen || now.look != b.look => play(chosen),
        _ => {}
    }
}

/// The welcome shows another step, or is gone: nothing is kept.
pub fn leave() {
    STATE.with(|st| {
        if let Ok(mut st) = st.try_borrow_mut() {
            *st = State::default();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(look: radial::Look) -> Key {
        Key { w: 143, h: 80, theme: 0, look }
    }

    /// How much two pictures differ: the share of their pixels that are not the same.
    fn differ(a: &Pixmap, b: &Pixmap) -> f32 {
        let n = a.data().chunks_exact(4).zip(b.data().chunks_exact(4)).filter(|(p, q)| p != q).count();
        n as f32 / (a.width() * a.height()) as f32
    }

    /// The made-up screen is whole and the same every time (the pictures are compared).
    #[test]
    fn the_made_up_screen_is_opaque_and_steady() {
        let a = desktop(300, 170);
        assert_eq!(a.len(), 300 * 170 * 4);
        assert!(a.chunks_exact(4).all(|p| p[3] == 255));
        assert_eq!(a, desktop(300, 170));
    }

    /// Each picture is the real thing: the toolbar's overlay has a toolbar and no ring, the
    /// others the ring of their kind, and the pointer ends on a command.
    #[test]
    fn each_picture_is_the_real_overlay() {
        let look = radial::Look::default();
        let (bar, from, to) = build(0, key(look), false);
        assert!(bar.ring.is_none() && bar.layout().is_some());
        let r = bar.layout().unwrap().rect;
        assert!(r.l >= 0 && r.r <= bar.shot.w && r.b <= bar.shot.h, "the toolbar is all in the picture: {r:?}");
        assert!(r.has(to.0, to.1) && from != to);
        let (one, _, to) = build(1, key(look), false);
        assert_eq!(one.ring.as_ref().map(|r| r.kind), Some(radial::Kind::One));
        assert!(one.on_ring(to.0, to.1));
        let (two, _, _) = build(2, key(look), false);
        assert_eq!(two.ring.as_ref().map(|r| r.kind), Some(radial::Kind::Two));
        // (the ring is where the area was let go, not moved in from the picture's edges)
        for o in [&one, &two] {
            let (r, s) = (o.ring.as_ref().unwrap(), o.sel.unwrap());
            assert_eq!((r.cx, r.cy), (s.r, s.b));
        }
    }

    /// With the favourite under the pointer, the ring's pointer stays where it is and Copy is
    /// lit there; without, it travels to its command.
    #[test]
    fn the_favourite_is_lit_under_the_pointer() {
        let fav = radial::Look { fav: true, ..radial::Look::default() };
        let (o, from, to) = build(1, key(fav), false);
        assert_eq!(from, to);
        let r = o.ring.as_ref().unwrap();
        assert_eq!(r.hover, r.acts.iter().position(|b| *b == Btn::Copy).map(radial::Slot::Act));
        let (o, from, to) = build(1, key(radial::Look::default()), false);
        assert!(from != to && o.ring.as_ref().unwrap().hover.is_none());
    }

    /// The three finished pictures are drawn in every theme, differ from each other, and
    /// follow the look: Halo is not Glass.
    #[test]
    fn the_pictures_differ_and_follow_the_look() {
        let before = theme();
        for t in 0..3u8 {
            set_theme(t);
            let k = Key { theme: t, ..key(radial::Look::default()) };
            let pics: Vec<Pixmap> = (0..3).map(|i| still(i, k, 1.0).expect("a picture")).collect();
            for p in &pics {
                assert_eq!((p.width(), p.height()), (143, 80));
                assert!(p.data().chunks_exact(4).all(|q| q[3] == 255));
            }
            assert!(differ(&pics[0], &pics[1]) > 0.05 && differ(&pics[1], &pics[2]) > 0.05 && differ(&pics[0], &pics[2]) > 0.05);
            let halo = Key { look: radial::Look { halo: true, ..radial::Look::default() }, ..k };
            for i in 0..3 {
                assert!(differ(&pics[i as usize], &still(i, halo, 1.0).unwrap()) > 0.002, "Halo shows in picture {i}, theme {t}");
            }
        }
        set_theme(before);
    }

    /// A picture that moves comes to rest as the finished one, and then no more frames are
    /// asked for.
    #[test]
    fn a_moving_picture_comes_to_rest() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for which in 0..3 {
            // (the theme is everyone's: what was drawn while another test changed it is drawn
            // again)
            for attempt in 0..8 {
                let th = crate::draw::theme();
                let k = key(radial::Look::default());
                // (nothing glides, and it began long ago: every part of its motion is over)
                let (ov, from, to) = build(which, k, false);
                let frame = vec![0u8; ov.shot.px.len()];
                let mut l = Live { which, key: k, ov, frame, since: Instant::now() - std::time::Duration::from_secs_f32(WAIT + TRAVEL + REST + 1.0), from, to };
                let (pic, done) = step(&mut l, 1.0);
                let finished = still(which, k, 1.0).unwrap();
                if crate::draw::theme() != th && attempt < 7 {
                    continue;
                }
                assert_eq!(l.ov.mouse, to);
                assert!(done, "picture {which} rests");
                assert!(differ(&pic.unwrap(), &finished) < 0.01, "picture {which} ends as its finished one");
                break;
            }
        }
    }

    /// The pointer waits where the area was let go, then is on its way, then has arrived.
    #[test]
    fn the_pointer_waits_travels_and_arrives() {
        let k = key(radial::Look::default());
        let (ov, from, to) = build(0, k, false);
        let frame = vec![0u8; ov.shot.px.len()];
        let mut l = Live { which: 0, key: k, ov, frame, since: Instant::now(), from, to };
        step(&mut l, 1.0);
        assert_eq!(l.ov.mouse, from);
        l.since = Instant::now() - std::time::Duration::from_secs_f32(WAIT + TRAVEL / 2.0);
        step(&mut l, 1.0);
        assert!(l.ov.mouse != from && l.ov.mouse != to);
        l.since = Instant::now() - std::time::Duration::from_secs_f32(WAIT + TRAVEL + 0.01);
        step(&mut l, 1.0);
        assert_eq!(l.ov.mouse, to);
    }

    /// What makes a picture play: the step coming up, the pointer coming onto a tile, a choice,
    /// a change of look. Never with the step drawn as at its end.
    #[test]
    fn a_picture_plays_when_it_is_pointed_at_or_chosen() {
        leave();
        let want = || STATE.with(|st| st.borrow().want);
        sync(None, 0, 0.0, false);
        assert_eq!(want(), Some(0), "the chosen one, as the step comes up");
        STATE.with(|st| st.borrow_mut().want = None);
        sync(None, 0, 0.1, false);
        assert_eq!(want(), None);
        sync(Some(2), 0, 0.2, false);
        assert_eq!(want(), Some(2), "the one the pointer came onto");
        STATE.with(|st| st.borrow_mut().want = None);
        sync(Some(2), 0, 0.3, false);
        assert_eq!(want(), None, "not again while the pointer stays");
        sync(Some(2), 1, 0.4, false);
        assert_eq!(want(), Some(1), "the one just chosen");
        assert!(moving());
        sync(Some(2), 1, 100.0, true);
        assert!(!moving(), "a still step plays nothing");
        leave();
        sync(None, 2, 100.0, true);
        assert_eq!(want(), None);
        leave();
    }
}
