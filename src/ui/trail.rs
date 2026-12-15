//! The light trail behind the corner card's flying picture: one thin strand, tucked under the
//! picture's trailing edge, that follows the picture's real animated place and fades with it.
//! SkyGlide's pointer trail made far quieter (its handoff, section 9): 12 samples at most,
//! none older than 75 ms, never longer than 52 px, about 18 % strong at its brightest, a
//! light core and a faint halo; no jitter, no sparks, no burst.
//!
//! For the Pulse theme (owner's choice, 15 Dec 2026). Drawn on the CPU into a premultiplied
//! buffer, into the few pixels round the strand only, with nothing allocated per frame.
//! Windows wears SkyGlide's blue; the Mac SkyGlide's warm red (owner's choice, 15 Dec 2026).

// (not drawn by the hosts yet: it is wired in with the Pulse theme; until then only its tests
// and its preview use it)
#![allow(dead_code)]

/// How many places of the picture the trail remembers.
pub const KEEP: usize = 12;
/// The oldest place it still draws, in milliseconds.
pub const MAX_AGE_MS: f32 = 75.0;
/// The longest it gets, in pixels at 100 %.
pub const MAX_LEN: f32 = 52.0;
/// The longest piece it is drawn in, in pixels at 100 % (a bend stays smooth).
pub const STEP: f32 = 4.0;
/// How strong it is at most (about 45 of 255).
pub const PEAK: f32 = 0.18;

/// How the strand looks: its peak strength, its width at the tail and how much wider at the
/// head (units of its falloff, at 100 %), and how far its core goes to white.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub peak: f32,
    pub w_tail: f32,
    pub w_head: f32,
    pub white: f32,
}

/// The handoff's numbers, exactly (section 9).
pub const SPEC: Look = Look { peak: PEAK, w_tail: 0.32, w_head: 0.34, white: 0.45 };
/// A little clearer, to compare: stronger, a touch wider, a whiter core.
pub const CLEARER: Look = Look { peak: 0.32, w_tail: 0.42, w_head: 0.48, white: 0.62 };
/// Clear: plainly seen, still a thin line.
pub const CLEAR: Look = Look { peak: 0.6, w_tail: 0.6, w_head: 0.9, white: 0.75 };
/// Strong: near SkyGlide's own strength.
pub const STRONG: Look = Look { peak: 0.9, w_tail: 0.8, w_head: 1.2, white: 0.9 };
/// It grows in over this many milliseconds from the start of the flight...
pub const FADE_IN_MS: f32 = 35.0;
/// ...and fades out over this many before the flight's end (`FADE_OUT_AT` to its end).
pub const FADE_OUT_MS: f32 = 95.0;
pub const FADE_OUT_AT: f32 = 245.0;

/// The strand's colour at full strength (red, green, blue in 0 to 1): SkyGlide's middle blue
/// on Windows (#4775FF), its middle warm red on the Mac (#FF3E61).
pub const BLUE: [f32; 3] = [0.28, 0.46, 1.0];
pub const WARM: [f32; 3] = [1.0, 0.245, 0.38];
pub const BASE: [f32; 3] = if cfg!(target_os = "macos") { WARM } else { BLUE };

/// SkyGlide's smooth step: 0 below 0, 1 above 1, an S between.
fn smooth(x: f32) -> f32 {
    let u = x.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// How strong the whole trail is `t` milliseconds into the flight (0 to 1).
pub fn strength(t: f32) -> f32 {
    smooth(t / FADE_IN_MS) * (1.0 - smooth((t - FADE_OUT_AT) / FADE_OUT_MS))
}

/// The places the trail has been, newest first: [x, y, time in ms], in screen pixels.
#[derive(Clone, Debug)]
pub struct Trail {
    pts: [[f32; 3]; KEEP],
    n: usize,
    /// The way the picture flies (from where it was taken to the card), as a unit vector:
    /// fixed for the whole flight, so that a settle at the end never turns the trail round.
    dir: [f32; 2],
}

impl Trail {
    /// A trail for a picture flying from `from` to `to` ([x, y, w, h] in screen pixels). None
    /// when the two have the same middle: then nothing travels.
    pub fn new(from: [f32; 4], to: [f32; 4]) -> Option<Trail> {
        let (dx, dy) = (to[0] + to[2] / 2.0 - from[0] - from[2] / 2.0, to[1] + to[3] / 2.0 - from[1] - from[3] / 2.0);
        let l = dx.hypot(dy);
        (l > 0.5).then_some(Trail { pts: [[0.0; 3]; KEEP], n: 0, dir: [dx / l, dy / l] })
    }

    /// Where the trail is held to the picture `rect`: the middle of its trailing edge, seen
    /// along the way it flies, and 2 px (at 100 %) under it, so that no seam shows.
    pub fn anchor(&self, rect: [f32; 4], s: f32) -> [f32; 2] {
        let [x, y, w, h] = rect;
        let (cx, cy, a, b) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
        let [dx, dy] = self.dir;
        let reach = |half: f32, d: f32| if d.abs() < 1e-6 { f32::INFINITY } else { half / d.abs() };
        let k = reach(a, dx).min(reach(b, dy));
        [cx - dx * k + 2.0 * s * dx, cy - dy * k + 2.0 * s * dy]
    }

    /// The picture is at `rect` at `t` milliseconds into the flight (each frame, its real
    /// animated place). A frame where it has not moved adds nothing.
    pub fn add(&mut self, rect: [f32; 4], t: f32, s: f32) {
        let [x, y] = self.anchor(rect, s);
        if self.n > 0 {
            let [px, py, _] = self.pts[0];
            if (x - px).hypot(y - py) < 0.01 {
                return;
            }
        }
        self.pts.copy_within(0..KEEP - 1, 1);
        self.pts[0] = [x, y, t];
        self.n = (self.n + 1).min(KEEP);
    }

    /// The strand as a line, from the picture back: at most `KEEP` + 1 points, cut where
    /// they get older than `MAX_AGE_MS` at `t` or longer than `MAX_LEN` (both where the cut
    /// falls inside a piece). Returns how many points and the length.
    fn line(&self, t: f32, s: f32, out: &mut [[f32; 2]; KEEP + 1]) -> (usize, f32) {
        if self.n < 2 {
            return (0, 0.0);
        }
        let most = MAX_LEN * s;
        out[0] = [self.pts[0][0], self.pts[0][1]];
        let (mut k, mut len) = (1, 0.0f32);
        for i in 1..self.n {
            let ([ax, ay, at], [bx, by, bt]) = (self.pts[i - 1], self.pts[i]);
            let old = t - bt;
            // (cut by age: the piece ends where it is exactly MAX_AGE_MS old)
            let (mut bx, mut by, mut last) = (bx, by, false);
            if old > MAX_AGE_MS {
                let span = (at - bt).max(1e-3);
                let f = ((t - MAX_AGE_MS - bt) / span).clamp(0.0, 1.0);
                bx += (ax - bx) * f;
                by += (ay - by) * f;
                last = true;
            }
            let seg = (bx - ax).hypot(by - ay);
            // (cut by length)
            if len + seg >= most {
                let f = if seg > 0.0 { (most - len) / seg } else { 0.0 };
                out[k] = [ax + (bx - ax) * f, ay + (by - ay) * f];
                return (k + 1, most);
            }
            out[k] = [bx, by];
            k += 1;
            len += seg;
            if last || t - at > MAX_AGE_MS {
                break;
            }
        }
        (k, len)
    }

    /// Draws the trail as it is `t` milliseconds into the flight into `buf`, a premultiplied
    /// buffer `bw` x `bh` pixels whose top left lies at `origin` on the screen (BGRA when `bgra`,
    /// else RGBA), in the colour `base`. Each pixel keeps the stronger of what it had and the
    /// strand (no seams where pieces meet). Returns the pixels it may have touched
    /// [x, y, w, h] in the buffer, or None when it drew nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, buf: &mut [u8], bw: i32, bh: i32, origin: (i32, i32), t: f32, s: f32, base: [f32; 3], look: Look, bgra: bool) -> Option<[i32; 4]> {
        let power_all = look.peak * strength(t);
        if power_all < 0.003 || buf.len() < (bw * bh * 4).max(0) as usize {
            return None;
        }
        let mut pts = [[0.0f32; 2]; KEEP + 1];
        let (n, total) = self.line(t, s, &mut pts);
        if n < 2 || total < 0.5 {
            return None;
        }
        let step = STEP * s;
        let (mut lo_x, mut lo_y, mut hi_x, mut hi_y) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        let mut back = 0.0f32;
        for i in 1..n {
            let ([ax, ay], [bx, by]) = (pts[i - 1], pts[i]);
            let seg = (bx - ax).hypot(by - ay);
            let parts = (seg / step).ceil().max(1.0) as usize;
            for p in 0..parts {
                let (f0, f1) = (p as f32 / parts as f32, (p + 1) as f32 / parts as f32);
                let a = [ax + (bx - ax) * f0, ay + (by - ay) * f0];
                let b = [ax + (bx - ax) * f1, ay + (by - ay) * f1];
                // (the farther end sets the piece's width and strength)
                let u = ((back + seg * f1) / total).clamp(0.0, 1.0);
                let g = smooth(1.0 - u);
                let w = look.w_tail + look.w_head * g;
                let power = power_all * g;
                if power < 0.003 {
                    continue;
                }
                if let Some([x0, y0, x1, y1]) = capsule(buf, bw, bh, origin, a, b, (s * w).max(0.43), power, base, look.white, bgra) {
                    lo_x = lo_x.min(x0);
                    lo_y = lo_y.min(y0);
                    hi_x = hi_x.max(x1);
                    hi_y = hi_y.max(y1);
                }
            }
            back += seg;
        }
        (lo_x <= hi_x).then_some([lo_x, lo_y, hi_x - lo_x, hi_y - lo_y])
    }
}

/// One piece of the strand, from `a` to `b` (screen pixels), `wide` pixels to one unit of its
/// falloff: a light core and a faint halo, kept where stronger than what is there.
#[allow(clippy::too_many_arguments)]
fn capsule(buf: &mut [u8], bw: i32, bh: i32, origin: (i32, i32), a: [f32; 2], b: [f32; 2], wide: f32, power: f32, base: [f32; 3], to_white: f32, bgra: bool) -> Option<[i32; 4]> {
    let reach = 5.0 * wide;
    let (ox, oy) = (origin.0 as f32, origin.1 as f32);
    let x0 = ((a[0].min(b[0]) - reach - ox).floor() as i32).max(0);
    let y0 = ((a[1].min(b[1]) - reach - oy).floor() as i32).max(0);
    let x1 = ((a[0].max(b[0]) + reach - ox).ceil() as i32).min(bw);
    let y1 = ((a[1].max(b[1]) + reach - oy).ceil() as i32).min(bh);
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let (vx, vy) = (b[0] - a[0], b[1] - a[1]);
    let vv = (vx * vx + vy * vy).max(1e-5);
    for py in y0..y1 {
        let cy = py as f32 + 0.5 + oy;
        let row = (py * bw) as usize * 4;
        for px in x0..x1 {
            let cx = px as f32 + 0.5 + ox;
            let q = (((cx - a[0]) * vx + (cy - a[1]) * vy) / vv).clamp(0.0, 1.0);
            let (dx, dy) = (cx - a[0] - q * vx, cy - a[1] - q * vy);
            let d = dx.hypot(dy) / wide;
            if d >= 5.0 {
                continue;
            }
            let k = (1.0 - d / 1.74).max(0.0);
            let halo = (1.0 - d / 5.0).max(0.0);
            let al = (255.0 * power * (0.85 * k + 0.15 * halo * halo * halo)).clamp(0.0, 255.0);
            let i = row + px as usize * 4;
            if al <= buf[i + 3] as f32 {
                continue;
            }
            let white = (to_white * k).clamp(0.0, 1.0);
            let c = |v: f32| ((v + (1.0 - v) * white) * al) as u8;
            let (r, g, bl) = (c(base[0]), c(base[1]), c(base[2]));
            if bgra {
                buf[i] = bl;
                buf[i + 2] = r;
            } else {
                buf[i] = r;
                buf[i + 2] = bl;
            }
            buf[i + 1] = g;
            buf[i + 3] = al as u8;
        }
    }
    Some([x0, y0, x1, y1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::thumb::{Flight, FLY_MS};

    /// A flight like a real one at 200 %: a window's picture setting off from the pointer
    /// (360 x 240 at most) down to the card in the corner.
    fn flight() -> Flight {
        Flight { from: [1180.0, 520.0, 642.0, 480.0], to: [2214.0, 1152.0, 313.0, 165.0] }
    }

    /// The trail and its buffer after `ms` of a flight drawn at 120 Hz.
    fn flown(ms: f32, s: f32) -> (Trail, f32) {
        let f = flight();
        let mut tr = Trail::new(f.from, f.to).unwrap();
        let mut t = 0.0;
        while t <= ms {
            tr.add(f.at(t), t, s);
            t += 1000.0 / 120.0;
        }
        (tr, t - 1000.0 / 120.0)
    }

    #[test]
    fn it_grows_in_peaks_and_is_gone_when_the_flight_ends() {
        assert_eq!(strength(0.0), 0.0);
        assert!((strength(35.0) - 1.0).abs() < 1e-6 && (strength(200.0) - 1.0).abs() < 1e-6);
        assert!(strength(300.0) < 0.5 && strength(300.0) > 0.0);
        assert!(strength(FLY_MS as f32) < 1e-6);
    }

    #[test]
    fn it_is_faint_short_and_lies_behind_the_picture() {
        let s = 2.0;
        let (tr, t) = flown(150.0, s);
        let (bw, bh) = (2560, 1440);
        let mut buf = vec![0u8; bw * bh * 4];
        let r = tr.draw(&mut buf, bw as i32, bh as i32, (0, 0), t, s, BLUE, SPEC, true).expect("drawn");
        // (never stronger than PEAK: about 45 of 255)
        let most = buf.chunks_exact(4).map(|p| p[3]).max().unwrap();
        assert!(most > 20 && most as f32 <= 255.0 * PEAK + 0.5, "{most}");
        // (no longer than 52 px at 100 %, with its halo: within a box that size round its line)
        assert!(r[2] <= (2.0 * (MAX_LEN + 12.0) * s) as i32 && r[3] <= (2.0 * (MAX_LEN + 12.0) * s) as i32, "{r:?}");
        // (it lies behind the picture: from its trailing edge back towards where it came from)
        let pic = flight().at(t);
        let (cx, cy) = (pic[0] + pic[2] / 2.0, pic[1] + pic[3] / 2.0);
        let (mx, my) = (r[0] as f32 + r[2] as f32 / 2.0, r[1] as f32 + r[3] as f32 / 2.0);
        assert!(mx < cx && my < cy, "the trail's middle {mx},{my} is not up and left of {cx},{cy}");
        // (premultiplied: no colour stronger than its alpha)
        assert!(buf.chunks_exact(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
    }

    #[test]
    fn nothing_is_drawn_before_it_moves_or_once_it_has_landed() {
        let s = 1.0;
        let (bw, bh) = (400, 300);
        let mut buf = vec![0u8; bw * bh * 4];
        let f = flight();
        let mut tr = Trail::new(f.from, f.to).unwrap();
        tr.add(f.at(0.0), 0.0, s);
        assert!(tr.draw(&mut buf, bw as i32, bh as i32, (0, 0), 0.0, s, BLUE, SPEC, true).is_none());
        let (tr, _) = flown(FLY_MS as f32, s);
        assert!(tr.draw(&mut buf, bw as i32, bh as i32, (1900, 1000), FLY_MS as f32, s, BLUE, SPEC, true).is_none());
        // (a picture that does not travel has no trail)
        assert!(Trail::new(f.from, f.from).is_none());
    }

    #[test]
    fn it_is_held_to_the_trailing_edge_in_every_direction() {
        let s = 1.0;
        let rect = [100.0, 100.0, 200.0, 100.0];
        for (to, want) in [
            ([900.0, 100.0, 200.0, 100.0], [100.0 + 2.0, 150.0]),  // right: its left edge
            ([-700.0, 100.0, 200.0, 100.0], [300.0 - 2.0, 150.0]), // left: its right edge
            ([100.0, 900.0, 200.0, 100.0], [200.0, 100.0 + 2.0]),  // down: its top edge
        ] {
            let tr = Trail::new(rect, to).unwrap();
            let a = tr.anchor(rect, s);
            assert!((a[0] - want[0]).abs() < 0.01 && (a[1] - want[1]).abs() < 0.01, "{a:?} {want:?}");
        }
    }

    #[test]
    fn a_frame_of_it_is_cheap() {
        // (every frame of a whole flight at 200 %, drawn into a buffer as large as the flying
        // picture's window can get)
        let s = 2.0;
        let f = flight();
        let mut tr = Trail::new(f.from, f.to).unwrap();
        let (bw, bh) = (1400, 1100);
        let mut buf = vec![0u8; bw * bh * 4];
        let (mut t, mut frames, mut took) = (0.0f32, 0u32, 0.0f64);
        while t < FLY_MS as f32 {
            tr.add(f.at(t), t, s);
            let start = std::time::Instant::now();
            let _ = tr.draw(&mut buf, bw as i32, bh as i32, (1150, 500), t, s, BLUE, SPEC, true);
            took += start.elapsed().as_secs_f64() * 1000.0;
            frames += 1;
            t += 1000.0 / 120.0;
        }
        let mean = took / frames as f64;
        eprintln!("trail: {frames} frames at 200 %, mean {mean:.4} ms");
        // (its budget is 0.15 ms; the bound here leaves room for a busy test machine)
        assert!(mean < 1.0, "{mean} ms");
    }

    /// The preview for the owner: every frame of a flight at 120 Hz on a made-up desktop at
    /// 200 % (no real screen), as PNGs into the folder `DUMP`; `TRAIL_WARM=1` for the Mac's
    /// colour, `TRAIL_LIGHT=1` for a light desktop, `TRAIL_LOOK=clearer|clear|strong` for the other looks.
    #[test]
    #[ignore]
    fn dump_trail_preview() {
        use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Transform};
        let dir = std::env::var("DUMP").expect("DUMP");
        let warm = std::env::var("TRAIL_WARM").is_ok();
        let light = std::env::var("TRAIL_LIGHT").is_ok();
        let (sw, sh, s) = (2560u32, 1440u32, 2.0f32);
        let f = flight();
        let mut tr = Trail::new(f.from, f.to).unwrap();
        let paint_of = |r: u8, g: u8, b: u8, a: u8| {
            let mut p = Paint::default();
            p.set_color(Color::from_rgba8(r, g, b, a));
            p.anti_alias = true;
            p
        };
        let rrect = |x: f32, y: f32, w: f32, h: f32, r: f32| {
            let mut pb = PathBuilder::new();
            pb.move_to(x + r, y);
            pb.line_to(x + w - r, y);
            pb.quad_to(x + w, y, x + w, y + r);
            pb.line_to(x + w, y + h - r);
            pb.quad_to(x + w, y + h, x + w - r, y + h);
            pb.line_to(x + r, y + h);
            pb.quad_to(x, y + h, x, y + h - r);
            pb.line_to(x, y + r);
            pb.quad_to(x, y, x + r, y);
            pb.close();
            pb.finish().unwrap()
        };
        // (the made-up desktop: a wallpaper, two windows with lines of text, a taskbar)
        let mut desk = Pixmap::new(sw, sh).unwrap();
        if light {
            desk.fill(Color::from_rgba8(232, 236, 242, 255));
        } else {
            desk.fill(Color::from_rgba8(18, 22, 30, 255));
        }
        let (win, line) = if light { ((255, 255, 255), (214, 220, 230)) } else { ((32, 38, 50), (52, 60, 76)) };
        for (x, y, w, h) in [(160.0, 140.0, 1120.0, 760.0), (1420.0, 260.0, 900.0, 640.0)] {
            desk.fill_path(&rrect(x, y, w, h, 16.0), &paint_of(win.0, win.1, win.2, 255), FillRule::Winding, Transform::identity(), None);
            for i in 0..12 {
                let r = Rect::from_xywh(x + 48.0, y + 70.0 + i as f32 * 52.0, w * (0.35 + 0.05 * (i % 5) as f32), 14.0).unwrap();
                desk.fill_rect(r, &paint_of(line.0, line.1, line.2, 255), Transform::identity(), None);
            }
        }
        desk.fill_rect(Rect::from_xywh(0.0, sh as f32 - 96.0, sw as f32, 96.0).unwrap(), &paint_of(10, 12, 18, 235), Transform::identity(), None);
        let mut layer = Pixmap::new(sw, sh).unwrap();
        let (mut t, mut i) = (0.0f32, 0u32);
        let end = crate::ui::thumb::ENTER_MS as f32 + 80.0;
        while t <= end {
            if t <= FLY_MS as f32 {
                tr.add(f.at(t), t, s);
            }
            let mut frame = desk.clone();
            layer.data_mut().fill(0);
            let _ = tr.draw(layer.data_mut(), sw as i32, sh as i32, (0, 0), t.min(FLY_MS as f32), s, if warm { WARM } else { BLUE }, match std::env::var("TRAIL_LOOK").as_deref() { Ok("clearer") => CLEARER, Ok("clear") => CLEAR, Ok("strong") => STRONG, _ => SPEC }, false);
            frame.draw_pixmap(0, 0, layer.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            // (the card in the corner grows in under the landing picture)
            let grown = crate::ui::thumb::grown(t);
            if grown > 0.0 {
                let to = f.to;
                frame.fill_path(&rrect(to[0] - 14.0, to[1] - 14.0, to[2] + 28.0, to[3] + 66.0, 22.0), &paint_of(28, 32, 42, (235.0 * grown) as u8), FillRule::Winding, Transform::identity(), None);
            }
            // (the flying picture: a made-up screenshot, a blue header and lines on white)
            let a = crate::ui::thumb::fly_alpha(t);
            if a > 0.0 {
                let [x, y, w, h] = f.at(t);
                let al = (255.0 * a) as u8;
                frame.fill_path(&rrect(x, y, w, h, 8.0), &paint_of(248, 250, 253, al), FillRule::Winding, Transform::identity(), None);
                frame.fill_rect(Rect::from_xywh(x, y, w, h * 0.16).unwrap(), &paint_of(74, 144, 255, al), Transform::identity(), None);
                for k in 0..5 {
                    if let Some(r) = Rect::from_xywh(x + w * 0.08, y + h * (0.28 + 0.13 * k as f32), w * (0.6 - 0.07 * k as f32), h * 0.05) {
                        frame.fill_rect(r, &paint_of(196, 204, 218, al), Transform::identity(), None);
                    }
                }
            }
            // (written out: the frame is opaque, so its premultiplied pixels are its own)
            let file = std::fs::File::create(format!("{dir}/f{i:04}.png")).unwrap();
            let mut enc = png::Encoder::new(std::io::BufWriter::new(file), sw, sh);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(frame.data()).unwrap();
            t += 1000.0 / 120.0;
            i += 1;
        }
        eprintln!("{i} frames at 120 Hz into {dir}");
    }
}
