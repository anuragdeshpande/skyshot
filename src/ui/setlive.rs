//! The live preview of Settings > Appearance: a glass panel beside the Settings window that
//! shows the real menu, the toolbar or a ring, drawn by the capture overlay's own code
//! (`Overlay::preview`) at the size and in the theme chosen, over a made-up page with a made-up
//! selection. Every option that is changed shows there at once. Pointing at an option plays
//! what it does (`Play`): the menu opening, the pointer going round it so that the far side
//! fades, the countdown counting 3, 2, 1 and bursting back, the favourite lit, the bands of
//! graduated sizes. The pointer can try the menu in the panel: what it points at lights and
//! opens as in a capture. Nothing there is ever run: a click does nothing, nothing is
//! captured, and nothing is written to the settings.
//!
//! The menu fills the picture: it is shown at its real size where the panel has room for it,
//! and no smaller than it must be to fit (`zoom_of`: the toolbar is long). The size chosen
//! still shows, as the menu growing and shrinking on its page. Where the picture would be very
//! small it is drawn at twice the size and averaged down. Every pixel of the picture is solid:
//! nothing of the screen behind the panel's window shows through it.
//!
//! Each system shows the panel in a window of its own (src/win/settings.rs): it slides out
//! from the Settings window's edge while the Appearance tab is open (`shown`), is drawn again
//! only while something in it moves (`animating`), and tells where the pointer is (`pointer`).
//! With less motion asked for nothing slides and nothing plays: the pictures are stills.
//!
//! The made-up screen is as high as the panel ever gets, and the panel shows the middle of it:
//! while the Settings window's height glides (options opening and shutting) the picture is cut
//! anew and not built anew, and the panel's glass is filled once and kept (`glass`).

use crate::draw::*;
use crate::glass;
use crate::output::Shot;
use crate::text::{self, Font};
use crate::ui::anim::{self, ease_in_out, ease_out, Glide};
use crate::ui::overlay::count::{Step, Style};
use crate::ui::overlay::{radial, Btn, Overlay, R};
use crate::ui::settings::{Opt, M};
use std::cell::RefCell;
use std::time::Instant;
use tiny_skia::{FillRule, PathBuilder, Pixmap, PixmapMut, Stroke, Transform};

/// Whether this system's Settings window shows the panel: it must make the second window
/// beside its own, slide it (`shown`), draw it for every frame while `animating()` says so,
/// and pass the pointer on (`pointer`). Where it does not yet, there is no live preview.
pub const LIVE_HERE: bool = cfg!(any(windows, target_os = "macos"));

// Design units (multiplied by the display scaling).
/// How wide the panel is at most and at least, and how far it stands from the Settings window.
/// (At most a little wider than the Settings window itself: on a screen 1920 units wide the
/// room beside the window in the middle of it is about 600, on a larger one all of this.)
pub const WIDE: f32 = 720.0;
pub const NARROW: f32 = 300.0;
pub const GAP: f32 = 8.0;
/// Its head, with its title and what it is for; the room round the picture.
const HEAD: f32 = 48.0;
const PAD: f32 = 8.0;
pub const TITLE: &str = "Live preview";
pub const HINT: &str = "Point at an option, or try the menu here";
/// How long the panel takes to slide out or back (s).
const SLIDE: f32 = 0.26;

/// How much room each kind of menu needs at its own size (100 %), in the overlay's units: the
/// toolbar's length, a ring's reach to either side with what opens on it. And the room round
/// that, whatever the size.
const REACH: [f32; 3] = [724.0, 380.0, 456.0];
const ROUND: [f32; 3] = [32.0, 48.0, 48.0];
/// The largest size a menu is set to (`settings::MENU_SIZE_MAX`).
const MOST: f32 = 1.5;
/// Under this scale the picture is drawn at twice the size and averaged down, while that is
/// no more than this many pixels.
const FINE: f32 = 0.75;
const FINE_MOST: i64 = 2_000_000;

/// How much smaller than it is the menu of `spec` is shown in a picture `uw` units wide of
/// which `uh` units of height always show: 1 (its real size) where that fits, never larger.
/// The room it is given lies half-way between what it needs at its size and what it needs at
/// the largest: so it fits at every size, fills the picture at the usual ones, and a larger
/// size still shows larger (a measure that followed the size alone would show every size
/// alike; one for the largest size alone left the menu small in a lot of page).
fn zoom_of(spec: &Spec, uw: f32, uh: f32) -> f32 {
    let k = spec.menu.min(2) as usize;
    let need = REACH[k] * (spec.look.size.clamp(0.5, MOST) + MOST) / 2.0 + ROUND[k];
    // (the toolbar is long and low: only its length counts)
    let high = if k == 0 { f32::MAX } else { uh / need };
    (uw / need).min(high).min(1.0)
}

/// Whether the menu of `spec`, shown `zoom` of its size, is all in a picture `uw` units wide
/// of which `uh` units of height show.
fn fits(spec: &Spec, zoom: f32, uw: f32, uh: f32) -> bool {
    let k = spec.menu.min(2) as usize;
    let need = (REACH[k] * spec.look.size.clamp(0.5, MOST) + ROUND[k]) * zoom;
    need <= uw + 0.01 && (k == 0 || need <= uh + 0.01)
}

/// How wide the panel is with `room` units free beside the Settings window (None: no room).
pub fn width(room: f32) -> Option<f32> {
    let w = (room - GAP - 4.0).min(WIDE);
    (w >= NARROW).then_some(w.floor())
}

/// The size of the panel's window in pixels, for a panel `w` units wide beside a Settings
/// window `h` units high at most: the gap to the Settings window at one side, room for its
/// shadow at the other and above and below.
pub fn window(w: f32, h: f32, s: f32) -> (i32, i32) {
    (((GAP + w + M) * s).round() as i32, ((h + 2.0 * M) * s).round() as i32)
}

/// What the picture shows: everything it is made from.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spec {
    pub menu: u8,
    pub look: radial::Look,
    pub theme: u8,
    pub count: u8,
}

impl Spec {
    /// The settings as they are, with the size its slider shows meanwhile.
    pub fn now() -> Spec {
        let c = crate::config::get();
        Spec { menu: c.capture_menu.min(2), look: radial::Look { size: radial::size_of(crate::ui::settings::menu_size_shown()), ..radial::look() }, theme: theme(), count: c.menu().countdown.min(2) }
    }

    /// The same with the option `o` the other way (a switch), for the play that shows what it
    /// does: from that to what is set.
    fn flipped(mut self, o: Opt) -> Spec {
        match o {
            Opt::Order => self.look.order = !self.look.order,
            Opt::Grad => self.look.grad = !self.look.grad,
            Opt::Names => self.look.labels = !self.look.labels,
            Opt::Keys => self.look.keys = !self.look.keys,
            Opt::Fav => self.look.fav = !self.look.fav,
            _ => {}
        }
        self
    }

    /// Which option differs between the two, the first of them (None: none, or the size
    /// alone, which follows its slider without playing).
    fn changed(&self, was: &Spec) -> Option<Opt> {
        let (a, b) = (&self.look, &was.look);
        [
            (Opt::Menu, self.menu != was.menu),
            (Opt::Theme, self.theme != was.theme),
            (Opt::Look, a.halo != b.halo),
            (Opt::Count, self.count != was.count),
            (Opt::See, a.focus != b.focus),
            (Opt::Far, a.far != b.far),
            (Opt::Fav, a.fav != b.fav),
            (Opt::Order, a.order != b.order),
            (Opt::Grad, a.grad != b.grad),
            (Opt::Names, a.labels != b.labels),
            (Opt::Keys, a.keys != b.keys),
        ]
        .into_iter()
        .find(|(_, d)| *d)
        .map(|(o, _)| o)
    }
}

/// The made-up screen with the real overlay on it.
struct Scene {
    spec: Spec,
    /// The picture's size in the panel at its highest (pixels), how many of its rows show at
    /// least (the menu keeps to those), and how many times larger the overlay draws.
    w: i32,
    h: i32,
    least: i32,
    over: i32,
    /// How much smaller than it is the menu is shown (`zoom_of`).
    zoom: f32,
    ov: Overlay,
    /// The made-up page alone, and the overlay's own frame (both at the overlay's size).
    page: std::rc::Rc<Vec<u8>>,
    frame: Vec<u8>,
    /// What shows with a countdown's pictures laid in (the overlay's size), when one runs.
    full: Vec<u8>,
    /// Where the pointer rests: where the area was let go.
    at: (i32, i32),
    /// The made-up pointer, when one shows (the overlay's pixels).
    arrow: Option<(i32, i32)>,
    drawn: bool,
    /// Something of the overlay moved at the last frame.
    moving: bool,
}

/// What plays in the panel.
enum Play {
    /// The made-up pointer travels: (seconds, where), from the first to the last.
    Path(Vec<(f32, (i32, i32))>),
    /// The countdown counts and bursts back.
    Count,
    /// The menu grows from small to its size.
    Grow(f32),
}

#[derive(Default)]
struct State {
    scene: Option<Scene>,
    play: Option<(Opt, Instant, Play)>,
    /// The picture before a change, fading into the new one: since when, after how long a
    /// hold, over how long (s).
    fade: Option<(Vec<u8>, Instant, f32, f32)>,
    /// The picture's pixels as the panel lays them in, where they are not the overlay's own
    /// frame as it is (drawn larger, or one picture fading into the next).
    view: Vec<u8>,
    /// The option pointed at in Settings, as last told.
    pointed: Option<Opt>,
    /// The pointer in the panel's picture (the overlay's pixels), while it is on it.
    hand: Option<(i32, i32)>,
    /// How far the panel has slid out, 0 to 1.
    slide: Option<Glide>,
    /// The panel without its picture, kept by what it was drawn for.
    chrome: Option<(u64, Vec<u8>)>,
    /// Where the picture lies in the panel's window, as last drawn (pixels).
    stage: Option<R>,
    /// The made-up page, kept by its size.
    page: Option<((i32, i32), std::rc::Rc<Vec<u8>>)>,
    /// The frame of a scene that has gone, for the next one to draw into; its made-up
    /// screen, for the next one's; and the picture of a fade that is over, for the next fade.
    spare: Option<Vec<u8>>,
    spare_px: Option<Vec<u8>>,
    spare_fade: Vec<u8>,
    /// The panel's glass, filled for the highest the panel is and kept by what it is filled
    /// from (`draw`).
    glass: Vec<(u64, u8, Vec<u8>)>,
    /// How many rows of the made-up screen lie above what the panel shows (pixels).
    crop: i32,
    /// The buffer the panel was last drawn into, what panel that was, and a sum over what was
    /// left in it (`draw`): a buffer that holds something else is drawn whole.
    last: Option<((usize, usize), u64, u64)>,
    dirty: bool,
    /// The part of the buffer the last `draw` changed, where it was not all of it (`drew_part`).
    part: Option<[i32; 4]>,
    /// A change seen at a frame, and when: the new picture is made at the next (`advance`).
    later: Option<Instant>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());

}

/// A made-up page of w x h pixels (ui/preview.rs draws it: a wallpaper and one window of an
/// app). Nothing of a real screen is ever in it.
fn page(st: &mut State, w: i32, h: i32) -> std::rc::Rc<Vec<u8>> {
    match &st.page {
        Some((size, px)) if *size == (w, h) => px.clone(),
        _ => {
            let px = std::rc::Rc::new(crate::ui::preview::desktop(w, h));
            st.page = Some(((w, h), px.clone()));
            px
        }
    }
}

impl Scene {
    /// The overlay for `spec` in a picture of w x h pixels on a screen of scaling `s`; the
    /// middle `least` rows of it always show, and the menu keeps to them.
    fn build(st: &mut State, spec: Spec, w: i32, h: i32, least: i32, s: f32, animate: bool) -> Scene {
        let least = least.clamp(1, h);
        let zoom = zoom_of(&spec, w as f32 / s, least as f32 / s);
        let over = if s * zoom < FINE && (w as i64 * 2) * (h as i64 * 2) <= FINE_MOST { 2 } else { 1 };
        let (fw, fh) = (w * over, h * over);
        let scale = s * zoom * over as f32;
        // (in the overlay's units from here on: the picture, and the part of it that always shows)
        let (uw, uh) = (fw as f32 / scale, fh as f32 / scale);
        let seen = (least * over) as f32 / scale;
        let top = (uh - seen) / 2.0;
        let (l, t, r, b) = match spec.menu {
            // (the area over the toolbar, the two in the middle of what shows)
            0 => {
                let high = (seen * 0.42).min(300.0);
                let t = top + ((seen - high - 110.0 * spec.look.size) * 0.45).max(12.0);
                (uw / 2.0 - (uw * 0.36).min(260.0), t, uw / 2.0 + (uw * 0.36).min(260.0), t + high)
            }
            // (a ring opens round the corner where the area was let go: the middle)
            _ => ((uw * 0.5 - 330.0).max(uw * 0.06), (uh * 0.5 - 250.0).max(top + seen * 0.06), uw * 0.5, uh * 0.5),
        };
        let p = |v: f32| (v * scale).round() as i32;
        let sel = R { l: p(l), t: p(t), r: p(r), b: p(b) };
        let at = (sel.r, sel.b);
        let page = page(st, fw, fh);
        // (the made-up screen of the scene before is this one's, where it is as large: making
        // room for another six megabytes and filling them was a quarter of a change's frame)
        let px = match st.spare_px.take().filter(|px| px.len() == page.len()) {
            Some(mut px) => {
                if px != *page {
                    px.copy_from_slice(&page);
                }
                px
            }
            None => page.as_ref().clone(),
        };
        let shot = Shot { x: 0, y: 0, w: fw, h: fh, px };
        let ov = Overlay::preview(shot, scale, sel, at, spec.menu, spec.look, animate);
        // (the frame is kept from the scene before, where it is as large: it is drawn over whole)
        let mut frame = st.spare.take().unwrap_or_default();
        frame.resize((fw * fh * 4) as usize, 0);
        Scene { spec, w, h, least, over, zoom, ov, page, frame, full: Vec::new(), at, arrow: None, drawn: false, moving: false }
    }

    /// This scene has gone: what it was drawn in is kept for the next.
    fn retire(mut self, st: &mut State) {
        st.spare = Some(std::mem::take(&mut self.frame));
        st.spare_px = Some(std::mem::take(&mut self.ov.shot.px));
    }

    /// The same picture for `spec`, in place of this one.
    fn again(st: &mut State, spec: Spec, s: f32, animate: bool) -> Option<Scene> {
        let (w, h, least) = st.scene.as_ref().map(|sc| (sc.w, sc.h, sc.least))?;
        Some(Scene::build(st, spec, w, h, least, s, animate))
    }

    fn whole(&self) -> R {
        R { l: 0, t: 0, r: self.ov.shot.w, b: self.ov.shot.h }
    }

    /// Where the middle of command `b` is.
    fn spot(&self, b: Btn) -> (i32, i32) {
        self.ov.preview_spot(b).unwrap_or(self.at)
    }

    /// The way the made-up pointer goes round the menu, so that the far side shows: over
    /// every other command of a ring, along the toolbar from end to end.
    fn round(&self) -> Vec<(i32, i32)> {
        match &self.ov.ring {
            Some(r) => r.acts.iter().step_by(2).take(5).map(|b| self.spot(*b)).collect(),
            None => {
                let items: Vec<R> = self.ov.layout().map(|bar| bar.items.iter().map(|(_, r)| *r).collect()).unwrap_or_default();
                items.iter().step_by((items.len() / 4).max(1)).map(|r| ((r.l + r.r) / 2, (r.t + r.b) / 2)).collect()
            }
        }
    }

    /// One frame: the overlay moves on, and its picture is brought up to date. True when the
    /// picture changed.
    fn step(&mut self) -> bool {
        let mut changed = !self.drawn;
        // (one frame more once everything has come to rest: the last frame on the way is not
        // yet the menu at rest)
        let moving = self.ov.animating();
        let settled = self.moving && !moving;
        if moving || settled || !self.drawn {
            self.ov.tick();
        }
        self.moving = moving;
        // A countdown: at zero the same made-up screen is "taken again", and the menu is back.
        if self.ov.count.is_some() {
            match self.ov.count_tick() {
                Step::Shoot => {
                    let again = Shot { x: 0, y: 0, w: self.ov.shot.w, h: self.ov.shot.h, px: self.page.as_ref().clone() };
                    self.ov.count_shot(Some(again));
                }
                Step::Start(_) | Step::Done | Step::Idle => self.ov.count = None,
                Step::Run => {}
            }
            changed = true;
        }
        // (only what changed is drawn again: where the menu is now and where it was)
        let clip = if self.drawn { self.ov.take_inval() } else { Some(self.whole()) };
        if let Some(clip) = clip {
            self.ov.take_inval();
            self.ov.compose(&mut self.frame, clip);
            self.ov.prev_ext = self.ov.extent();
            // (the picture is solid: the overlay dims its screen in all four of a pixel's
            // numbers, and what that leaves of the fourth would let the screen behind the
            // panel's window show through the made-up page)
            let (fw, fh) = (self.ov.shot.w, self.ov.shot.h);
            let (l, r) = (clip.l.clamp(0, fw) as usize, clip.r.clamp(0, fw) as usize);
            for y in clip.t.clamp(0, fh)..clip.b.clamp(0, fh) {
                let row = (y * fw) as usize * 4;
                for p in self.frame[row + l * 4..row + r.max(l) * 4].chunks_exact_mut(4) {
                    p[3] = 255;
                }
            }
            changed = true;
        }
        self.drawn = true;
        changed
    }

    /// The picture at the overlay's size: its own frame, or while a countdown runs the live
    /// page with the overlay's frame as far as it has faded and the countdown's own pictures.
    fn picture(&mut self) -> &[u8] {
        if self.ov.count.is_none() {
            return &self.frame;
        }

        let (fw, fh) = (self.ov.shot.w, self.ov.shot.h);
        let veil = (self.ov.count_veil().clamp(0.0, 1.0) * 256.0) as u32;
        self.full.resize(self.frame.len(), 0);
        if veil >= 256 {
            self.full.copy_from_slice(&self.frame);
        } else if veil == 0 {
            self.full.copy_from_slice(&self.page);
        } else {
            // (all of the picture while the overlay's own fades: shared out over the cores)
            let (frame, page, row) = (&self.frame, self.page.as_slice(), fw as usize * 4);
            glass::rows_par(&mut self.full, fw, [0, 0, fw, fh], |i, line| {
                for ((d, f), p) in line.iter_mut().zip(&frame[i * row..(i + 1) * row]).zip(&page[i * row..(i + 1) * row]) {
                    *d = ((*f as u32 * veil + *p as u32 * (256 - veil)) >> 8) as u8;
                }
            });
        }
        let mut buf: Vec<u8> = Vec::new();
        let mut lay = |full: &mut [u8], r: R, paint: &dyn Fn(&mut [u8])| {
            if r.w() <= 0 || r.h() <= 0 {
                return;
            }
            buf.clear();
            buf.resize((r.w() * r.h() * 4) as usize, 0);
            paint(&mut buf);
            // (laid over the picture, the rows shared out over the cores: the countdown's
            // shape is large while it bursts)
            let (l, t, rr, b) = (r.l.max(0), r.t.max(0), r.r.min(fw), r.b.min(fh));
            if rr <= l || b <= t {
                return;
            }
            let src = &buf;
            glass::rows_par(full, fw, [l, t, rr, b], |i, line| {
                let j = ((((t + i as i32) - r.t) * r.w() + (l - r.l)) * 4) as usize;
                for (d, p) in line.chunks_exact_mut(4).zip(src[j..].chunks_exact(4)) {
                    let k = 255 - p[3] as u32;
                    if k == 255 {
                        continue;
                    }
                    for c in 0..3 {
                        d[c] = (p[c] as u32 + (d[c] as u32 * k + 127) / 255).min(255) as u8;
                    }
                }
            });
        };
        let ov = &self.ov;
        if let Some(strips) = ov.count_strips() {
            for (i, r) in strips.into_iter().enumerate() {
                lay(&mut self.full, r, &|b| ov.count_paint_strip(i, b));
            }
        }
        if let Some(r) = ov.count_pane() {
            lay(&mut self.full, r, &|b| ov.count_paint(b));
        }
        &self.full
    }
}

/// Brings the scene up to date with what the settings are and what the window is, plays what
/// is asked for, and moves everything on by one frame. True when the picture changed.
fn advance(st: &mut State, spec: Spec, w: i32, h: i32, least: i32, s: f32) -> bool {
    let reduced = anim::reduced();
    let mut changed = false;
    let same_size = st.scene.as_ref().map(|sc| sc.w == w && sc.h == h && sc.least == least.clamp(1, h)).unwrap_or(false);
    let was = st.scene.as_ref().map(|sc| sc.spec);
    // (how much smaller the menu should be shown at the size it has now, and whether it is)
    let (uw, uh) = (w as f32 / s, least.clamp(1, h) as f32 / s);
    let zoom = zoom_of(&spec, uw, uh);
    let off = st.scene.as_ref().map(|sc| (sc.zoom - zoom).abs() > 0.0005).unwrap_or(false);
    let held = crate::ui::settings::menu_size_held();
    if !same_size || was != Some(spec) || (off && !held) {
        let size_only = same_size && was.map(|b| Spec { look: radial::Look { size: spec.look.size, ..b.look }, ..b } == spec).unwrap_or(false);
        if size_only {
            // Its slider is dragged: the menu follows at once, as it is, on the page as it is
            // (a frame of the menu and no more), for as long as it fits. Let go, or moved a
            // step by the keys, the menu is framed anew for its size, as large as the picture
            // has room for: after a drag one picture fades into the other.
            let fits = st.scene.as_ref().map(|sc| fits(&spec, sc.zoom, uw, uh)).unwrap_or(false);
            if off && !(held && fits) {
                // (a step by the keys, or the slider let go: made at the next frame, as a
                // change is below; not while it is dragged, which is followed every frame)
                let at = st.later.take();
                if at.is_none() && !held && st.scene.as_ref().map(|sc| sc.drawn).unwrap_or(false) {
                    st.later = Some(anim::now());
                    st.dirty = true;
                    return false;
                }
                let mut px = std::mem::take(&mut st.spare_fade);
                if let Some(old) = st.scene.as_mut().filter(|sc| was == Some(spec) && !reduced && sc.drawn) {
                    let (ow, oh, oo) = (old.w, old.h, old.over);
                    shrink(old.picture(), ow, oh, oo, &mut px);
                    st.fade = Some((px, at.unwrap_or_else(anim::now), 0.0, 0.25));
                }
                if let Some(old) = st.scene.take() {
                    old.retire(st);
                }
                let mut sc = Scene::build(st, spec, w, h, least, s, false);
                sc.ov.animate = !reduced;
                if let Some(at) = st.hand {
                    sc.ov.mouse_move(at.0, at.1);
                }
                st.scene = Some(sc);
                changed = true;
            } else if let Some(sc) = st.scene.as_mut().filter(|_| was != Some(spec)) {
                sc.spec = spec;
                sc.ov.look.size = spec.look.size;
                sc.ov.refresh();
                changed = true;
            }
            if changed && matches!(st.play, Some((_, _, Play::Grow(_)))) {
                st.play = None;
            }
        } else {
            // What it showed fades into what it shows now; then what was changed plays. (Made
            // at the frame after the change: the frame of the click draws the Settings window
            // alone, and shows the change there at once. Nothing of the new picture would show
            // in it anyway: the fade begins with the old one whole. Its clock is the click's.)
            let at = st.later.take();
            if at.is_none() && st.scene.as_ref().map(|sc| sc.drawn).unwrap_or(false) {
                st.later = Some(anim::now());
                st.dirty = true;
                return false;
            }
            let what = was.filter(|_| same_size).and_then(|b| spec.changed(&b));
            if same_size && !reduced {
                let mut px = std::mem::take(&mut st.spare_fade);
                if let Some(old) = st.scene.as_mut().filter(|sc| sc.drawn) {
                    let (ow, oh, oo) = (old.w, old.h, old.over);
                    shrink(old.picture(), ow, oh, oo, &mut px);
                    st.fade = Some((px, anim::now(), 0.0, 0.2));
                }
            }
            st.play = None;
            if let Some(old) = st.scene.take() {
                old.retire(st);
            }
            st.scene = Some(Scene::build(st, spec, w, h, least, s, !reduced));
            if let Some(o) = what {
                start(st, o, false, s);
            }
            if let Some(at) = at {
                if let Some(f) = st.fade.as_mut() {
                    f.1 = at;
                }
                if let Some(p) = st.play.as_mut() {
                    p.1 = at;
                }
            }
            changed = true;
        }
    }
    let State { scene, play, hand, .. } = st;
    let Some(sc) = scene.as_mut() else { return changed };
    // The pointer: the user's own while it is on the picture, else the made-up one of a play.
    let mut over = false;
    if let Some((_, since, p)) = play.as_ref() {
        let t = anim::since(since).as_secs_f32();
        match p {
            Play::Path(path) => {
                let last = path.last().map(|p| p.0).unwrap_or(0.0);
                let at = path.windows(2).find(|w| t < w[1].0).map(|w| {
                    let k = ease_in_out((t - w[0].0) / (w[1].0 - w[0].0).max(0.001));
                    (w[0].1 .0 + ((w[1].1 .0 - w[0].1 .0) as f32 * k).round() as i32, w[0].1 .1 + ((w[1].1 .1 - w[0].1 .1) as f32 * k).round() as i32)
                });
                let at = at.or(path.last().map(|p| p.1)).unwrap_or(sc.at);
                if sc.ov.mouse != at {
                    sc.ov.mouse_move(at.0, at.1);
                    changed = true;
                }
                sc.arrow = Some(at);
                over = t >= last + 0.35 && !sc.ov.animating();
            }
            Play::Count => over = sc.ov.count.is_none(),
            Play::Grow(from) => {
                let k = (t / 0.7).clamp(0.0, 1.0);
                // (a little past its size and back, as the menu settles)
                let e = 1.0 + 2.7 * (k - 1.0).powi(3) + 1.7 * (k - 1.0).powi(2);
                sc.ov.look.size = from + (sc.spec.look.size - from) * e;
                sc.ov.refresh();
                over = k >= 1.0;
                changed = true;
            }
        }
    }
    if over {
        if matches!(play, Some((_, _, Play::Grow(_)))) {
            sc.ov.look.size = sc.spec.look.size;
        }
        // (the made-up pointer has shown what it had to show: the menu is at rest again)
        if matches!(play, Some((_, _, Play::Path(_)))) && hand.is_none() && sc.ov.mouse != sc.at {
            sc.ov.mouse_move(sc.at.0, sc.at.1);
            changed = true;
        }
        *play = None;
    }
    if play.is_none() && hand.is_none() && sc.arrow.take().is_some() {
        changed = true;
    }
    changed |= sc.step();
    changed
}

/// Starts the play of option `o` (pointed at in Settings, or just changed). `again`: what it
/// shows is rebuilt first (the play of a switch goes from the other way to what is set).
fn start(st: &mut State, o: Opt, again: bool, s: f32) {
    start_as(st, o, again, s, anim::reduced())
}

/// `start`, with less motion asked for or not: then nothing plays.
fn start_as(st: &mut State, o: Opt, again: bool, s: f32, reduced: bool) {
    if reduced {
        return;
    }
    let Some(spec) = st.scene.as_ref().map(|sc| sc.spec) else { return };
    let rebuild = |st: &mut State, animate: bool| {
        if let Some(sc) = Scene::again(st, spec, s, animate) {
            if let Some(old) = st.scene.replace(sc) {
                old.retire(st);
            }
        }
    };
    // (a switch pointed at: the picture of the other way first, which then fades into this)
    let flip = |st: &mut State, rest_on: Option<Btn>| {
        let Some(mut other) = Scene::again(st, spec.flipped(o), s, false) else { return };
        if let Some(b) = rest_on {
            let p = other.spot(b);
            other.ov.mouse_move(p.0, p.1);
        }
        other.step();
        let mut old = Vec::new();
        let (ow, oh, oo) = (other.w, other.h, other.over);
        shrink(other.picture(), ow, oh, oo, &mut old);
        st.fade = Some((old, anim::now(), 0.45, 0.4));
    };
    let play = match o {
        Opt::Menu => {
            // The menu opens as it does once an area is chosen, and the pointer goes to Copy.
            rebuild(st, true);
            let sc = st.scene.as_ref().unwrap();
            let to = if spec.look.fav && spec.menu != 0 { sc.at } else { sc.spot(Btn::Copy) };
            Play::Path(vec![(0.0, sc.at), (0.62, sc.at), (1.12, to)])
        }
        Opt::Fav => {
            if again {
                flip(st, None);
            }
            rebuild(st, true);
            let sc = st.scene.as_ref().unwrap();
            Play::Path(vec![(0.0, sc.at), (1.0, sc.at)])
        }
        Opt::Look => {
            // The pointer goes over three commands: each lights as this look lights it.
            let sc = st.scene.as_ref().unwrap();
            let (a, b, c) = (sc.spot(Btn::Copy), sc.spot(Btn::Save), sc.spot(Btn::Pin));
            Play::Path(vec![(0.0, sc.at), (0.35, a), (0.6, a), (0.9, b), (1.15, b), (1.45, c)])
        }
        Opt::See | Opt::Far => {
            // The pointer goes round the menu, and the far side follows it.
            let sc = st.scene.as_ref().unwrap();
            let mut path = vec![(0.0, sc.at)];
            for (k, p) in sc.round().into_iter().enumerate() {
                path.push((0.3 + k as f32 * 0.34, p));
            }
            Play::Path(path)
        }
        Opt::Size => {
            let from = (spec.look.size * 0.6).max(0.4);
            Play::Grow(from)
        }
        Opt::Count => {
            // Three seconds in the look chosen, the picture "taken again", the menu back.
            if !crate::ui::overlay::DELAYS {
                return;
            }
            rebuild(st, true);
            let sc = st.scene.as_mut().unwrap();
            sc.ov.animate = true;
            if !sc.ov.count_start(Btn::Delay, 3) {
                return;
            }
            if let Some(c) = sc.ov.count.as_mut() {
                c.style = [Style::Bang, Style::Follow, Style::Edge][spec.count.min(2) as usize];
            }
            Play::Count
        }
        Opt::Order | Opt::Grad | Opt::Names => {
            if again {
                flip(st, None);
            }
            return;
        }
        Opt::Keys => {
            // (the middle says the key of what is pointed at: the pointer rests on Copy)
            if again {
                flip(st, Some(Btn::Copy));
            }
            rebuild(st, true);
            let sc = st.scene.as_ref().unwrap();
            let to = sc.spot(Btn::Copy);
            Play::Path(vec![(0.0, to), (1.4, to)])
        }
        Opt::Theme => return,
    };
    st.play = Some((o, anim::now(), play));
}

/// The picture `src` (w * over by h * over pixels) brought down to w by h into `out`.
fn shrink(src: &[u8], w: i32, h: i32, over: i32, out: &mut Vec<u8>) {
    out.resize((w * h * 4) as usize, 0);
    if over <= 1 {
        let n = out.len();
        out.copy_from_slice(&src[..n]);
        return;
    }
    let fw = (w * over) as usize;
    for (y, row) in out.chunks_exact_mut(w as usize * 4).enumerate() {
        let (a, b) = (&src[y * 2 * fw * 4..], &src[(y * 2 + 1) * fw * 4..]);
        for (x, d) in row.chunks_exact_mut(4).enumerate() {
            let i = x * 8;
            for c in 0..3 {
                d[c] = ((a[i + c] as u32 + a[i + 4 + c] as u32 + b[i + c] as u32 + b[i + 4 + c] as u32 + 2) / 4) as u8;
            }
            d[3] = 255;
        }
    }
}

/// The part of its buffer (left, top, right, bottom) the last `draw` that changed it changed,
/// where that was not all of it: only that part need be shown again.
pub fn drew_part() -> Option<[i32; 4]> {
    STATE.with(|st| st.try_borrow().ok().and_then(|st| st.part))
}

/// Settings tells which option its pointer is on (None: none): the one it came onto plays.
pub fn point(o: Option<Opt>, s: f32) {
    STATE.with(|st| {
        let mut st = st.borrow_mut();
        if st.pointed == o {
            return;
        }
        st.pointed = o;
        // (not while the user's own pointer is trying the menu, nor before there is a picture)
        if let (Some(o), None, true) = (o, st.hand, st.scene.is_some()) {
            start(&mut *st, o, true, s);
            st.dirty = true;
        }
    });
}

/// The pointer is at (x, y) of the panel's window, in pixels (None: it left). On the picture
/// it is the overlay's own pointer: what it is on lights and opens. A play ends at once.
pub fn pointer(at: Option<(i32, i32)>) {
    STATE.with(|st| {
        let mut st = st.borrow_mut();
        let stage = st.stage;
        let crop = st.crop;
        let State { scene, hand, play, dirty, .. } = &mut *st;
        let Some(sc) = scene.as_mut() else { return };
        let on = at.zip(stage).filter(|((x, y), r)| r.has(*x, *y)).map(|((x, y), r)| ((x - r.l) * sc.over, (y - r.t + crop) * sc.over));
        if on == *hand {
            return;
        }
        // (a countdown that plays is left to end: the pointer means nothing meanwhile)
        if on.is_some() && !matches!(play, Some((_, _, Play::Count))) {
            if matches!(play, Some((_, _, Play::Grow(_)))) {
                sc.ov.look.size = sc.spec.look.size;
            }
            *play = None;
            sc.arrow = None;
        }
        *hand = on;
        let to = on.unwrap_or(sc.at);
        if play.is_none() {
            sc.ov.mouse_move(to.0, to.1);
        }
        *dirty = true;
    });
}

/// The panel slides out while `want` (the Appearance tab is open) and back otherwise: how far
/// out it is now, 0 to 1. With less motion asked for it is there or gone at once.
pub fn shown(want: bool) -> f32 {
    shown_as(want, anim::reduced())
}

/// `shown`, with less motion asked for or not.
fn shown_as(want: bool, reduced: bool) -> f32 {
    STATE.with(|st| {
        let mut st = st.borrow_mut();
        let to = want as u8 as f32;
        let g = st.slide.get_or_insert_with(|| Glide::at(0.0));
        g.go(to, SLIDE, !reduced);
        g.val()
    })
}

/// True while anything of the panel moves: it slides, a play runs, the menu in it is on its
/// way somewhere, one picture fades into the next. The window draws again for every frame
/// meanwhile, and not at all otherwise.
pub fn animating() -> bool {
    STATE.with(|st| {
        let Ok(st) = st.try_borrow() else { return false };
        st.dirty || st.slide.map(|g| g.busy()).unwrap_or(false) || st.play.is_some() || st.fade.is_some() || st.scene.as_ref().map(|sc| !sc.drawn || sc.ov.animating()).unwrap_or(false)
    })
}

/// The panel is not there (another tab, no room beside the Settings window, no window for
/// it): nothing in it plays, is pointed at or fades any more, it is slid in all the way once
/// it is not asked for, and it asks for no frames (`animating`) until it is drawn again.
pub fn rest() {
    STATE.with(|st| {
        let Ok(mut st) = st.try_borrow_mut() else { return };
        (st.play, st.fade, st.pointed, st.hand, st.dirty, st.later) = (None, None, None, None, false, None);
        if let Some(g) = st.slide.as_mut() {
            *g = Glide::at(0.0);
        }
        // (what it showed is built anew when it is back: a menu half open would stay so)
        if let Some(sc) = st.scene.take() {
            sc.retire(&mut st);
        }
        st.last = None;
    });
}

/// The Settings window is gone: nothing is kept.
pub fn reset() {
    STATE.with(|st| {
        if let Ok(mut st) = st.try_borrow_mut() {
            *st = State::default();
        }
    });
}

/// Where the picture lies in a panel `w` units wide and `hh` high whose window is lw pixels
/// wide: on the right of the Settings window the gap comes first, on its left the shadow's room.
fn stage_rect(w: f32, hh: f32, s: f32, right: bool) -> (f32, R) {
    let x0 = if right { GAP } else { M } * s;
    let u = |v: f32| (v * s).round() as i32;
    (x0, R { l: x0.round() as i32 + u(PAD), t: u(M + HEAD), r: x0.round() as i32 + u(w - PAD), b: u(M + hh - PAD) })
}

/// The panel's glass for the theme as it is, filled when it is not kept: one for each theme,
/// for the panel at `place` (changing the theme then fills none: `warm` fills the others).
#[allow(clippy::too_many_arguments)]
fn fill_glass(st: &mut State, place: u64, lw: i32, lh: i32, bd: Option<&Pixmap>, x0: f32, y0: f32, pw: f32, s: f32) {
    let th = theme();
    let n = (lw * lh * 4) as usize;
    if st.glass.iter().any(|(p, t, px)| *p == place && *t == th && px.len() == n) {
        return;
    }
    st.glass.retain(|(p, t, _)| *p == place && *t != th);
    st.glass.push((place, th, glass::panel_glass(lw, lh, bd, x0, y0, pw, crate::ui::settings::H * s, 14.0 * s, s, 132)));
}

/// Fills ahead the panel's glass for a theme that has none yet (the panel as `draw` was last
/// given it: `lw` x `lh`, `w` units wide, at the right or the left, over `bd`), one theme a
/// call; while nothing in it moves. True while more is left.
pub fn warm(lw: i32, lh: i32, s: f32, right: bool, w: f32, bd: Option<&Pixmap>) -> bool {
    STATE.with(|st| {
        let Ok(mut st) = st.try_borrow_mut() else { return false };
        use std::hash::{Hash, Hasher};
        let mut hs = std::collections::hash_map::DefaultHasher::new();
        (lw, lh, s.to_bits(), right, w.to_bits(), sum_of(bd)).hash(&mut hs);
        let place = hs.finish();
        let x0 = if right { GAP } else { M } * s;
        let now = theme();
        for th in [(now + 1) % 3, (now + 2) % 3] {
            if !st.glass.iter().any(|(p, t, _)| *p == place && *t == th) {
                set_theme(th);
                fill_glass(&mut st, place, lw, lh, bd, x0, M * s, w * s, s);
                set_theme(now);
                return true;
            }
        }
        false
    })
}

/// How many rows at the top and at the foot of the picture's bed have its rounded corners
/// (`bed`): those the picture is blended into (`draw`), and a few more.
fn bed_rows(s: f32) -> i32 {
    (9.0 * s).ceil() as i32 + 5
}

#[cfg(test)]
thread_local! {
    /// For the tests: the bed filled whole, as it was, to compare with.
    static BED_WHOLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The picture's bed, a shade darker than the panel with a hairline, under `stage`. Only what
/// of it shows is filled: the rows of its rounded corners, and the ring round the picture
/// between them (the picture covers the rest). Filled whole it was most of the time a frame of
/// the panel took while the Settings window's height glided. The same pixels as the whole fill
/// where they show: the bed's sides lie on whole pixels, so between its corners its ring is
/// covered whole, as a plain rectangle covers it.
fn bed(px: &mut [u8], lw: i32, lh: i32, stage: R, s: f32) {
    let (x, y, w, h, r) = (stage.l as f32 - 1.0, stage.t as f32 - 1.0, stage.w() as f32 + 2.0, stage.h() as f32 + 2.0, 9.0 * s + 1.0);
    let Some(path) = rrect(x, y, w, h, r) else { return };
    let p = paint(0x000000, la(60));
    let n = bed_rows(s);
    #[cfg(test)]
    let whole = BED_WHOLE.with(|b| b.get());
    #[cfg(not(test))]
    let whole = false;
    if whole || stage.h() < 4 * n || stage.w() < 40 {
        if let Some(mut pm) = PixmapMut::from_bytes(px, lw as u32, lh as u32) {
            pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
        return;
    }
    // (the rows of the corners: the path filled in a picture of just those rows)
    for (a, b) in [(stage.t - 1, stage.t + n), (stage.b - n, stage.b + 1)] {
        let (a, b) = (a.clamp(0, lh), b.clamp(0, lh));
        if b <= a {
            continue;
        }
        if let Some(mut pm) = PixmapMut::from_bytes(&mut px[(a * lw * 4) as usize..(b * lw * 4) as usize], lw as u32, (b - a) as u32) {
            pm.fill_path(&path, &p, FillRule::Winding, Transform::from_translate(0.0, -a as f32), None);
        }
    }
    // (the ring between them: a column of a pixel at either side)
    let (a, b) = ((stage.t + n).clamp(0, lh), (stage.b - n).clamp(0, lh));
    if b > a {
        if let Some(mut pm) = PixmapMut::from_bytes(&mut px[(a * lw * 4) as usize..(b * lw * 4) as usize], lw as u32, (b - a) as u32) {
            for col in [stage.l - 1, stage.r] {
                if let Some(rect) = tiny_skia::Rect::from_xywh(col as f32, 0.0, 1.0, (b - a) as f32) {
                    pm.fill_rect(rect, &p, Transform::identity(), None);
                }
            }
        }
    }
}

/// A quick sum of the blurred screen behind a panel, to tell one from another.
fn sum_of(bd: Option<&Pixmap>) -> u64 {
    bd.map(|b| b.data().iter().step_by(61).fold(b.data().len() as u64, |a, &x| a.wrapping_mul(31).wrapping_add(x as u64))).unwrap_or(0)
}

/// A sum over some of a buffer's bytes: tells a buffer that still holds the frame before from
/// one that holds something else at the same place.
fn sample(buf: &[u8]) -> u64 {
    buf.iter().step_by(1021).fold(buf.len() as u64, |a, &x| a.wrapping_mul(0x100000001b3).wrapping_add(x as u64))
}

/// Draws the panel into a premultiplied BGRA buffer of lw x lh pixels (`window`): `w` units
/// wide, `hh` units high (as high as the Settings window is now), at the right or the left of
/// the Settings window. `bd` is the blurred screen behind it. Moves everything in it on by one
/// frame first. True when the buffer was changed: false means that it holds what it held, and
/// there is nothing new to show.
#[allow(clippy::too_many_arguments)]
pub fn draw(buf: &mut [u8], lw: i32, lh: i32, s: f32, right: bool, w: f32, hh: f32, bd: Option<&Pixmap>) -> bool {
    STATE.with(|st| {
        let mut st = st.borrow_mut();
        st.dirty = false;
        st.part = None;
        let high = crate::ui::settings::H;
        let hh = hh.min(high);
        let (x0, stage) = stage_rect(w, hh, s, right);
        // (the made-up screen is as high as the picture ever is; the middle of it shows)
        let whole = stage_rect(w, high, s, right).1;
        st.stage = Some(stage);
        // The panel itself: kept while nothing of it changes.
        let hash = |v: &dyn Fn(&mut std::collections::hash_map::DefaultHasher)| {
            use std::hash::Hasher;
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            v(&mut hs);
            hs.finish()
        };
        use std::hash::Hash;
        let behind = sum_of(bd);
        let place = hash(&|hs| (lw, lh, s.to_bits(), right, w.to_bits(), behind).hash(hs));
        let glass_key = hash(&|hs| (place, theme()).hash(hs));
        let key = hash(&|hs| (glass_key, hh.to_bits()).hash(hs));
        // (the same buffer as at the last frame, with the same panel in it: only the picture's
        // bed is put back, since the picture is laid over it again)
        let at = (buf.as_ptr() as usize, buf.len());
        let same = matches!(st.last, Some((a, k, sum)) if a == at && k == key && sum == sample(buf));
        st.last = None;
        let rad = 9.0 * s;
        let corner = (rad.ceil() as i32 + 2).min(stage.w() / 2).min(stage.h() / 2);
        if !matches!(&st.chrome, Some((k, px)) if *k == key && px.len() == buf.len()) {
            // (its glass is filled once, for the highest it is: `glass::panel_kept` cuts it to
            // the height it has now, which glides with the Settings window's)
            let (y0, pw) = (M * s, w * s);
            fill_glass(&mut st, place, lw, lh, bd, x0, y0, pw, s);
            let mut px = st.chrome.take().map(|(_, px)| px).unwrap_or_default();
            px.clear();
            px.resize(buf.len(), 0);
            let th = theme();
            if let (Some(mut pm), Some((_, _, kept))) = (PixmapMut::from_bytes(&mut px, lw as u32, lh as u32), st.glass.iter().find(|(p, t, _)| *p == place && *t == th)) {
                glass::panel_kept(&mut pm, kept, x0, y0, pw, hh * s, 14.0 * s, s);
            }
            bed(&mut px, lw, lh, stage, s);
            let tx = (x0 + 16.0 * s).round() as i32;
            text::draw(&mut px, lw, lh, tx, ((M + 11.0) * s).round() as i32, TITLE, Font::Body, ink(), 255, s);
            let room = w - 32.0;
            text::draw(&mut px, lw, lh, tx, ((M + 29.0) * s).round() as i32, &crate::ui::panel::fit_end(HINT, room, Font::Small, s), Font::Small, muted(), 255, s);
            st.chrome = Some((key, px));
        }
        if stage.w() < 40 || stage.h() < 40 {
            if let Some((_, px)) = st.chrome.as_ref().filter(|_| !same) {
                buf.copy_from_slice(px);
            }
            st.last = Some((at, key, sample(buf)));
            return !same;
        }
        // The picture: moved on, and laid in with the corners of its bed.
        let spec = Spec::now();
        let least = stage_rect(w, crate::ui::settings::look_height(spec.menu), s, right).1.h();
        let crop = ((whole.h() - stage.h()) / 2).max(0);
        let moved = advance(&mut st, spec, stage.w(), whole.h().max(stage.h()), least, s) || st.crop != crop;
        st.crop = crop;
        let State { scene, view, fade, chrome, last, spare_fade, part, .. } = &mut *st;
        let Some(sc) = scene.as_mut() else { return !same };
        let fading = fade.is_some();
        if fade.as_ref().map(|(old, since, hold, time)| old.len() != (sc.w * sc.h * 4) as usize || anim::since(since).as_secs_f32() >= hold + time).unwrap_or(false) {
            if let Some((old, ..)) = fade.take() {
                *spare_fade = old;
            }
        }
        // (nothing of it moved, and it is all there: the buffer is left as it is)
        if same && !moved && !fading {
            *last = Some((at, key, sample(buf)));
            return false;
        }
        // (over the frame before, only the picture and the ring round it change)
        *part = same.then_some([stage.l - 2, stage.t - 2, stage.r + 2, stage.b + 2]);
        if let Some((_, px)) = chrome.as_ref() {
            if same {
                // (round its bed, where the hairline of the picture lies half outside it, and
                // its four corners, where the picture is blended into the panel)
                let put = |buf: &mut [u8], y: i32, x0: i32, x1: i32| {
                    if y >= 0 && y < lh {
                        let (i, j) = (((y * lw + x0.clamp(0, lw)) * 4) as usize, ((y * lw + x1.clamp(0, lw)) * 4) as usize);
                        buf[i..j].copy_from_slice(&px[i..j]);
                    }
                };
                for y in stage.t - 2..stage.b + 2 {
                    if y < stage.t || y >= stage.b {
                        put(buf, y, stage.l - 2, stage.r + 2);
                    } else {
                        let c = if y < stage.t + corner || y >= stage.b - corner { corner } else { 0 };
                        put(buf, y, stage.l - 2, stage.l + c);
                        put(buf, y, stage.r - c, stage.r + 2);
                    }
                }
            } else {
                buf.copy_from_slice(px);
            }
        }
        // (the overlay's own frame as it is, where it is the panel's size and nothing fades
        // over it; else brought down and blended first)
        let (pw, ph, over) = (sc.w, sc.h, sc.over);
        let src: &[u8] = if over > 1 || fade.is_some() {
            let k = fade.as_ref().map(|(_, since, hold, time)| (ease_out(((anim::since(since).as_secs_f32() - hold) / time.max(0.001)).max(0.0)).clamp(0.0, 1.0) * 256.0) as u32);
            match (fade.as_ref(), k) {
                // (one picture on its way into the next, both the panel's size: each row is
                // so much of the one and the rest of the other, the rows shared out over the
                // cores; all of the picture a frame, on one core, was a third of the frame)
                (Some((old, ..)), Some(k)) if over == 1 && k < 256 => {
                    view.resize((pw * ph * 4) as usize, 0);
                    let (new, row) = (sc.picture(), pw as usize * 4);
                    glass::rows_par(view, pw, [0, 0, pw, ph], |i, line| {
                        for ((d, n), o) in line.iter_mut().zip(&new[i * row..(i + 1) * row]).zip(&old[i * row..(i + 1) * row]) {
                            *d = ((*n as u32 * k + *o as u32 * (256 - k)) >> 8) as u8;
                        }
                    });
                }
                _ => {
                    shrink(sc.picture(), pw, ph, over, view);
                    if let (Some((old, ..)), Some(k)) = (fade.as_ref(), k) {
                        anim::blend_from(view, old, k as f32 / 256.0);
                    }
                }
            }
            view
        } else {
            sc.picture()
        };
        let crop = crop.min((ph - stage.h()).max(0));
        for y in 0..stage.h().min(ph) {
            let (from, dst) = (((y + crop) * pw * 4) as usize, (((stage.t + y) * lw + stage.l) * 4) as usize);
            // (how far the bed's rounded corner cuts into this row)
            let dy = (rad - 0.5 - y as f32).max(y as f32 - (stage.h() as f32 - rad - 0.5)).max(0.0);
            let cut = if dy > 0.0 { ((rad - (rad * rad - dy * dy).max(0.0).sqrt()).ceil() as i32 + 1).min(corner) } else { 0 };
            let (a, n) = (cut as usize * 4, (stage.w() - 2 * cut) as usize * 4);
            // (every pixel of the picture is solid already: `Scene::step`, `shrink`)
            buf[dst + a..dst + a + n].copy_from_slice(&src[from + a..from + a + n]);
            // (the corners themselves: each pixel as much of the picture as lies in the bed)
            for x in (0..cut).chain((stage.w() - cut)..stage.w()) {
                let dx = (rad - 0.5 - x as f32).max(x as f32 - (stage.w() as f32 - rad - 0.5)).max(0.0);
                let k = ((rad + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) * 256.0) as u32;
                if k == 0 {
                    continue;
                }
                let (i, j) = (dst + x as usize * 4, from + x as usize * 4);
                for c in 0..3 {
                    buf[i + c] = ((src[j + c] as u32 * k + buf[i + c] as u32 * (256 - k)) >> 8) as u8;
                }
                buf[i + 3] = ((255 * k + buf[i + 3] as u32 * (256 - k)) >> 8) as u8;
            }
        }
        // The made-up pointer of a play: an arrow with a dark outline, its tip where the
        // overlay's mouse is.
        if let (Some((ax, ay)), Some(mut pm)) = (sc.arrow, PixmapMut::from_bytes(buf, lw as u32, lh as u32)) {
            let (x, y, k) = (stage.l as f32 + ax as f32 / sc.over as f32, (stage.t - crop) as f32 + ay as f32 / sc.over as f32, s);
            if x < stage.r as f32 - 12.0 * k && y < stage.b as f32 - 16.0 * k && y >= stage.t as f32 {
                let mut pb = PathBuilder::new();
                pb.move_to(x, y);
                pb.line_to(x, y + 15.0 * k);
                pb.line_to(x + 4.2 * k, y + 11.0 * k);
                pb.line_to(x + 10.8 * k, y + 10.8 * k);
                pb.close();
                if let Some(p) = pb.finish() {
                    pm.fill_path(&p, &paint(0xffffff, 255), FillRule::Winding, Transform::identity(), None);
                    pm.stroke_path(&p, &paint(0x000000, 220), &Stroke { width: k.max(1.0), ..Default::default() }, Transform::identity(), None);
                }
            }
        }
        if let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) {
            stroke_rrect(&mut pm, stage.l as f32, stage.t as f32, stage.w() as f32, stage.h() as f32, rad, 1.0, layer(), la(34));
        }
        *last = Some((at, key, sample(buf)));
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: f32 = 1.0;

    /// The panel drawn once at scaling `s`, 420 units wide and 600 high: its pixels and where
    /// its picture lies.
    fn drawn(s: f32) -> (Vec<u8>, i32, R) {
        let (lw, lh) = window(420.0, crate::ui::settings::H, s);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        draw(&mut buf, lw, lh, s, true, 420.0, 600.0, None);
        let stage = STATE.with(|st| st.borrow().stage.unwrap());
        (buf, lw, stage)
    }

    fn part(buf: &[u8], lw: i32, r: R) -> Vec<u8> {
        (r.t..r.b).flat_map(|y| buf[((y * lw + r.l) * 4) as usize..((y * lw + r.r) * 4) as usize].to_vec()).collect()
    }

    /// Runs `f` with the settings as `set` makes them, and puts them back.
    fn with(set: impl Fn(&mut crate::config::Config), f: impl FnOnce()) {
        let before = crate::config::get();
        crate::config::update(|c| set(c));
        f();
        crate::config::update(|c| *c = before.clone());
    }

    #[test]
    fn the_panel_has_room_only_where_the_screen_has() {
        assert_eq!(width(WIDE + 40.0), Some(WIDE));
        assert_eq!(width(600.0), Some(600.0 - GAP - 4.0));
        assert_eq!(width(400.0), Some(400.0 - GAP - 4.0));
        assert_eq!(width(NARROW + GAP + 3.0), None);
        let (lw, lh) = window(420.0, 632.0, 2.0);
        assert_eq!((lw, lh), (((GAP + 420.0 + M) * 2.0) as i32, ((632.0 + 2.0 * M) * 2.0) as i32));
    }

    /// The menu fills the picture: at its real size where the panel has the room, never
    /// larger, at every size within the picture, and a larger size shows larger.
    #[test]
    fn the_menu_is_shown_as_large_as_the_picture_has_room_for() {
        let spec = |menu: u8, size: f32| Spec { menu, look: radial::Look { size, ..radial::Look::default() }, theme: 0, count: 0 };
        for menu in 0..3u8 {
            let k = menu as usize;
            for (uw, uh) in [(704.0f32, 520.0f32), (572.0, 520.0), (284.0, 420.0)] {
                let mut last = 0.0;
                for size in [0.5f32, 0.75, 1.0, 1.25, 1.5] {
                    let z = zoom_of(&spec(menu, size), uw, uh);
                    assert!(z > 0.0 && z <= 1.0, "never larger than it is");
                    // (all of it in the picture, with the room round it)
                    let need = REACH[k] * size + ROUND[k];
                    assert!(need * z <= uw + 0.01 && (menu == 0 || need * z <= uh + 0.01), "menu {menu} at {size} in {uw} x {uh}");
                    assert!(size * z > last, "menu {menu}: {size} does not show larger than the size before");
                    last = size * z;
                }
            }
            // (and much larger than it was shown: one measure for the largest size, in a
            // panel 560 wide, was 0.51 for the toolbar and 0.68 and 0.65 for the rings)
            let was = [540.0 / 1060.0, 540.0 / 790.0, 540.0 / 830.0][k];
            let now = zoom_of(&spec(menu, 1.0), WIDE - 2.0 * PAD, 520.0);
            assert!(now >= was * 1.25, "menu {menu}: {now} against {was}");
        }
        assert_eq!(zoom_of(&spec(1, 1.0), 704.0, 532.0), 1.0, "a ring at 100 % is shown as large as it is");
    }

    /// What the panel shows is the capture overlay itself: the toolbar, or the ring of the
    /// kind chosen, at the size chosen, with the look chosen. And it is drawn by that overlay.
    #[test]
    fn the_picture_is_the_real_menu_of_the_kind_and_size_chosen() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for (menu, size) in [(0u8, 100u16), (1, 100), (2, 80), (1, 150), (0, 150), (2, 150)] {
            with(
                |c| (c.capture_menu, c.menu_size, c.menu_look, c.menu_grad) = (menu, size, menu % 2, menu == 1),
                || {
                    reset();
                    drawn(S);
                    // (once the menu has opened and rests)
                    let t0 = Instant::now();
                    while animating() && t0.elapsed().as_secs_f32() < 3.0 {
                        std::thread::sleep(std::time::Duration::from_millis(15));
                        drawn(S);
                    }
                    let (buf, lw, stage) = drawn(S);
                    STATE.with(|st| {
                        let st = st.borrow();
                        let sc = st.scene.as_ref().expect("a scene");
                        assert_eq!(sc.ov.ring.as_ref().map(|r| r.kind), [None, Some(radial::Kind::One), Some(radial::Kind::Two)][menu as usize]);
                        assert_eq!(sc.ov.layout().is_some(), menu == 0);
                        assert_eq!((sc.ov.look.size, sc.ov.look.halo, sc.ov.look.grad), (size as f32 / 100.0, menu % 2 == 1, menu == 1));
                        // (all of the menu is in the part of the picture that always shows,
                        // at its largest too)
                        let whole = sc.whole();
                        let top = (sc.h - sc.least) / 2 * sc.over;
                        let seen = R { l: 0, t: top, r: whole.r, b: top + sc.least * sc.over };
                        let ext = match &sc.ov.ring {
                            Some(_) => sc.ov.ring_extent().unwrap(),
                            None => sc.ov.layout().unwrap().rect,
                        };
                        assert!(ext.l >= seen.l && ext.t >= seen.t && ext.r <= seen.r && ext.b <= seen.b, "menu {menu} at {size} %: {ext:?} in {seen:?}");
                        // (the toolbar lies under its area, as in a capture with room for it)
                        assert!(menu != 0 || ext.w() > ext.h() * 4, "the toolbar at {size} % stands on end: {ext:?}");
                        // (and it fills it: more than half of its width, or of its height)
                        if size >= 100 {
                            assert!(ext.w() * 2 > seen.w() || ext.h() * 2 > seen.h(), "menu {menu} at {size} %: small in its picture, {ext:?} in {seen:?}");
                        }
                        // (the panel's picture is that overlay's own frame, solid)
                        let mut frame = vec![0u8; sc.ov.shot.px.len()];
                        sc.ov.compose(&mut frame, whole);
                        let mut small = Vec::new();
                        shrink(&frame, sc.w, sc.h, sc.over, &mut small);
                        small.chunks_exact_mut(4).for_each(|p| p[3] = 255);
                        let mid = R { l: stage.l + 12, t: stage.t + 12, r: stage.r - 12, b: stage.b - 12 };
                        let own = part(&small, sc.w, R { l: 12, t: st.crop + 12, r: sc.w - 12, b: st.crop + stage.h() - 12 });
                        assert!(part(&buf, lw, mid) == own, "menu {menu}: the panel shows something else than the overlay drew");
                    });
                },
            );
        }
        reset();
    }

    /// The picture is solid: no pixel of it lets the screen behind the panel's window show
    /// through (the overlay's own frame is dimmed in all four numbers of a pixel, and was
    /// laid in as it was). In every kind of menu, at a scale where it is drawn as it is and
    /// one where it is averaged down, at rest, while one picture fades into the next, while
    /// the pointer plays and while the countdown does; and its corners are still rounded.
    #[test]
    fn every_pixel_of_the_picture_is_solid() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let solid = |when: &str, s: f32| {
            let (buf, lw, stage) = drawn(s);
            let rad = (9.0 * s).ceil() as i32 + 3;
            for y in stage.t..stage.b {
                for x in stage.l..stage.r {
                    let corner = (x < stage.l + rad || x >= stage.r - rad) && (y < stage.t + rad || y >= stage.b - rad);
                    let a = buf[((y * lw + x) * 4 + 3) as usize];
                    assert!(corner || a == 255, "{when}, at scale {s}: the pixel at {x}, {y} of the picture lets {} of 255 through", 255 - a);
                }
            }
            // (the corners: rounded into the panel, whose own pixel shows at the very corner)
            let i = ((stage.t * lw + stage.l) * 4) as usize;
            let own = STATE.with(|st| st.borrow().chrome.as_ref().map(|(_, px)| px[i..i + 3].to_vec()).unwrap());
            assert!(own.iter().zip(&buf[i..i + 3]).all(|(a, b)| a.abs_diff(*b) <= 48), "{when}: the corner of the picture is not rounded");
        };
        for s in [1.0f32, 2.0] {
            for menu in 0..3u8 {
                with(
                    |c| (c.capture_menu, c.menu_size, c.menu_focus, c.countdown) = (menu, 100, 1, 0),
                    || {
                        reset();
                        solid("as it opens", s);
                        std::thread::sleep(std::time::Duration::from_millis(60));
                        solid("on its way", s);
                        // (one picture fades into the next)
                        crate::config::update(|c| c.menu_look = 1 - c.menu_look.min(1));
                        // (the frame of the change shows the picture as it was; the next makes it)
                        solid("the frame of a change", s);
                        solid("fading into another look", s);
                        assert!(STATE.with(|st| st.borrow().fade.is_some() || anim::reduced()));
                        std::thread::sleep(std::time::Duration::from_millis(40));
                        solid("half faded", s);
                        // (a play: the pointer goes round, the size grows, the countdown counts)
                        for o in [Opt::See, Opt::Size, Opt::Grad, Opt::Count] {
                            point(None, s);
                            point(Some(o), s);
                            for _ in 0..3 {
                                solid(&format!("menu {menu}, while {o:?} plays"), s);
                                std::thread::sleep(std::time::Duration::from_millis(30));
                            }
                        }
                        if crate::ui::overlay::DELAYS {
                            point(None, s);
                            point(Some(Opt::Count), s);
                            drawn(s);
                            // (as the picture is "taken again" and the menu fades back in)
                            STATE.with(|st| st.borrow_mut().scene.as_mut().unwrap().ov.count_age(3001.0));
                            for _ in 0..4 {
                                solid(&format!("menu {menu}, as the countdown ends"), s);
                                std::thread::sleep(std::time::Duration::from_millis(40));
                            }
                        }
                    },
                );
            }
        }
        reset();
    }

    /// While the size's slider is dragged the menu follows on the page as it is: nothing is
    /// built anew for a step, as long as the menu still fits. Let go, the menu is framed anew
    /// for its size, and one picture fades into the other.
    #[test]
    fn a_drag_of_the_size_builds_nothing_anew_until_it_is_let_go() {
        use crate::ui::settings::MENU_SLIDING_FOR_TESTS as held;
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // (whatever happens, no drag is left on show for the tests after this one)
        struct LetGo;
        impl Drop for LetGo {
            fn drop(&mut self) {
                crate::ui::settings::MENU_SLIDING_FOR_TESTS.store(0, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let _let_go = LetGo;
        let hold = |n: usize| held.store(n, std::sync::atomic::Ordering::SeqCst);
        with(
            |c| (c.capture_menu, c.menu_size) = (1, 100),
            || {
                // (other tests change the theme for a moment, and a picture in another theme
                // is built anew: what is seen is taken again then)
                let mut last = Ok(());
                for _ in 0..12 {
                    let th = theme();
                    last = (|| {
                        hold(0);
                        crate::config::update(|c| c.menu_size = 100);
                        reset();
                        drawn(S);
                        let zoom = || STATE.with(|st| st.borrow().scene.as_ref().map(|sc| (sc.zoom, sc.spec.look.size)).unwrap());
                        let (z0, _) = zoom();
                        // (smaller: it fits as it is shown, so the page stays)
                        for n in [95usize, 80, 60, 50] {
                            hold(n);
                            drawn(S);
                            if zoom() != (z0, n as f32 / 100.0) {
                                return Err(format!("a step of the drag to {n} % built the picture anew, or was not followed: {:?}", zoom()));
                            }
                        }
                        // (let go at 50 %: framed anew, larger, one picture fading into the other)
                        hold(0);
                        crate::config::update(|c| c.menu_size = 50);
                        drawn(S);
                        let (z1, size) = zoom();
                        if !(z1 >= z0 && size == 0.5) {
                            return Err(format!("let go at 50 %, the menu is shown {z1} of its size (it was {z0})"));
                        }
                        // (larger, up to the largest: followed at once, and always all in the picture)
                        for n in [70usize, 100, 125, 150] {
                            hold(n);
                            drawn(S);
                            let ok = STATE.with(|st| {
                                let st = st.borrow();
                                let sc = st.scene.as_ref().unwrap();
                                sc.spec.look.size == n as f32 / 100.0 && fits(&sc.spec, sc.zoom, sc.w as f32 / S, sc.least as f32 / S)
                            });
                            if !ok {
                                return Err(format!("at {n} % the menu is not followed, or not all in the picture"));
                            }
                        }
                        Ok(())
                    })();
                    if last.is_ok() && theme() == th {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(30));
                }
                hold(0);
                if let Err(what) = last {
                    panic!("{what}");
                }
            },
        );
        reset();
    }

    /// Every option of the Appearance tab shows in the panel at once when it is changed.
    #[test]
    fn every_option_changed_shows_in_the_picture() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        type Change = (&'static str, fn(&mut crate::config::Config));
        let changes: [Change; 10] = [
            ("the kind of menu", |c| c.capture_menu = 2),
            ("the look", |c| c.menu_look = 1),
            ("the size", |c| c.menu_size = 140),
            ("see-through", |c| c.menu_focus = 0),
            ("how solid the far side stays", |c| c.menu_far = 30),
            ("the favourite", |c| c.menu_fav = true),
            ("most used first", |c| c.menu_order = true),
            ("graduated sizes", |c| c.menu_grad = true),
            ("the names on the ring", |c| c.menu_labels = true),
            ("the shortcut in the middle", |c| c.menu_keys = true),
        ];
        let base = |c: &mut crate::config::Config| {
            (c.capture_menu, c.menu_look, c.menu_size, c.menu_focus, c.menu_far, c.menu_fav, c.menu_order, c.menu_grad, c.menu_labels, c.menu_keys) = (1, 0, 100, 1, 90, false, false, false, false, false)
        };
        // (the pointer rests on a command, so that the far side and the middle have something to show)
        let rested = || {
            STATE.with(|st| {
                let mut st = st.borrow_mut();
                (st.play, st.fade) = (None, None);
                let sc = st.scene.as_mut().unwrap();
                let p = sc.spot(Btn::Save);
                sc.ov.animate = false;
                sc.ov.mouse_move(p.0, p.1);
                st.dirty = true;
            });
            let (buf, lw, stage) = drawn(S);
            part(&buf, lw, stage)
        };
        with(base, || {
            // (other tests change the theme for a moment: what is seen is taken again then)
            let mut last = Ok(());
            for _ in 0..8 {
                let th = theme();
                last = (|| {
                    reset();
                    drawn(S);
                    let plain = rested();
                    for (what, change) in changes {
                        let saved = crate::config::get();
                        crate::config::update(|c| change(c));
                        // (made at the frame after the change)
                        drawn(S);
                        drawn(S);
                        let shows = STATE.with(|st| st.borrow().scene.as_ref().map(|sc| (sc.spec.menu, sc.spec.look)) == Some((Spec::now().menu, Spec::now().look)));
                        let differs = rested() != plain;
                        crate::config::update(|c| *c = saved.clone());
                        drawn(S);
                        drawn(S);
                        if !shows || !differs {
                            return Err(what);
                        }
                    }
                    Ok(())
                })();
                if last.is_ok() && theme() == th {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            if let Err(what) = last {
                panic!("{what} does not show in the panel");
            }
            // (the theme is part of what the picture is made from)
            let a = Spec::now();
            assert!(Spec { theme: (a.theme + 1) % 3, ..a }.changed(&a) == Some(Opt::Theme));
        });
        reset();
    }

    /// Pointing at an option plays it once and stops: frames are asked for meanwhile and no
    /// more after. With less motion asked for nothing plays.
    #[test]
    fn pointing_at_an_option_plays_it_once_and_then_nothing_moves() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        with(
            |c| (c.capture_menu, c.menu_focus, c.countdown) = (1, 1, 0),
            || {
                reset();
                drawn(S);
                // (the menu's own entrance is over)
                let settle = |most: f32| {
                    let t0 = Instant::now();
                    while animating() && t0.elapsed().as_secs_f32() < most {
                        std::thread::sleep(std::time::Duration::from_millis(12));
                        drawn(S);
                    }
                    !animating()
                };
                assert!(settle(2.0), "the picture never came to rest");
                let still = drawn(S);
                for o in [Opt::Menu, Opt::Look, Opt::See, Opt::Size, Opt::Grad, Opt::Keys] {
                    point(None, S);
                    point(Some(o), S);
                    assert!(animating(), "{o:?} does not play");
                    drawn(S);
                    std::thread::sleep(std::time::Duration::from_millis(120));
                    let (mid, lw, stage) = drawn(S);
                    assert!(part(&mid, lw, stage) != part(&still.0, still.1, still.2), "{o:?}: the picture does not move");
                    assert!(settle(4.0), "{o:?} never ends");
                    // (pointed at still: it does not start again)
                    point(Some(o), S);
                    assert!(!animating());
                }
                // The countdown: it counts for three seconds, bursts back, and the menu is there.
                if crate::ui::overlay::DELAYS {
                    point(None, S);
                    point(Some(Opt::Count), S);
                    drawn(S);
                    assert!(STATE.with(|st| st.borrow().scene.as_ref().unwrap().ov.count.as_ref().map(|c| (c.secs, c.style)) == Some((3, Style::Bang))));
                    STATE.with(|st| st.borrow_mut().scene.as_mut().unwrap().ov.count_age(3001.0));
                    drawn(S);
                    assert!(STATE.with(|st| st.borrow().scene.as_ref().unwrap().ov.count.is_some()), "the picture is taken again and the menu bursts back");
                    assert!(settle(3.0));
                    assert!(STATE.with(|st| { let st = st.borrow(); let sc = st.scene.as_ref().unwrap(); sc.ov.count.is_none() && sc.ov.ring_live() }));
                }
                // Less motion: stills only.
                for o in [Opt::Menu, Opt::Count, Opt::Grad, Opt::See] {
                    STATE.with(|st| {
                        let mut st = st.borrow_mut();
                        start_as(&mut st, o, true, S, true);
                        assert!(st.play.is_none() && st.fade.is_none(), "{o:?} plays with less motion asked for");
                    });
                }
            },
        );
        reset();
    }

    /// The pointer tries the menu in the panel: what it is on lights, a command's seconds open
    /// under it; a click is nobody's, and nothing reaches the settings.
    #[test]
    fn the_pointer_tries_the_menu_and_nothing_is_run() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        with(
            |c| c.capture_menu = 1,
            || {
                reset();
                let (_, _, stage) = drawn(S);
                // (the menu has opened and rests: until then what the pointer is on depends on
                // how far open it is, which is a matter of the clock; with room for a machine
                // busy with other tests)
                let t0 = Instant::now();
                while animating() && t0.elapsed().as_secs_f32() < 20.0 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    drawn(S);
                }
                assert!(!animating(), "the menu never came to rest");
                let before = serde_json::to_string(&crate::config::get()).unwrap();
                let spot = |b: Btn| {
                    STATE.with(|st| {
                        let st = st.borrow();
                        let sc = st.scene.as_ref().unwrap();
                        let p = sc.spot(b);
                        (stage.l + p.0 / sc.over, stage.t - st.crop + p.1 / sc.over)
                    })
                };
                let p = spot(Btn::Save);
                pointer(Some((p.0 - 3, p.1)));
                pointer(Some(p));
                assert!(animating());
                drawn(S);
                let lit = STATE.with(|st| {
                    let st = st.borrow();
                    let r = st.scene.as_ref().unwrap().ov.ring.as_ref().unwrap();
                    r.hover.and_then(|h| match h {
                        radial::Slot::Act(i) => Some(r.acts[i]),
                        _ => None,
                    })
                });
                assert_eq!(lit, Some(Btn::Save), "the command under the pointer lights");
                // (resting on Record opens its seconds, as in a capture)
                if crate::ui::overlay::DELAYS {
                    let p = spot(Btn::Record);
                    pointer(Some((p.0 - 2, p.1)));
                    pointer(Some(p));
                    // (until the seconds are open, with room for a machine busy with other
                    // tests: the rest before they open is a quarter of a second)
                    let open = || STATE.with(|st| st.borrow().scene.as_ref().unwrap().ov.chips_of() == Some(Btn::Record));
                    let t0 = Instant::now();
                    while !open() && t0.elapsed().as_secs_f32() < 30.0 {
                        std::thread::sleep(std::time::Duration::from_millis(15));
                        drawn(S);
                    }
                    assert!(STATE.with(|st| st.borrow().scene.as_ref().unwrap().ov.chips_of() == Some(Btn::Record)), "the seconds open under the pointer");
                }
                // (outside the picture, and gone: the menu is at rest again)
                pointer(Some((stage.l - 5, stage.t - 5)));
                pointer(None);
                drawn(S);
                assert!(STATE.with(|st| st.borrow().hand.is_none()));
                // (nothing was run, counted or written)
                assert!(STATE.with(|st| st.borrow().scene.as_ref().unwrap().ov.count.is_none()));
                assert_eq!(serde_json::to_string(&crate::config::get()).unwrap(), before);
            },
        );
        reset();
    }

    /// A change is made at the frame after it: the frame of the change keeps the picture as
    /// it was (the Settings window shows the change in it alone) and asks for the next, which
    /// makes the new picture with the change's own clock, so the fade runs as it did.
    #[test]
    fn a_change_is_made_at_the_frame_after_it() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        with(
            |c| (c.capture_menu, c.menu_look, c.menu_focus) = (1, 0, 1),
            || {
                reset();
                let (lw, lh) = window(420.0, crate::ui::settings::H, S);
                let mut buf = vec![0u8; (lw * lh * 4) as usize];
                draw(&mut buf, lw, lh, S, true, 420.0, 600.0, None);
                let t0 = Instant::now();
                while animating() && t0.elapsed().as_secs_f32() < 20.0 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    draw(&mut buf, lw, lh, S, true, 420.0, 600.0, None);
                }
                draw(&mut buf, lw, lh, S, true, 420.0, 600.0, None);
                let before = buf.clone();
                let spec = || STATE.with(|st| st.borrow().scene.as_ref().map(|sc| sc.spec.look.halo));
                assert_eq!(spec(), Some(false));
                crate::config::update(|c| c.menu_look = 1);
                let changed = draw(&mut buf, lw, lh, S, true, 420.0, 600.0, None);
                assert!(!changed && buf == before, "the frame of the change drew the preview");
                assert!(animating(), "no frame is asked for after the change");
                let asked = STATE.with(|st| st.borrow().later).expect("the change is waiting");
                std::thread::sleep(std::time::Duration::from_millis(30));
                draw(&mut buf, lw, lh, S, true, 420.0, 600.0, None);
                assert_eq!(spec(), Some(true), "the next frame did not make the new picture");
                if !anim::reduced() {
                    assert_eq!(STATE.with(|st| st.borrow().fade.as_ref().map(|f| f.1)), Some(asked), "the fade does not run from the change");
                }
            },
        );
        reset();
    }

    /// The picture's bed, filled only where it shows, is pixel for pixel the bed filled whole
    /// there: everywhere but under the picture between its corners. And the picture is blended
    /// into no more rows of it at its corners than are filled.
    #[test]
    fn the_bed_is_filled_where_it_shows_as_it_was_filled_whole() {
        for s in [1.0f32, 1.25, 2.0] {
            for (w, hh) in [(420.0f32, 600.0f32), (NARROW, 380.5), (533.0, 47.0 + HEAD)] {
                for right in [true, false] {
                    let (lw, lh) = window(w, crate::ui::settings::H, s);
                    let (_, stage) = stage_rect(w, hh, s, right);
                    let base: Vec<u8> = (0..lw * lh * 4).map(|i| if i % 4 == 3 { 230 } else { (i % 211) as u8 }).collect();
                    let (mut part, mut whole) = (base.clone(), base.clone());
                    bed(&mut part, lw, lh, stage, s);
                    BED_WHOLE.with(|b| b.set(true));
                    bed(&mut whole, lw, lh, stage, s);
                    BED_WHOLE.with(|b| b.set(false));
                    let n = bed_rows(s);
                    assert!((9.0 * s).ceil() as i32 + 2 <= n, "the corners the picture is blended into are filled");
                    for y in 0..lh {
                        for x in 0..lw {
                            let under = x >= stage.l && x < stage.r && y >= stage.t + n && y < stage.b - n;
                            let i = ((y * lw + x) * 4) as usize;
                            assert!(under || part[i..i + 4] == whole[i..i + 4], "scale {s}, {w} x {hh}, right {right}: the pixel at {x}, {y}");
                        }
                    }
                }
            }
        }
    }

    /// The panel slides out for the Appearance tab and back; with less motion it is there or
    /// gone at once.
    #[test]
    fn the_panel_slides_out_and_back() {
        reset();
        assert_eq!(shown(false), 0.0);
        let a = shown(true);
        assert!(a < 0.5, "it begins at the window's edge: {a}");
        std::thread::sleep(std::time::Duration::from_millis((SLIDE * 1000.0) as u64 + 40));
        assert_eq!(shown(true), 1.0);
        assert!(shown(false) > 0.5);
        reset();
        assert_eq!(shown_as(true, true), 1.0, "with less motion it is there at once");
        assert_eq!(shown_as(false, true), 0.0);
        reset();
    }

    /// How long a frame of the panel takes at 200 % beside a Settings window on a 4K screen:
    /// a ring opening, the pointer going round it, the countdown, the size growing. For 120
    /// frames a second each must be under 8.3 ms.
    /// (`cargo test --release live_frame_time -- --ignored --nocapture`)
    #[test]
    #[ignore]
    fn live_frame_time() {
        let s = 2.0f32;
        let (lw, lh) = window(WIDE, crate::ui::settings::H, s);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        for menu in [0u8, 1, 2] {
            for size in [100u16, 150] {
                with(
                    |c| (c.capture_menu, c.menu_size, c.menu_focus, c.menu_grad, c.countdown) = (menu, size, 1, true, 0),
                    || {
                        reset();
                        draw(&mut buf, lw, lh, s, true, WIDE, crate::ui::settings::H, None);
                        for o in [Opt::Menu, Opt::See, Opt::Size, Opt::Count, Opt::Grad] {
                            point(None, s);
                            point(Some(o), s);
                            let mut times = Vec::new();
                            let t0 = Instant::now();
                            while animating() && t0.elapsed().as_secs_f32() < if o == Opt::Count { 4.2 } else { 2.5 } {
                                let t = Instant::now();
                                draw(&mut buf, lw, lh, s, true, WIDE, crate::ui::settings::H, None);
                                times.push(t.elapsed().as_secs_f64() * 1000.0);
                                std::thread::sleep(std::time::Duration::from_millis(4));
                            }
                            times.sort_by(|a, b| a.total_cmp(b));
                            if times.is_empty() {
                                continue;
                            }
                            // (the first frame of a play builds its overlay: told apart)
                            eprintln!("menu {menu} at {size} %, {o:?}: {} frames, median {:.1} ms, 95th {:.1} ms, worst {:.1} ms", times.len(), times[times.len() / 2], times[times.len() * 95 / 100], times[times.len() - 1]);
                        }
                    },
                );
            }
        }
        reset();
    }
}
