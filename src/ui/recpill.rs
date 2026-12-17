//! What shows while a recording runs: a red frame around the area and a small control with a
//! clock, pause and stop. Here is how they are drawn; their windows are the platform's.

use crate::draw::*;
use crate::text::{self, Font};
use tiny_skia::PixmapMut;

// The stop control, in design units.
pub const PW: f32 = 172.0;
pub const PH: f32 = 40.0;
pub const PM: f32 = 14.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Button {
    Pause,
    Stop,
    /// A sound of the recording (0 the computer's, 1 the microphone): a click mutes it for this
    /// recording, another brings it back.
    Sound(u8),
}

/// How much longer the control is for each sound it records: its button, an icon and four
/// bars of its level (the equalizer).
pub const SND_W: f32 = 44.0;
/// Where the first sound's button has its middle, in units from the control's left edge (after
/// the dot and the clock).
const SND_X: f32 = 110.0;

/// The sounds of the recording that runs, for its control: which there are, how loud each is
/// now and whether it is muted for this recording. The system's sound capture tells it what
/// it hears (`heard`); the control reads it.
pub struct Sounds {
    on: [AtomicBool; 2],
    level: [AtomicU32; 2],
    at: [AtomicU64; 2],
    pub muted: [AtomicBool; 2],
}

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

pub static SOUNDS: Sounds = Sounds::new();

/// Milliseconds on a clock of the program's own, for how old a level is.
fn ms() -> u64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

impl Sounds {
    pub const fn new() -> Sounds {
        Sounds {
            on: [AtomicBool::new(false), AtomicBool::new(false)],
            level: [AtomicU32::new(0), AtomicU32::new(0)],
            at: [AtomicU64::new(0), AtomicU64::new(0)],
            muted: [AtomicBool::new(false), AtomicBool::new(false)],
        }
    }

    /// A recording begins with these sounds (none: its control is as it was), none muted.
    pub fn reset(&self, on: [bool; 2]) {
        for i in 0..2 {
            self.on[i].store(on[i], Ordering::SeqCst);
            self.muted[i].store(false, Ordering::SeqCst);
            self.level[i].store(0, Ordering::Relaxed);
        }
    }

    /// The loudest sample (0 to 1) of what sound `i` just gave.
    pub fn heard(&self, i: usize, peak: f32) {
        self.level[i].store(peak.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        self.at[i].store(ms(), Ordering::Relaxed);
    }

    /// How loud sound `i` is now, 0 to 1: nothing once it has given nothing for a moment (the
    /// computer's sound gives no packets while nothing plays).
    pub fn level(&self, i: usize) -> f32 {
        if ms().saturating_sub(self.at[i].load(Ordering::Relaxed)) > 200 {
            return 0.0;
        }
        f32::from_bits(self.level[i].load(Ordering::Relaxed))
    }

    pub fn is_muted(&self, i: usize) -> bool {
        self.muted[i].load(Ordering::SeqCst)
    }

    /// Mutes sound `i` for this recording, or brings it back.
    pub fn toggle_mute(&self, i: usize) {
        self.muted[i].fetch_xor(true, Ordering::SeqCst);
    }

    /// The sounds the control shows, in their order.
    pub fn shown(&self) -> Vec<u8> {
        (0..2u8).filter(|i| self.on[*i as usize].load(Ordering::SeqCst)).collect()
    }
}

/// How long the control is, in units, with `n` sounds.
pub fn width(n: usize) -> f32 {
    PW + n as f32 * SND_W
}

/// How long the control of the recording that runs is (its sounds counted).
pub fn pill_w() -> f32 {
    width(SOUNDS.shown().len())
}

/// The button under a mouse position (window pixels, x only: the control is one row).
pub fn button_at(px: i32, scale: f32) -> Option<Button> {
    button_among(px, scale, &SOUNDS.shown())
}

/// The same, with `shown` the sounds the control has.
fn button_among(px: i32, scale: f32, shown: &[u8]) -> Option<Button> {
    let x = (px as f32 - (PM * scale).round()) / scale;
    let pw = width(shown.len());
    if (x - (pw - 20.0)).abs() <= 16.0 {
        Some(Button::Stop)
    } else if (x - (pw - 54.0)).abs() <= 16.0 {
        Some(Button::Pause)
    } else {
        shown.iter().enumerate().find(|(k, _)| (x - (SND_X + *k as f32 * SND_W)).abs() <= SND_W / 2.0 - 3.0).map(|(_, i)| Button::Sound(*i))
    }
}

/// The button under a mouse position (window pixels, both axes): within the round button's
/// 14 units, and `HIT_SLACK` more, up and down as well as across, so that a click in the
/// see-through margin around the capsule (its shadow) is no Stop. (`button_at` looks at x only.)
pub fn button_at_xy(px: i32, py: i32, scale: f32) -> Option<Button> {
    let y = (py as f32 - (PM * scale).round()) / scale;
    if (y - PH / 2.0).abs() > 14.0 + HIT_SLACK {
        return None;
    }
    button_at(px, scale)
}

/// How far outside a round button of the control a click still counts, in units.
pub const HIT_SLACK: f32 = 2.0;

/// The red frame just outside the recorded area of w x h pixels, in a buffer that is `g`
/// pixels larger on every side.
pub fn render_frame(buf: &mut [u8], lw: i32, lh: i32, g: i32, w: i32, h: i32, s: f32) {
    buf.fill(0);
    if let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) {
        let bw = (2.0 * s).round().max(2.0);
        let (o, fw, fh) = (g as f32 - bw, w as f32 + 2.0 * bw, h as f32 + 2.0 * bw);
        fill_rect(&mut pm, o, o, fw, bw, RED, 255);
        fill_rect(&mut pm, o, o + fh - bw, fw, bw, RED, 255);
        fill_rect(&mut pm, o, o + bw, bw, fh - 2.0 * bw, RED, 255);
        fill_rect(&mut pm, o + fw - bw, o + bw, bw, fh - 2.0 * bw, RED, 255);
    }
}

/// The body of such a control: a glass capsule `pw` units long and `PH` high with its soft
/// shadow, `o` pixels in from the window's corner. (Scrolling by hand has the same: ui/hand.rs.)
pub fn capsule(pm: &mut PixmapMut, o: f32, pw: f32, s: f32) {
    for i in (1..=8).rev() {
        let g = i as f32 * 1.5 * s;
        let f = 1.0 - i as f32 / 9.0;
        fill_rrect(pm, o - g, o - g + 3.0 * s, pw * s + 2.0 * g, PH * s + 2.0 * g, PH * s / 2.0 + g, 0x000000, (16.0 * f * f).round().max(1.0) as u8);
    }
    fill_rrect(pm, o, o, pw * s, PH * s, PH * s / 2.0, glass_rgb(), 240);
    stroke_rrect(pm, o, o, pw * s, PH * s, PH * s / 2.0, 1.0, layer(), la(40));
}

/// How the control looks beyond what it says: how far the Pause / Play glyph has crossed to the
/// one of the state it is in now (0: still the other, 1: there), and how lit each round button
/// is (Pause, then Stop: 0 to 1 with the pointer on it, up to 1.5 held down, `anim::lit`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub swap: f32,
    pub lit: [f32; 2],
    /// How lit each sound's button is (the computer's, the microphone), as `lit`.
    pub sound_lit: [f32; 2],
    /// How high each sound's bars stand, 0 to 1 (its level, eased), and the moment they are
    /// drawn at (seconds: the four bars of one sound move a little apart).
    pub bars: [f32; 2],
    pub t: f32,
}

impl Look {
    /// At rest: the glyph of the state it is in, and the button the pointer is on lit.
    pub fn at_rest(hover: Option<Button>) -> Look {
        let on = |b: Button| (hover == Some(b)) as u8 as f32;
        Look { swap: 1.0, lit: [on(Button::Pause), on(Button::Stop)], sound_lit: [on(Button::Sound(0)), on(Button::Sound(1))], bars: [0.0; 2], t: 0.0 }
    }
}

/// How high the four bars of a sound stand, 0 to 1 each, at `level` (0 to 1) and moment `t`:
/// the level as the ear hears it, each bar a share of it that sways a little on its own; a
/// floor of their own so that a quiet sound still shows its four.
pub fn bar_heights(level: f32, t: f32) -> [f32; 4] {
    const SHARE: [f32; 4] = [0.62, 1.0, 0.8, 0.5];
    let l = level.clamp(0.0, 1.0).sqrt();
    let mut h = [0.0; 4];
    for (i, v) in h.iter_mut().enumerate() {
        let sway = 0.8 + 0.2 * (t * 9.0 + i as f32 * 1.9).sin();
        *v = (0.14 + 0.86 * l * SHARE[i] * sway).clamp(0.14, 1.0);
    }
    h
}

/// How long the Pause and Play glyphs take to cross over when the recording is paused or goes
/// on (the state and the clock change at once; DESIGN: hover and small changes, 90 ms). Not
/// `anim::SWAP_S`, the 180 ms of a whole page's content crossing over: a glyph is a small change.
pub const GLYPH_S: f32 = crate::ui::anim::HOVER_IN;

/// The control: `secs` of recorded time, a dot that blinks, the two buttons; or "Saving…"
/// once it was stopped.
pub fn render(buf: &mut [u8], lw: i32, lh: i32, s: f32, secs: u64, paused: bool, blink: bool, stopping: bool, hover: Option<Button>) {
    render_with(buf, lw, lh, s, secs, paused, blink, stopping, Look::at_rest(hover));
}

/// An icon `a` of the way there (0 to 1): the icon drawn on its own, then laid on.
fn icon_a(pm: &mut PixmapMut, icon: Icon, cx: f32, cy: f32, size: f32, rgb: u32, a: f32) {
    if a >= 0.999 {
        draw_icon(pm, icon, cx, cy, size, rgb);
        return;
    }
    if a <= 0.004 {
        return;
    }
    let n = (size.ceil() as u32 + 4).max(4);
    let Some(mut tmp) = tiny_skia::Pixmap::new(n, n) else { return };
    draw_icon(&mut tmp.as_mut(), icon, n as f32 / 2.0, n as f32 / 2.0, size, rgb);
    let paint = tiny_skia::PixmapPaint { opacity: a, ..Default::default() };
    pm.draw_pixmap((cx - n as f32 / 2.0).round() as i32, (cy - n as f32 / 2.0).round() as i32, tmp.as_ref(), &paint, tiny_skia::Transform::identity(), None);
}

/// The control as `render` draws it, with its glyph crossing over and its buttons lit as `look`
/// says.
pub fn render_with(buf: &mut [u8], lw: i32, lh: i32, s: f32, secs: u64, paused: bool, blink: bool, stopping: bool, look: Look) {
    let label = if stopping { "Saving…".to_string() } else { format!("{:02}:{:02}", secs / 60, secs % 60) };
    buf.fill(0);
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        // (the control starts on a whole pixel at every scaling, so its edge stays sharp)
        let o = (PM * s).round();
        let u = |v: f32| o + v * s;
        let shown = SOUNDS.shown();
        let pw = width(shown.len());
        capsule(&mut pm, o, pw, s);
        if !stopping {
            // A blinking red dot while it records, a steady amber one while it is paused.
            if paused {
                fill_circle(&mut pm, u(20.0), u(PH / 2.0), 5.0 * s, 0xf3c969, 255);
            } else {
                // (with less motion it does not blink: steady red)
                fill_circle(&mut pm, u(20.0), u(PH / 2.0), 5.0 * s, RED, if blink || crate::ui::anim::reduced() { 255 } else { 90 });
            }
            // Each sound: its icon and four bars of how loud it is; muted, struck through and
            // flat. (Pointed at, the glowing tile of the rest of Skyshot, blue.)
            for (k, i) in shown.iter().enumerate() {
                let (cx, cy) = (u(SND_X + k as f32 * SND_W), u(PH / 2.0));
                let lit = look.sound_lit[*i as usize];
                hover_tile(&mut pm, cx - (SND_W / 2.0 - 4.0) * s, cy - 14.0 * s, (SND_W - 8.0) * s, 28.0 * s, 14.0 * s, lit, false, true, s);
                let off = SOUNDS.is_muted(*i as usize);
                let icon = match (i, off) {
                    (0, false) => Icon::Speaker,
                    (0, true) => Icon::SpeakerOff,
                    (_, false) => Icon::Mic,
                    _ => Icon::MicOff,
                };
                let ink_s = if lit > 0.5 { lit_ink(false) } else if off { muted() } else { ink() };
                draw_icon(&mut pm, icon, cx - 7.0 * s, cy, 15.0 * s, ink_s);
                let hs = if off { [0.14; 4] } else { bar_heights(look.bars[*i as usize], look.t) };
                for (j, hgt) in hs.iter().enumerate() {
                    let bh = (12.0 * hgt).max(2.0) * s;
                    let bx = cx + (3.5 + j as f32 * 3.5) * s;
                    fill_rrect(&mut pm, bx, cy - bh / 2.0, 2.0 * s, bh, 1.0 * s, if off { muted() } else { ACCENT }, 255);
                }
            }
            let [pause, stop] = look.lit;
            let (cx, cy) = (u(pw - 54.0), u(PH / 2.0));
            // (pointed at: the round glowing tile of the rest of Skyshot, red on Stop; held
            // down: firmer still until it is let go)
            fill_circle(&mut pm, cx, cy, 14.0 * s, layer(), la(32));
            hover_tile(&mut pm, cx - 14.0 * s, cy - 14.0 * s, 28.0 * s, 28.0 * s, 14.0 * s, pause, false, true, s);
            let ink_p = if pause > 0.5 { lit_ink(false) } else { ink() };
            // (paused or going on: the old glyph gives way to the new one, in place)
            let swap = look.swap.clamp(0.0, 1.0);
            let (now, was) = if paused { (Icon::Play, Icon::Pause) } else { (Icon::Pause, Icon::Play) };
            icon_a(&mut pm, was, cx, cy, 17.0 * s, ink_p, 1.0 - swap);
            icon_a(&mut pm, now, cx, cy, 17.0 * s, ink_p, swap);
            let (cx, cy) = (u(pw - 20.0), u(PH / 2.0));
            hover_tile(&mut pm, cx - 14.0 * s, cy - 14.0 * s, 28.0 * s, 28.0 * s, 14.0 * s, stop, true, true, s);
            fill_circle(&mut pm, cx, cy, 14.0 * s, RED, (215.0 + 40.0 * stop.min(1.0)) as u8);
            // (held down: the deeper red of a button that ends something)
            if stop > 1.0 {
                fill_circle(&mut pm, cx, cy, 14.0 * s, RED_FILL, ((stop - 1.0) * 2.0 * 200.0).min(200.0) as u8);
            }
            draw_icon(&mut pm, Icon::Stop, cx, cy, 17.0 * s, 0xffffff);
        }
    }
    let (tw, th) = text::measure(&label, Font::Strong, s);
    let o = (PM * s).round();
    // "Saving…" sits in the middle; the time sits beside the red dot.
    let tx = if stopping { o + (pill_w() * s - tw as f32) / 2.0 } else { o + 34.0 * s };
    text::draw(buf, lw, lh, tx.round() as i32, (o + PH * s / 2.0).round() as i32 - th / 2, &label, Font::Strong, ink(), 255, s);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With sounds the control is longer by a button for each, between the clock and Pause:
    /// a click on one is that sound (to mute it), Pause and Stop stay at the right end; a quiet
    /// sound still shows its four bars, a loud one fills them; without sounds nothing moved.
    #[test]
    fn the_sounds_have_their_buttons_and_bars() {
        let s = 1.5;
        let o = (PM * s).round();
        let px = |v: f32| (o + v * s).round() as i32;
        // (a control of its own, not the one of the recording: the tests run side by side)
        let snd = Sounds::new();
        assert_eq!(width(snd.shown().len()), PW);
        assert_eq!(button_among(px(PW - 54.0), s, &snd.shown()), Some(Button::Pause));
        snd.reset([true, true]);
        let pw = width(snd.shown().len());
        assert_eq!(pw, PW + 2.0 * SND_W);
        assert_eq!(button_among(px(SND_X), s, &snd.shown()), Some(Button::Sound(0)));
        assert_eq!(button_among(px(SND_X + SND_W), s, &snd.shown()), Some(Button::Sound(1)));
        assert_eq!(button_among(px(pw - 54.0), s, &snd.shown()), Some(Button::Pause));
        assert_eq!(button_among(px(pw - 20.0), s, &snd.shown()), Some(Button::Stop));
        // (only the microphone: it takes the first place)
        snd.reset([false, true]);
        assert_eq!(button_among(px(SND_X), s, &snd.shown()), Some(Button::Sound(1)));
        assert!(!snd.is_muted(1));
        snd.toggle_mute(1);
        assert!(snd.is_muted(1));
        snd.reset([false, false]);
        assert!(!snd.is_muted(1), "a new recording begins with nothing muted");
        // (the bars: a floor for silence, higher with more sound, never past full)
        let quiet = bar_heights(0.0, 0.3);
        let loud = bar_heights(1.0, 0.3);
        assert!(quiet.iter().all(|h| (*h - 0.14).abs() < 1e-6));
        assert!(loud.iter().zip(&quiet).all(|(l, q)| l > q) && loud.iter().all(|h| *h <= 1.0));
        // (a level not heard again for a moment falls to nothing: loopback is silent then)
        snd.heard(0, 0.8);
        assert!(snd.level(0) > 0.7);
    }

    /// A click counts on Pause or Stop only on the round button, not anywhere in its column:
    /// above or below it, in the capsule's shadow, it is nothing.
    #[test]
    fn a_click_hits_the_round_buttons_only_where_they_are() {
        for s in [1.0f32, 1.5, 2.0] {
            let o = (PM * s).round();
            let px = |v: f32| (o + v * s).round() as i32;
            let (stop, pause, mid) = (px(PW - 20.0), px(PW - 54.0), px(PH / 2.0));
            assert!(button_at_xy(stop, mid, s) == Some(Button::Stop), "{s}");
            assert!(button_at_xy(pause, mid, s) == Some(Button::Pause), "{s}");
            // (on the button's edge: still it)
            assert!(button_at_xy(stop, px(PH / 2.0 + 14.0), s) == Some(Button::Stop), "{s}");
            // (in the shadow above and below the capsule, at the same x: nothing)
            assert!(button_at_xy(stop, px(-6.0), s).is_none(), "{s}");
            assert!(button_at_xy(stop, px(PH + 6.0), s).is_none(), "{s}");
            assert!(button_at_xy(pause, (o - 10.0 * s) as i32, s).is_none(), "{s}");
        }
    }

    /// Paused or going on, the glyph crosses over in place: at the start of the way it is
    /// still the old one, at its end the new one; the rest of the control is the same picture.
    #[test]
    fn the_pause_glyph_crosses_to_play_and_a_held_button_is_firmer() {
        let s = 1.5;
        let (w, h) = (((PW + 2.0 * PM) * s).round() as i32, ((PH + 2.0 * PM) * s).round() as i32);
        let pic = |paused: bool, look: Look| {
            let mut b = vec![0u8; (w * h * 4) as usize];
            render_with(&mut b, w, h, s, 5, paused, true, false, look);
            b
        };
        // (the glyph's square, round Pause)
        let o = (PM * s).round();
        let (cx, cy) = ((o + (PW - 54.0) * s) as i32, (o + PH / 2.0 * s) as i32);
        let glyph = |b: &[u8]| -> Vec<u8> {
            let r = (9.0 * s) as i32;
            (cy - r..cy + r).flat_map(|y| (cx - r..cx + r).flat_map(move |x| { let k = ((y * w + x) * 4) as usize; [k, k + 1, k + 2] })).map(|k| b[k]).collect()
        };
        let rest = Look::at_rest(None);
        // just paused: still the Pause glyph; then Play
        assert_eq!(glyph(&pic(true, Look { swap: 0.0, ..rest })), glyph(&pic(false, rest)));
        assert_eq!(glyph(&pic(true, rest)), glyph(&pic(true, Look { swap: 1.0, ..rest })));
        let half = glyph(&pic(true, Look { swap: 0.5, ..rest }));
        assert!(half != glyph(&pic(true, rest)) && half != glyph(&pic(false, rest)), "half way is neither");
        // the old picture of a control at rest is unchanged
        let mut a = vec![0u8; (w * h * 4) as usize];
        render(&mut a, w, h, s, 5, false, true, false, Some(Button::Stop));
        assert!(a == pic(false, Look::at_rest(Some(Button::Stop))));
        // held down: the tile under Pause is firmer than with the pointer only on it
        let sum = |b: &[u8]| glyph(b).iter().map(|v| *v as u64).sum::<u64>();
        let on = pic(false, Look { lit: [1.0, 0.0], ..rest });
        let held = pic(false, Look { lit: [crate::ui::anim::lit(1.0, 1.0), 0.0], ..rest });
        assert!(sum(&held) != sum(&on), "pressed looks like pointed at");
    }
}
