//! What shows while a recording runs: a red frame around the area and a small control with a
//! clock, pause and stop. Here is how they are drawn; their windows are the platform's.

use crate::draw::*;
use crate::text::{self, Font};
use tiny_skia::PixmapMut;

// The stop control, in design units.
pub const PW: f32 = 172.0;
pub const PH: f32 = 40.0;
pub const PM: f32 = 14.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Button {
    Pause,
    Stop,
}

/// The button under a mouse position (window pixels, x only: the control is one row).
pub fn button_at(px: i32, scale: f32) -> Option<Button> {
    let x = (px as f32 - (PM * scale).round()) / scale;
    if (x - (PW - 20.0)).abs() <= 16.0 {
        Some(Button::Stop)
    } else if (x - (PW - 54.0)).abs() <= 16.0 {
        Some(Button::Pause)
    } else {
        None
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
}

impl Look {
    /// At rest: the glyph of the state it is in, and the button the pointer is on lit.
    pub fn at_rest(hover: Option<Button>) -> Look {
        Look { swap: 1.0, lit: [(hover == Some(Button::Pause)) as u8 as f32, (hover == Some(Button::Stop)) as u8 as f32] }
    }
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
        capsule(&mut pm, o, PW, s);
        if !stopping {
            // A blinking red dot while it records, a steady amber one while it is paused.
            if paused {
                fill_circle(&mut pm, u(20.0), u(PH / 2.0), 5.0 * s, 0xf3c969, 255);
            } else {
                // (with less motion it does not blink: steady red)
                fill_circle(&mut pm, u(20.0), u(PH / 2.0), 5.0 * s, RED, if blink || crate::ui::anim::reduced() { 255 } else { 90 });
            }
            let [pause, stop] = look.lit;
            let (cx, cy) = (u(PW - 54.0), u(PH / 2.0));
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
            let (cx, cy) = (u(PW - 20.0), u(PH / 2.0));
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
    let tx = if stopping { o + (PW * s - tw as f32) / 2.0 } else { o + 34.0 * s };
    text::draw(buf, lw, lh, tx.round() as i32, (o + PH * s / 2.0).round() as i32 - th / 2, &label, Font::Strong, ink(), 255, s);
}

#[cfg(test)]
mod tests {
    use super::*;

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
