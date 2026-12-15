//! Skyshot's own small notes ("Screenshot saved"), in the same glass as the rest, instead of
//! system notifications. Here is how one is measured and drawn; its window is the platform's.

use crate::draw::*;
use crate::glass;
use crate::text::{self, Font};
use tiny_skia::{Pixmap, PixmapMut};

pub const M: f32 = 34.0; // room around the note for its shadow
pub const H: f32 = 52.0;
pub const FADE_IN: u128 = 140;
pub const FADE_OUT: u128 = 240;

/// The text cut to fit in `max` pixels. A path keeps its end, with an ellipsis in front (the
/// file's name matters most); a sentence keeps its start, with an ellipsis after it.
pub fn fit(t: &str, max: i32, s: f32) -> String {
    if text::measure(t, Font::Small, s).0 <= max {
        return t.to_string();
    }
    let chars: Vec<char> = t.chars().collect();
    let path = t.contains('\\') || t.starts_with('/') || t.starts_with('~');
    for keep in (1..chars.len()).rev() {
        let cut: String = if path {
            std::iter::once('…').chain(chars[chars.len() - keep..].iter().copied()).collect()
        } else {
            chars[..keep].iter().collect::<String>().trim_end().to_string() + "…"
        };
        if text::measure(&cut, Font::Small, s).0 <= max {
            return cut;
        }
    }
    String::new()
}

/// The detail line cut to fit, and the note's width in design units: as wide as its text,
/// within reason.
#[allow(dead_code)]
pub fn measure(title: &str, detail: &str, s: f32) -> (String, f32) {
    measure_with(title, detail, None, s)
}

/// The same for a note with a button at its right end (`action` is what the button says:
/// "Trim" on the note of a saved recording).
pub fn measure_with(title: &str, detail: &str, action: Option<&str>, s: f32) -> (String, f32) {
    let detail = fit(detail, (380.0 * s) as i32, s);
    let tw = text::measure(title, Font::Strong, s).0.max(text::measure(&detail, Font::Small, s).0) as f32 / s;
    let button = action.map(|a| 10.0 + action_w(a, s)).unwrap_or(0.0);
    (detail, 56.0 + tw + 18.0 + button)
}

fn action_w(action: &str, s: f32) -> f32 {
    text::measure(action, Font::Small, s).0 as f32 / s + 28.0
}

/// Where the button of a note `w` design units wide is, as [x, y, w, h] in design units from
/// the note's top left corner.
pub fn action_rect(w: f32, action: &str, s: f32) -> [f32; 4] {
    let bw = action_w(action, s);
    [w - 12.0 - bw, (H - 30.0) / 2.0, bw, 30.0]
}

/// Whether (x, y), in design units from the note's top left corner, is on its button.
pub fn on_action(w: f32, action: &str, s: f32, x: f32, y: f32) -> bool {
    let r = action_rect(w, action, s);
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

/// How long a note with a button stays, in milliseconds: long enough to reach it.
pub const ACTION_HOLD_MS: u128 = 7000;

/// How long the note stays, in milliseconds: longer text stays longer.
pub fn hold_ms(detail: &str) -> u128 {
    2400 + (detail.chars().count() as u128).min(120) * 35
}

/// How far into its time a note with a button is, `e` milliseconds after it appeared, while
/// the pointer is on it (`on`): held whole (its time starts again where it became whole), so
/// that a pointer that rests on it, moving or not, keeps it; where it is not, `e`.
pub fn held_at(e: u128, on: bool) -> u128 {
    if on && e > FADE_IN { FADE_IN } else { e }
}

/// How see-through the note is `e` milliseconds after it appeared (0 to 255); None once it
/// is over.
pub fn alpha_at(e: u128, hold: u128) -> Option<u8> {
    if e < FADE_IN {
        Some((e * 255 / FADE_IN) as u8)
    } else if e < FADE_IN + hold {
        Some(255)
    } else if e < FADE_IN + hold + FADE_OUT {
        Some((255 - (e - FADE_IN - hold) * 255 / FADE_OUT) as u8)
    } else {
        None
    }
}

/// Draws the note into a premultiplied BGRA buffer of lw x lh pixels; the note itself is
/// pw x ph pixels with room for its shadow around it. `good` gives it the green tick (a file
/// was saved, something was copied); otherwise it is a blue "i".
#[allow(dead_code)]
pub fn render(buf: &mut [u8], lw: i32, lh: i32, s: f32, title: &str, detail: &str, bd: Option<&Pixmap>, pw: i32, ph: i32, good: bool) {
    render_with(buf, lw, lh, s, title, detail, bd, pw, ph, good, None)
}

/// The same with a button at the note's right end: what it says, and whether the pointer is
/// on it.
#[allow(clippy::too_many_arguments)]
pub fn render_with(buf: &mut [u8], lw: i32, lh: i32, s: f32, title: &str, detail: &str, bd: Option<&Pixmap>, pw: i32, ph: i32, good: bool, action: Option<(&str, bool)>) {
    buf.fill(0);
    let o = (M * s).round();
    if let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) {
        glass::panel(&mut pm, bd, o, o, pw as f32, ph as f32, 14.0 * s, s * 0.8, 150);
        // A tinted tile with a tick, as the icon tiles in the panel.
        let (tx, ty, ts) = (o + 12.0 * s, o + (H - 30.0) / 2.0 * s, 30.0 * s);
        let tint = if good { 0x7fd9a4 } else { 0x7dacff };
        fill_rrect(&mut pm, tx, ty, ts, ts, 8.0 * s, tint, 46);
        stroke_rrect(&mut pm, tx, ty, ts, ts, 8.0 * s, 1.0, tint, 60);
        let icon = if good { Icon::Check } else { Icon::Info };
        draw_icon(&mut pm, icon, tx + ts / 2.0, ty + ts / 2.0, 18.0 * s, tint);
        if let Some((a, hot)) = action {
            let [x, y, w, h] = action_rect(pw as f32 / s, a, s);
            fill_rrect(&mut pm, o + x * s, o + y * s, w * s, h * s, 7.0 * s, ACCENT_FILL, 255);
            if hot {
                fill_rrect(&mut pm, o + x * s, o + y * s, w * s, h * s, 7.0 * s, 0xffffff, FILL_LIT);
            }
        }
    }
    if let Some((a, _)) = action {
        let [x, y, w, h] = action_rect(pw as f32 / s, a, s);
        let (aw, ah) = text::measure(a, Font::Small, s);
        text::draw(buf, lw, lh, (o + (x + w / 2.0) * s - aw as f32 / 2.0).round() as i32, (o + (y + h / 2.0) * s - ah as f32 / 2.0).round() as i32, a, Font::Small, 0xffffff, 255, s);
    }
    let th = text::measure("Ag", Font::Strong, s).1;
    let sh = text::measure("Ag", Font::Small, s).1;
    let tx = (o + 54.0 * s).round() as i32;
    if detail.is_empty() {
        text::draw(buf, lw, lh, tx, (o + H * s / 2.0) as i32 - th / 2, title, Font::Strong, ink(), 255, s);
    } else {
        let top = (o + (H * s - (th + sh) as f32) / 2.0).round() as i32;
        text::draw(buf, lw, lh, tx, top, title, Font::Strong, ink(), 255, s);
        text::draw(buf, lw, lh, tx, top + th, detail, Font::Small, muted(), 255, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_keeps_its_end_and_a_sentence_its_start() {
        for s in [1.0f32, 1.5, 2.0] {
            let max = (380.0 * s) as i32;
            let long_path = format!("C:\\Users\\{}\\Videos\\Recording 1.mp4", "folder".repeat(20));
            let p = fit(&long_path, max, s);
            assert!(p.starts_with('…') && p.ends_with("Recording 1.mp4"), "{p}");
            let mac_path = format!("/Users/{}/Movies/Recording 1.mov", "folder".repeat(20));
            let m = fit(&mac_path, max, s);
            assert!(m.starts_with('…') && m.ends_with("Recording 1.mov"), "{m}");
            let sentence = "The first words of this sentence say what happened, ".repeat(4);
            let c = fit(&sentence, max, s);
            assert!(c.starts_with("The first words") && c.ends_with('…'), "{c}");
            assert!(text::measure(&c, Font::Small, s).0 <= max);
        }
    }

    #[test]
    fn every_reason_a_pin_is_refused_fits_the_note_whole() {
        use crate::history::Refused;
        for why in [Refused::Gone, Refused::Full, Refused::NotWritten] {
            let m = why.message();
            for s in [1.0f32, 1.5, 2.0] {
                // (with room to spare, for the Mac's wider font)
                assert!(text::measure(&m, Font::Small, s).0 as f32 <= 380.0 * s * 0.85, "{m} at {s}");
                assert_eq!(fit(&m, (380.0 * s) as i32, s), m);
            }
        }
    }

    /// A pointer resting on a note with a button keeps it whole, as long as it rests there,
    /// even fading out; once it leaves, the note's time runs on from there.
    #[test]
    fn a_note_with_a_button_stays_while_the_pointer_rests_on_it() {
        // (fading in: it keeps fading in)
        assert_eq!(held_at(60, true), 60);
        // (whole, or already fading out: whole again, its time from where it became whole)
        assert_eq!(held_at(5000, true), FADE_IN);
        assert_eq!(held_at(FADE_IN + ACTION_HOLD_MS + 100, true), FADE_IN);
        assert_eq!(alpha_at(held_at(FADE_IN + ACTION_HOLD_MS + 100, true), ACTION_HOLD_MS), Some(255));
        // (elsewhere: its time as it is)
        assert_eq!(held_at(5000, false), 5000);
    }

    #[test]
    fn a_note_with_a_button_is_wider_and_the_button_lies_in_it() {
        for s in [1.0f32, 1.5, 2.0] {
            let (_, plain) = measure("Recording saved", "C:\\Videos\\Recording 1.mp4", s);
            let (_, with) = measure_with("Recording saved", "C:\\Videos\\Recording 1.mp4", Some("Trim"), s);
            assert!(with > plain + 40.0, "{plain} then {with}");
            let r = action_rect(with, "Trim", s);
            assert!(r[0] > 56.0 && r[0] + r[2] <= with - 8.0 && r[1] >= 0.0 && r[1] + r[3] <= H, "{r:?} in {with}");
            assert!(r[2] >= 44.0 && r[3] >= 26.0);
            assert!(on_action(with, "Trim", s, r[0] + r[2] / 2.0, r[1] + r[3] / 2.0));
            assert!(!on_action(with, "Trim", s, 30.0, H / 2.0));
            assert!(!on_action(with, "Trim", s, r[0] + r[2] / 2.0, H + 4.0));
        }
    }

    #[test]
    fn a_note_with_a_button_is_drawn_with_it() {
        let s = 1.0;
        let (detail, w) = measure_with("Recording saved", "Recording 1.mp4", Some("Trim"), s);
        let (pw, ph) = (w.round() as i32, H as i32);
        let (lw, lh) = (pw + 2 * M as i32, ph + 2 * M as i32);
        let mut with = vec![0u8; (lw * lh * 4) as usize];
        render_with(&mut with, lw, lh, s, "Recording saved", &detail, None, pw, ph, true, Some(("Trim", false)));
        let mut plain = vec![0u8; (lw * lh * 4) as usize];
        render(&mut plain, lw, lh, s, "Recording saved", &detail, None, pw, ph, true);
        let r = action_rect(w, "Trim", s);
        let at = |x: f32, y: f32| (((M + y) as i32 * lw + (M + x) as i32) * 4) as usize;
        let i = at(r[0] + 4.0, r[1] + r[3] / 2.0);
        assert_ne!(with[i..i + 4], plain[i..i + 4], "the button is not drawn");
        // (the rest of the note is the same)
        let j = at(20.0, H / 2.0);
        assert_eq!(with[j..j + 4], plain[j..j + 4]);
    }
}
