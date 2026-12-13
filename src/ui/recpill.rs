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

/// The control: `secs` of recorded time, a dot that blinks, the two buttons; or "Saving…"
/// once it was stopped.
pub fn render(buf: &mut [u8], lw: i32, lh: i32, s: f32, secs: u64, paused: bool, blink: bool, stopping: bool, hover: Option<Button>) {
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
                fill_circle(&mut pm, u(20.0), u(PH / 2.0), 5.0 * s, RED, if blink { 255 } else { 90 });
            }
            let (cx, cy) = (u(PW - 54.0), u(PH / 2.0));
            // (pointed at: the round glowing tile of the rest of Skyshot, red on Stop)
            fill_circle(&mut pm, cx, cy, 14.0 * s, layer(), la(32));
            if hover == Some(Button::Pause) {
                hover_tile(&mut pm, cx - 14.0 * s, cy - 14.0 * s, 28.0 * s, 28.0 * s, 14.0 * s, 1.0, false, true, s);
            }
            draw_icon(&mut pm, if paused { Icon::Play } else { Icon::Pause }, cx, cy, 17.0 * s, if hover == Some(Button::Pause) { lit_ink(false) } else { ink() });
            let (cx, cy) = (u(PW - 20.0), u(PH / 2.0));
            if hover == Some(Button::Stop) {
                hover_tile(&mut pm, cx - 14.0 * s, cy - 14.0 * s, 28.0 * s, 28.0 * s, 14.0 * s, 1.0, true, true, s);
            }
            fill_circle(&mut pm, cx, cy, 14.0 * s, RED, if hover == Some(Button::Stop) { 255 } else { 215 });
            draw_icon(&mut pm, Icon::Stop, cx, cy, 17.0 * s, 0xffffff);
        }
    }
    let (tw, th) = text::measure(&label, Font::Strong, s);
    let o = (PM * s).round();
    // "Saving…" sits in the middle; the time sits beside the red dot.
    let tx = if stopping { o + (PW * s - tw as f32) / 2.0 } else { o + 34.0 * s };
    text::draw(buf, lw, lh, tx.round() as i32, (o + PH * s / 2.0).round() as i32 - th / 2, &label, Font::Strong, ink(), 255, s);
}
