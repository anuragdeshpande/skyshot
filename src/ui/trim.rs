//! The window that trims a recording: the picture at the handle last moved, a track with two
//! handles (where the film is to begin and to end), what will be kept, and Save. A handle
//! stands only where a cut can fall without encoding the film again (trim.rs). Here is how
//! the window is measured, driven and drawn; the window itself is each system's own.

use crate::draw::*;
use crate::glass;
use crate::text::{self, Font};
use crate::trim::{self, Clip};
use tiny_skia::{Pixmap, PixmapMut, PixmapPaint, Transform};

/// The window, in design units.
pub const W: f32 = 560.0;
/// Room around it for its shadow.
pub const M: f32 = 34.0;
const P: f32 = 16.0;
const HEAD_H: f32 = 44.0;
const TRACK_H: f32 = 34.0;
const FOOT_H: f32 = 62.0;
/// How high the picture may be.
const PIC_MAX: f32 = 300.0;
const PIC_MIN: f32 = 120.0;
/// How wide a handle is, and how wide it is for the mouse.
const GRIP: f32 = 8.0;
const REACH: f32 = 22.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    /// The handle where the film is to begin, and the one where it is to end.
    Start,
    End,
    /// The track between and beside them: a press moves the nearer handle there.
    Track,
    Save,
    Cancel,
    Close,
    /// Plays the part that is kept, from the start handle to the end one (and stops it).
    Play,
}

/// What the window is doing.
#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Ready,
    /// The trimmed film is being written.
    Saving,
    /// It could not be written.
    Failed,
}

pub struct View {
    /// The recording's file name, as the title shows it.
    pub name: String,
    pub clip: Clip,
    /// Every moment the film may begin at (`Clip::stops`): the start handle stands on these.
    pub stops: Vec<u64>,
    /// Every moment the film may end at: the end handle stands on these. A film can end
    /// after any of its pictures, so for an MP4 these are many more than `stops`
    /// (`with_ends`); without them, the same as `stops`.
    pub ends: Vec<u64>,
    pub start_ms: u64,
    pub end_ms: u64,
    /// The handle moved last: the picture shows the film at it, and the arrow keys move it.
    pub active: Item,
    pub hover: Option<Item>,
    /// The handle the mouse holds.
    pub drag: Option<Item>,
    pub state: State,
    /// The film is playing: the moment shown now (the picture follows, and a line on the
    /// track shows where it is).
    pub playing: Option<u64>,
    /// How lit each button of the foot is: its hover fades in and out, a press shows firmer
    /// (W15). A host tells it when a button goes down (`lit.press`) and up (`lit.release`).
    pub lit: crate::ui::lit::Lit<Item>,
    /// The window gives frames while a button's light changes (`animating`); without, it is
    /// lit or not at once.
    pub animate: bool,
}

impl View {
    pub fn new(name: &str, clip: Clip) -> View {
        let stops = clip.stops();
        let end_ms = clip.len_ms;
        let ends = stops.clone();
        View { name: name.to_string(), clip, stops, ends, start_ms: 0, end_ms, active: Item::Start, hover: None, drag: None, state: State::Ready, playing: None, lit: crate::ui::lit::Lit::new(), animate: false }
    }

    /// A button's light is still on its way: the window asks for frames.
    pub fn animating(&self) -> bool {
        self.lit.busy(self.animate)
    }

    /// Says where the film may end: the start of each of its pictures, in milliseconds (the
    /// film's own end is always one more). An MP4 can be cut after any picture without being
    /// encoded again; only its beginning needs a key frame.
    pub fn with_ends(mut self, frames: &[u64]) -> View {
        let mut v: Vec<u64> = frames.iter().copied().filter(|k| *k > 0 && *k < self.clip.len_ms).collect();
        v.push(self.clip.len_ms);
        v.sort_unstable();
        v.dedup();
        self.ends = v;
        self
    }

    /// The moment the picture shows: where the active handle stands. (At the end handle, the
    /// last picture that is kept: the one just before it.)
    pub fn shown_ms(&self) -> u64 {
        if let Some(at) = self.playing {
            return at;
        }
        match self.active {
            Item::End => self.end_ms.saturating_sub(1),
            _ => self.start_ms,
        }
    }

    /// Whether anything would be cut away.
    pub fn changed(&self) -> bool {
        self.start_ms > 0 || self.end_ms < self.clip.len_ms
    }

    /// How high the picture's part of the window is, in design units.
    pub fn pic_h(&self) -> f32 {
        ((W - 2.0 * P) * self.clip.h.max(1) as f32 / self.clip.w.max(1) as f32).clamp(PIC_MIN, PIC_MAX)
    }

    /// The window's height, in design units.
    pub fn height(&self) -> f32 {
        HEAD_H + self.pic_h() + 14.0 + TRACK_H + FOOT_H
    }

    /// The track, as [x, y, w, h] in design units: a moment's place along it is `x_at`.
    pub fn track(&self) -> [f32; 4] {
        [P + GRIP, HEAD_H + self.pic_h() + 14.0, W - 2.0 * (P + GRIP), TRACK_H]
    }

    pub fn x_at(&self, ms: u64) -> f32 {
        let [x, _, w, _] = self.track();
        x + w * (ms.min(self.clip.len_ms) as f32 / self.clip.len_ms.max(1) as f32)
    }

    pub fn ms_at(&self, x: f32) -> u64 {
        let [tx, _, w, _] = self.track();
        (((x - tx) / w).clamp(0.0, 1.0) as f64 * self.clip.len_ms as f64).round() as u64
    }

    /// Every part the mouse can take, as (item, [x, y, w, h]) in design units; the first that
    /// holds a point is the one meant.
    pub fn items(&self) -> Vec<(Item, [f32; 4])> {
        let h = self.height();
        let [tx, ty, tw, th] = self.track();
        let (sx, ex) = (self.x_at(self.start_ms), self.x_at(self.end_ms));
        // (two handles close together: each keeps the half on its own side)
        let mid = (sx + ex) / 2.0;
        let by = h - FOOT_H + (FOOT_H - 32.0) / 2.0 + 4.0;
        vec![
            (Item::Close, [W - P - 26.0, (HEAD_H - 26.0) / 2.0, 26.0, 26.0]),
            (Item::Save, [W - P - 116.0, by, 116.0, 32.0]),
            (Item::Cancel, [W - P - 116.0 - 8.0 - 84.0, by, 84.0, 32.0]),
            (Item::Play, [P, by, 32.0, 32.0]),
            (Item::Start, [sx - REACH, ty - 4.0, (REACH + (mid - sx).min(REACH)).max(REACH), th + 8.0]),
            (Item::End, [ex - (ex - mid).min(REACH), ty - 4.0, (REACH + (ex - mid).min(REACH)).max(REACH), th + 8.0]),
            (Item::Track, [tx - GRIP, ty - 4.0, tw + 2.0 * GRIP, th + 8.0]),
        ]
    }

    pub fn item_at(&self, x: f32, y: f32) -> Option<Item> {
        self.items().into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }

    /// Whether (x, y) is on the title strip, where the window is moved by.
    pub fn on_title(&self, x: f32, y: f32) -> bool {
        (0.0..W).contains(&x) && (0.0..HEAD_H).contains(&y) && self.item_at(x, y).is_none()
    }

    /// Puts a handle on the stop nearest to `ms`; the two never meet: the film keeps at least
    /// the span between two stops. True when it moved.
    pub fn set(&mut self, which: Item, ms: u64) -> bool {
        let at = trim::snap(ms, if which == Item::End { &self.ends } else { &self.stops });
        let before = (self.start_ms, self.end_ms);
        match which {
            Item::Start => {
                let last = self.stops.iter().copied().filter(|k| *k < self.end_ms).max().unwrap_or(0);
                self.start_ms = at.min(last);
            }
            Item::End => {
                let first = self.ends.iter().copied().filter(|k| *k > self.start_ms).min().unwrap_or(self.clip.len_ms);
                self.end_ms = at.max(first);
            }
            _ => return false,
        }
        self.active = which;
        before != (self.start_ms, self.end_ms)
    }

    /// The mouse went down at (x, y) on `item`: a handle is taken hold of; on the track the
    /// nearer handle goes there, and is held.
    pub fn press(&mut self, item: Item, x: f32) -> bool {
        if self.state == State::Saving {
            return false;
        }
        let which = match item {
            Item::Start | Item::End => item,
            Item::Track => {
                let ms = self.ms_at(x);
                if ms.abs_diff(self.start_ms) <= ms.abs_diff(self.end_ms) {
                    Item::Start
                } else {
                    Item::End
                }
            }
            _ => return false,
        };
        self.drag = Some(which);
        self.active = which;
        if item == Item::Track {
            self.set(which, self.ms_at(x));
        }
        true
    }

    /// The mouse moved to `x` while it holds a handle. True when the handle moved.
    pub fn dragged(&mut self, x: f32) -> bool {
        match self.drag {
            Some(which) => self.set(which, self.ms_at(x)),
            None => false,
        }
    }

    /// Play pressed (or Space): plays the part kept from its beginning, or stops it. True when
    /// it plays now. (Nothing plays while the trimmed film is written.)
    pub fn toggle_play(&mut self) -> bool {
        if self.playing.is_some() || self.state == State::Saving {
            self.playing = None;
            return false;
        }
        self.playing = Some(self.start_ms);
        true
    }

    /// The film has come to `ms` while playing.
    pub fn played_to(&mut self, ms: u64) {
        if self.playing.is_some() {
            self.playing = Some(ms.clamp(self.start_ms, self.end_ms));
        }
    }

    /// An arrow key: the active handle goes one stop back or on. True when it moved.
    pub fn step(&mut self, on: bool) -> bool {
        if self.state == State::Saving {
            return false;
        }
        let at = if self.active == Item::End { self.end_ms } else { self.start_ms };
        let list = if self.active == Item::End { &self.ends } else { &self.stops };
        let to = if on { list.iter().copied().find(|k| *k > at) } else { list.iter().copied().rev().find(|k| *k < at) };
        match to {
            Some(to) => self.set(if self.active == Item::End { Item::End } else { Item::Start }, to),
            None => false,
        }
    }

    /// What the line under the track says.
    pub fn says(&self) -> String {
        match self.state {
            State::Saving => "Saving the trimmed recording…".to_string(),
            // (the button beside it says what to do next: "Try again")
            State::Failed => "Couldn't save the clip".to_string(),
            State::Ready if !self.changed() => format!("Drag the handles to choose what to keep · {}", trim::length(self.clip.len_ms)),
            State::Ready => format!("{} to {} · keeps {} of {}", trim::clock(self.start_ms), trim::clock(self.end_ms), trim::length(self.end_ms - self.start_ms), trim::length(self.clip.len_ms)),
        }
    }
}

/// How large the film's picture is drawn in the window, in pixels at scale `s`: as large as
/// fits its part.
pub fn fit(v: &View, s: f32) -> (u32, u32) {
    let (room_w, room_h) = ((W - 2.0 * P) * s, v.pic_h() * s);
    let k = (room_w / v.clip.w.max(1) as f32).min(room_h / v.clip.h.max(1) as f32);
    (((v.clip.w as f32 * k).round() as u32).max(1), ((v.clip.h as f32 * k).round() as u32).max(1))
}

/// A picture of the film made as large as the window shows it.
pub fn small(v: &View, img: &crate::output::Image, s: f32) -> Option<Pixmap> {
    let full = crate::ui::pin::prepare(img)?;
    let (w, h) = fit(v, s);
    let mut out = Pixmap::new(w, h)?;
    let paint = PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..PixmapPaint::default() };
    out.draw_pixmap(0, 0, full.as_ref(), &paint, Transform::from_scale(w as f32 / img.w.max(1) as f32, h as f32 / img.h.max(1) as f32), None);
    Some(out)
}

/// Draws the window into a premultiplied BGRA buffer of lw x lh pixels (the window and the
/// room for its shadow). `bd` is the blurred screen behind it, `pic` the film's picture at
/// `View::shown_ms` (from `small`), when there is one yet.
pub fn draw(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, bd: Option<&Pixmap>, pic: Option<&Pixmap>) {
    buf.fill(0);
    let o = (M * s).round();
    let u = |x: f32| o + x * s;
    let h = v.height();
    let mut labels: Vec<(String, f32, f32, Font, u32)> = Vec::new();
    let th = |f: Font| text::measure("Ag", f, s).1 as f32 / s;
    let tw = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        glass::panel(&mut pm, bd, o, o, W * s, (h * s).round(), 14.0 * s, s, 132);

        // The title: what the window does, and the file it does it to.
        let title = "Trim recording";
        labels.push((title.to_string(), P, (HEAD_H - th(Font::Strong)) / 2.0, Font::Strong, ink()));
        let room = W - 2.0 * P - 26.0 - tw(title, Font::Strong) - 22.0;
        let name = crate::ui::panel::fit_end(&v.name, room, Font::Small, s);
        labels.push((name, P + tw(title, Font::Strong) + 10.0, (HEAD_H - th(Font::Small)) / 2.0 + 1.0, Font::Small, muted()));

        // The picture, in the middle of its part, on a dark ground.
        let (px0, py0, pw0, ph0) = (u(P).round(), u(HEAD_H).round(), ((W - 2.0 * P) * s).round(), (v.pic_h() * s).round());
        fill_rrect(&mut pm, px0, py0, pw0, ph0, 8.0 * s, 0x000000, 120);
        if let Some(pic) = pic {
            let (pw, ph) = (pic.width() as f32, pic.height() as f32);
            let (x, y) = ((px0 + (pw0 - pw) / 2.0).round(), (py0 + (ph0 - ph) / 2.0).round());
            pm.draw_pixmap(x as i32, y as i32, pic.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
        stroke_rrect(&mut pm, px0, py0, pw0, ph0, 8.0 * s, 1.0, layer(), la(30));
        // (which moment the picture is: in its bottom corner)
        let at = trim::clock(v.shown_ms());
        let (cw, ch) = (tw(&at, Font::Small) + 14.0, 22.0);
        let (cx, cy) = (P + 8.0, HEAD_H + v.pic_h() - ch - 8.0);
        fill_rrect(&mut pm, u(cx), u(cy), cw * s, ch * s, 6.0 * s, 0x000000, 150);
        labels.push((at, cx + 7.0, cy + (ch - th(Font::Small)) / 2.0, Font::Small, 0xffffff));

        // The track: the whole film dim, the part kept bright between the two handles.
        let [tx, ty, tw_, t_h] = v.track();
        let (sx, ex) = (v.x_at(v.start_ms), v.x_at(v.end_ms));
        fill_rrect(&mut pm, u(tx - GRIP), u(ty), (tw_ + 2.0 * GRIP) * s, t_h * s, 8.0 * s, layer(), la(22));
        // (a thin mark at every stop, when they are not too many to tell apart)
        if v.stops.len() as f32 * 4.0 <= tw_ {
            for k in &v.stops {
                fill_rect(&mut pm, u(v.x_at(*k)).round(), u(ty + t_h - 7.0), 1.0, 4.0 * s, layer(), la(46));
            }
        }
        fill_rrect(&mut pm, u(sx - GRIP), u(ty), (ex - sx + 2.0 * GRIP) * s, t_h * s, 8.0 * s, ACCENT, 70);
        stroke_rrect(&mut pm, u(sx - GRIP), u(ty), (ex - sx + 2.0 * GRIP) * s, t_h * s, 8.0 * s, (2.0 * s).round(), ACCENT, 255);
        for (which, x) in [(Item::Start, sx - GRIP), (Item::End, ex)] {
            let hot = v.hover == Some(which) || v.drag == Some(which);
            fill_rrect(&mut pm, u(x), u(ty), GRIP * s, t_h * s, 3.0 * s, ACCENT, 255);
            if hot || (v.active == which && v.drag.is_none()) {
                fill_rrect(&mut pm, u(x), u(ty), GRIP * s, t_h * s, 3.0 * s, 0xffffff, if hot { 90 } else { 40 });
            }
            fill_rrect(&mut pm, u(x + GRIP / 2.0 - 1.0), u(ty + t_h / 2.0 - 6.0), 2.0 * s, 12.0 * s, 1.0 * s, 0xffffff, 230);
        }
        // (while it plays: where it is, a white line across the track)
        if let Some(at) = v.playing {
            let x = v.x_at(at);
            fill_rrect(&mut pm, u(x - 1.0), u(ty - 3.0), 2.0 * s, (t_h + 6.0) * s, 1.0 * s, 0xffffff, 240);
        }

        // The foot: what will be kept, and the buttons.
        fill_rect(&mut pm, u(0.0) + 1.0, u(h - FOOT_H + 8.0).round(), W * s - 2.0, 1.0, layer(), la(18));
        v.lit.see(v.hover.filter(|i| matches!(i, Item::Close | Item::Save | Item::Play | Item::Cancel)), v.animate);
        for (item, [x, y, w, bh]) in v.items() {
            let hot = v.hover == Some(item);
            // (how lit its tile is: the hover as far as it has faded, firmer while pressed)
            let lit = v.lit.tile(item, v.animate);
            match item {
                Item::Close => {
                    hover_tile(&mut pm, u(x), u(y), w * s, bh * s, 7.0 * s, lit, true, true, s);
                    draw_icon(&mut pm, Icon::Close, u(x + w / 2.0), u(y + bh / 2.0), crate::draw::CLOSE_GLYPH * s, crate::draw::close_ink(hot));
                }
                Item::Save => {
                    let can = v.state != State::Saving;
                    let t = if v.state == State::Failed { "Try again" } else { "Save trimmed" };
                    if can {
                        hover_tile(&mut pm, u(x), u(y), w * s, bh * s, 7.0 * s, lit, false, true, s);
                    }
                    fill_rrect(&mut pm, u(x), u(y), w * s, bh * s, 7.0 * s, ACCENT_FILL, if can { 255 } else { 110 });
                    if can {
                        fill_rrect(&mut pm, u(x), u(y), w * s, bh * s, 7.0 * s, 0xffffff, (FILL_LIT as f32 * lit.min(1.0)) as u8);
                    }
                    labels.push((t.to_string(), x + (w - tw(t, Font::Small)) / 2.0, y + (bh - th(Font::Small)) / 2.0, Font::Small, 0xffffff));
                }
                Item::Play => {
                    fill_rrect(&mut pm, u(x), u(y), w * s, bh * s, 16.0 * s, layer(), la(18));
                    stroke_rrect(&mut pm, u(x), u(y), w * s, bh * s, 16.0 * s, 1.0, layer(), la(20));
                    hover_tile(&mut pm, u(x), u(y), w * s, bh * s, 16.0 * s, lit, false, true, s);
                    let icon = if v.playing.is_some() { Icon::Pause } else { Icon::Play };
                    draw_icon(&mut pm, icon, u(x + w / 2.0), u(y + bh / 2.0), 14.0 * s, ink());
                }
                Item::Cancel => {
                    let t = "Cancel";
                    fill_rrect(&mut pm, u(x), u(y), w * s, bh * s, 7.0 * s, layer(), la(18));
                    stroke_rrect(&mut pm, u(x), u(y), w * s, bh * s, 7.0 * s, 1.0, layer(), la(20));
                    hover_tile(&mut pm, u(x), u(y), w * s, bh * s, 7.0 * s, lit, false, true, s);
                    labels.push((t.to_string(), x + (w - tw(t, Font::Small)) / 2.0, y + (bh - th(Font::Small)) / 2.0, Font::Small, ink()));
                }
                _ => {}
            }
        }
        let says = v.says();
        let room = W - 2.0 * P - 116.0 - 8.0 - 84.0 - 14.0 - 42.0;
        // (said in full: what does not fit beside the buttons takes a second line; what went
        // wrong in the one colour and with the one icon of every failure)
        let failed = v.state == State::Failed;
        let lead = if failed { 20.0 } else { 0.0 };
        let lines = crate::ui::panel::wrap(&says, room - lead, Font::Small, s, 2);
        let by = h - FOOT_H + (FOOT_H - 32.0) / 2.0 + 4.0;
        let step = th(Font::Small) + 1.0;
        let top = by + (32.0 - step * lines.len() as f32 + 1.0) / 2.0;
        if failed {
            draw_icon(&mut pm, Icon::Warn, u(P + 42.0 + 7.0), u(by + 16.0), 14.0 * s, warn());
        }
        for (i, l) in lines.into_iter().enumerate() {
            labels.push((l, P + 42.0 + lead, top + i as f32 * step, Font::Small, if failed { warn() } else { soft() }));
        }
    }
    for (t, x, y, font, rgb) in labels {
        text::draw(buf, lw, lh, (o + x * s).round() as i32, (o + y * s).round() as i32, &t, font, rgb, 255, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        // (ten seconds, a key every second, and a last half second)
        View::new("Recording 1.mp4", Clip { len_ms: 10_500, w: 1280, h: 720, keys: (0..=10).map(|i| i * 1000).collect() })
    }

    #[test]
    fn the_window_opens_with_the_whole_film_kept() {
        let v = view();
        assert_eq!((v.start_ms, v.end_ms), (0, 10_500));
        assert!(!v.changed());
        assert_eq!(v.shown_ms(), 0);
        assert!(v.says().contains("10.5 s"));
    }

    #[test]
    fn every_part_is_hit_where_it_is_drawn_and_lies_in_the_window() {
        let mut v = view();
        v.set(Item::Start, 3_000);
        v.set(Item::End, 7_000);
        let h = v.height();
        for (item, r) in v.items() {
            assert!(r[0] >= -1.0 && r[0] + r[2] <= W + 1.0 && r[1] >= 0.0 && r[1] + r[3] <= h, "{item:?} {r:?} in {W} x {h}");
        }
        let [_, ty, _, t_h] = v.track();
        let y = ty + t_h / 2.0;
        assert_eq!(v.item_at(v.x_at(3_000) - 4.0, y), Some(Item::Start));
        assert_eq!(v.item_at(v.x_at(7_000) + 4.0, y), Some(Item::End));
        assert_eq!(v.item_at(v.x_at(5_000), y), Some(Item::Track));
        assert_eq!(v.item_at(v.x_at(500), y), Some(Item::Track));
        for which in [Item::Save, Item::Cancel, Item::Close] {
            let r = v.items().into_iter().find(|(i, _)| *i == which).unwrap().1;
            assert_eq!(v.item_at(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), Some(which));
        }
        assert!(v.on_title(100.0, 10.0) && !v.on_title(100.0, HEAD_H + 5.0));
        let close = v.items().into_iter().find(|(i, _)| *i == Item::Close).unwrap().1;
        assert!(!v.on_title(close[0] + 5.0, close[1] + 5.0));
    }

    #[test]
    fn two_handles_close_together_can_each_still_be_taken() {
        let mut v = view();
        v.set(Item::Start, 5_000);
        v.set(Item::End, 6_000);
        let [_, ty, _, t_h] = v.track();
        let y = ty + t_h / 2.0;
        assert_eq!(v.item_at(v.x_at(5_000) - 6.0, y), Some(Item::Start));
        assert_eq!(v.item_at(v.x_at(6_000) + 6.0, y), Some(Item::End));
        // (between them: each keeps its own side)
        assert_eq!(v.item_at(v.x_at(5_000) + 10.0, y), Some(Item::Start));
        assert_eq!(v.item_at(v.x_at(6_000) - 10.0, y), Some(Item::End));
        // (one stop apart at the very end of a long film: still two handles)
        let mut v = View::new("long.mp4", Clip { len_ms: 600_000, w: 1280, h: 720, keys: (0..600).map(|i| i * 1000).collect() });
        v.set(Item::Start, 300_000);
        v.set(Item::End, 301_000);
        assert_eq!(v.item_at(v.x_at(300_000) - 5.0, y), Some(Item::Start));
        assert_eq!(v.item_at(v.x_at(301_000) + 5.0, y), Some(Item::End));
    }

    #[test]
    fn a_handle_stands_only_on_stops_and_the_two_never_meet() {
        let mut v = view();
        assert!(v.set(Item::Start, 3_400));
        assert_eq!(v.start_ms, 3_000);
        assert!(v.set(Item::End, 6_600));
        assert_eq!(v.end_ms, 7_000);
        assert!(v.changed());
        // (the start pushed past the end stops one stop before it; and the other way round)
        v.set(Item::Start, 9_900);
        assert_eq!(v.start_ms, 6_000);
        v.set(Item::End, 0);
        assert_eq!(v.end_ms, 7_000);
        // (the end may stand on the film's own end, which is not a key)
        v.set(Item::End, 10_400);
        assert_eq!(v.end_ms, 10_500);
        // (nothing but a handle is set)
        assert!(!v.set(Item::Save, 0));
    }

    #[test]
    fn the_end_may_stand_after_any_picture_and_the_start_only_on_a_key() {
        // (thirty pictures a second, a key every second)
        let frames: Vec<u64> = (0..315).map(|i| i * 100 / 3).collect();
        let mut v = view().with_ends(&frames);
        assert_eq!(v.ends.first(), Some(&33));
        assert_eq!(v.ends.last(), Some(&10_500));
        assert!(v.ends.windows(2).all(|w| w[0] < w[1]));
        // (the end: the picture nearest to where it is put)
        v.set(Item::End, 6_440);
        assert_eq!(v.end_ms, 6_433);
        // (the start: still the key)
        v.set(Item::Start, 3_400);
        assert_eq!(v.start_ms, 3_000);
        // (the end cannot come down to the start: one picture stays)
        v.set(Item::End, 0);
        assert_eq!(v.end_ms, 3_033);
        // (and the start cannot pass it: the key before the end)
        v.set(Item::End, 3_500);
        v.set(Item::Start, 9_000);
        assert_eq!(v.start_ms, 3_000);
        // (the arrow keys move the end one picture, the start one key)
        v.set(Item::End, 6_433);
        assert!(v.step(true));
        assert_eq!(v.end_ms, 6_466);
        assert!(v.step(false) && v.step(false));
        assert_eq!(v.end_ms, 6_400);
        v.active = Item::Start;
        assert!(v.step(true));
        assert_eq!(v.start_ms, 4_000);
        // (without them the end stands on the same stops as the start)
        let plain = view();
        assert_eq!(plain.ends, plain.stops);
    }

    #[test]
    fn the_mouse_drags_a_handle_and_a_press_on_the_track_brings_the_nearer_one() {
        let mut v = view();
        assert!(v.press(Item::Track, v.x_at(2_200)));
        assert_eq!((v.drag, v.start_ms, v.end_ms), (Some(Item::Start), 2_000, 10_500));
        assert!(v.dragged(v.x_at(4_000)));
        assert_eq!(v.start_ms, 4_000);
        assert!(!v.dragged(v.x_at(4_100)), "a move within one stop moved it");
        v.drag = None;
        assert!(v.press(Item::Track, v.x_at(9_100)));
        assert_eq!((v.drag, v.end_ms), (Some(Item::End), 9_000));
        assert_eq!(v.shown_ms(), 8_999);
        v.drag = None;
        assert!(!v.dragged(v.x_at(1_000)));
        // (far outside the track: the ends)
        v.press(Item::Start, 0.0);
        v.dragged(-500.0);
        assert_eq!(v.start_ms, 0);
        assert!(!v.press(Item::Save, 0.0));
    }

    #[test]
    fn the_arrow_keys_move_the_active_handle_one_stop() {
        let mut v = view();
        assert!(v.step(true));
        assert_eq!(v.start_ms, 1_000);
        assert!(v.step(false));
        assert!(!v.step(false), "it went before the beginning");
        v.set(Item::End, 10_500);
        assert!(!v.step(true), "it went past the end");
        assert!(v.step(false));
        assert_eq!(v.end_ms, 10_000);
        // (while it is saved nothing moves)
        v.state = State::Saving;
        assert!(!v.step(false) && !v.press(Item::Start, 0.0));
    }

    #[test]
    fn play_plays_the_part_kept_and_stops_again() {
        let mut v = view();
        v.set(Item::Start, 2_000);
        v.set(Item::End, 6_000);
        assert!(v.toggle_play());
        assert_eq!(v.shown_ms(), 2_000);
        v.played_to(4_500);
        assert_eq!(v.shown_ms(), 4_500);
        // (never shown beyond the part kept)
        v.played_to(9_000);
        assert_eq!(v.playing, Some(6_000));
        assert!(!v.toggle_play());
        assert_eq!(v.shown_ms(), 6_000 - 1);
        // (when it is not playing, a moment told changes nothing)
        v.played_to(3_000);
        assert_eq!(v.playing, None);
        // (nothing plays while the film is written)
        v.state = State::Saving;
        assert!(!v.toggle_play());
        // (the button is in the foot, at its left, clear of the others)
        let v = view();
        let r = v.items().into_iter().find(|(i, _)| *i == Item::Play).unwrap().1;
        assert_eq!(v.item_at(r[0] + 16.0, r[1] + 16.0), Some(Item::Play));
        assert!(r[1] > v.track()[1] + v.track()[3]);
    }

    #[test]
    fn the_line_says_what_is_kept() {
        let mut v = view();
        v.set(Item::Start, 2_000);
        v.set(Item::End, 6_000);
        assert_eq!(v.says(), "0:02.0 to 0:06.0 · keeps 4.0 s of 10.5 s");
        v.state = State::Saving;
        assert!(v.says().starts_with("Saving"));
        v.state = State::Failed;
        assert_eq!(v.says(), "Couldn't save the clip");
    }

    #[test]
    fn the_picture_fits_its_part_for_any_shape_of_film() {
        for (w, h) in [(1920u32, 1080u32), (400, 1800), (3000, 120), (64, 64), (1, 1)] {
            let v = View::new("a.gif", Clip { len_ms: 1000, w, h, keys: vec![0] });
            assert!((PIC_MIN..=PIC_MAX).contains(&v.pic_h()));
            for s in [1.0f32, 1.5, 2.0] {
                let (fw, fh) = fit(&v, s);
                assert!(fw as f32 <= (W - 2.0 * P) * s + 1.0 && fh as f32 <= v.pic_h() * s + 1.0, "{w}x{h}: {fw}x{fh}");
                assert!(fw >= 1 && fh >= 1);
            }
        }
    }

    #[test]
    fn the_window_is_drawn_whole_in_every_state() {
        for s in [1.0f32, 1.5, 2.0] {
            let mut v = view();
            v.set(Item::Start, 2_000);
            v.set(Item::End, 8_000);
            let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((v.height() + 2.0 * M) * s).round() as i32);
            let img = crate::output::Image { w: 64, h: 36, px: [40u8, 90, 200, 255].repeat(64 * 36) };
            let pic = small(&v, &img, s);
            for state in [State::Ready, State::Saving, State::Failed] {
                v.state = state;
                let mut buf = vec![0u8; (lw * lh * 4) as usize];
                draw(&mut buf, lw, lh, s, &v, None, pic.as_ref());
                // (something is drawn in the window, and nothing in the far corner of its shadow room)
                let at = |x: i32, y: i32| buf[((y * lw + x) * 4 + 3) as usize];
                assert!(at(lw / 2, lh / 2) > 200);
                assert_eq!(at(1, 1), 0);
                // (the picture shows: its colour in the middle of its part)
                let (cx, cy) = (lw / 2, ((M + HEAD_H + v.pic_h() / 2.0) * s) as i32);
                let i = ((cy * lw + cx) * 4) as usize;
                assert!(buf[i + 2] > 150 && buf[i] < 90, "the picture is not there: {:?}", &buf[i..i + 4]);
            }
        }
    }
}
