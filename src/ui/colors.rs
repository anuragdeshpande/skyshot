//! "More colours": a small glass panel beside the toolbar's row, or beside the round menu.
//! Twelve colours as round dots, a row of the custom colours used lately, and two pills:
//! "Pick from screen" (an eyedropper over the captured picture, with a round loupe) and
//! "Custom" (a ring of hues with five tones of the hue in its middle).
//!
//! Where everything is (`palette_parts`) is worked out once and used by both the drawing and
//! the mouse, so a click always lands on what is drawn there.
//!
//! This is a part of the overlay (a child module: it reaches the overlay's own fields).

use super::*;
use crate::ui::anim::ease_out;

/// The palette's colours, two rows of six: white, grey, near-black, red, orange, yellow, then
/// green, teal, blue, violet, pink, brown. Strong enough to stand on a light page and on a
/// dark one; the five on the row (`COLORS`) are among them, the very same.
pub const PALETTE: [u32; 12] = [0xffffff, 0x8e8e93, 0x111111, 0xff3b30, 0xff9500, 0xffcc00, 0x34c759, 0x1ab8c4, 0x0a84ff, 0x9b5de5, 0xff4f9a, 0xa2703f];
pub const PALETTE_COLS: i32 = 6;
/// How light the five tones of a hue are, from the lightest.
pub const TONES: [f32; 5] = [0.82, 0.68, 0.54, 0.40, 0.27];
/// How long the panel takes to go, and to change between the dots and the ring.
const GONE: f32 = 0.12;
const TURN: f32 = 0.2;

/// A part of the palette that takes the mouse and the keys.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PalHit {
    /// A colour dot: the twelve, then the recent ones.
    Dot(usize),
    /// "Pick from screen" and "Custom".
    Pick,
    Custom,
    /// The ring of hues, one of the five tones, the saturation.
    Hue,
    Tone(usize),
    Sat,
}

/// The ring of hues with what is in and under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Wheel {
    pub cx: i32,
    pub cy: i32,
    /// The ring lies between these radii; the glass disc inside it has `disc`.
    pub r0: f32,
    pub r1: f32,
    pub disc: f32,
    pub tones: Vec<(u32, R)>,
    /// The saturation slider; its track runs from `sat_x.0` to `sat_x.1`.
    pub sat: R,
    pub sat_x: (f32, f32),
}

/// Where everything of the open palette is.
#[derive(Clone, Debug, PartialEq)]
pub struct Pal {
    pub rect: R,
    /// The colour dots (each with its whole cell): the twelve, then the recent ones.
    pub dots: Vec<(u32, R)>,
    /// The places of "Recent" that hold no colour yet.
    pub empty: Vec<R>,
    /// Where the word "Recent" goes.
    pub label: (i32, i32),
    pub pick: R,
    pub custom: R,
    /// The ring of hues, when "Custom" is open (the dots are away then).
    pub wheel: Option<Wheel>,
}

impl Pal {
    /// What of the palette is at (x, y). A point counts by its middle, as the drawing fills a
    /// pixel by its middle.
    pub fn hit(&self, x: i32, y: i32) -> Option<PalHit> {
        if !self.rect.has(x, y) {
            return None;
        }
        if self.pick.has(x, y) {
            return Some(PalHit::Pick);
        }
        if self.custom.has(x, y) {
            return Some(PalHit::Custom);
        }
        if let Some(i) = self.dots.iter().position(|(_, r)| r.has(x, y)) {
            return Some(PalHit::Dot(i));
        }
        let w = self.wheel.as_ref()?;
        if let Some(i) = w.tones.iter().position(|(_, r)| r.has(x, y)) {
            return Some(PalHit::Tone(i));
        }
        let d = ((x as f32 + 0.5 - w.cx as f32).powi(2) + (y as f32 + 0.5 - w.cy as f32).powi(2)).sqrt();
        if d >= w.r0 && d <= w.r1 {
            return Some(PalHit::Hue);
        }
        w.sat.has(x, y).then_some(PalHit::Sat)
    }

    /// The glowing tile under `hit` while it is pointed at: its box and the rounding of its
    /// corners. The ring's handle and the slider's knob grow instead.
    pub fn tile(&self, hit: PalHit, sc: f32) -> Option<(R, f32)> {
        let about = |r: R, side: i32| {
            let (l, t) = (r.l + (r.w() - side) / 2, r.t + (r.h() - side) / 2);
            R { l, t, r: l + side, b: t + side }
        };
        match hit {
            PalHit::Dot(i) => self.dots.get(i).map(|(_, r)| (about(*r, (28.0 * sc).round() as i32), 8.0 * sc)),
            PalHit::Tone(i) => self.wheel.as_ref().and_then(|w| w.tones.get(i)).map(|(_, r)| (about(*r, (18.0 * sc).round() as i32), 9.0 * sc)),
            PalHit::Pick => Some((self.pick, self.pick.h() as f32 / 2.0)),
            PalHit::Custom => Some((self.custom, self.custom.h() as f32 / 2.0)),
            PalHit::Hue | PalHit::Sat => None,
        }
    }
}

/// Something the open palette must not lie on, because it takes the mouse: the toolbar and
/// its row, the ring's bands and arcs. In the overlay's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Keep {
    Box(R),
    /// A whole disc round (cx, cy).
    Disc(f32, f32, f32),
    /// A part of a ring round (cx, cy): from r0 to r1, and from a0 to a1 degrees.
    Arc(f32, f32, f32, f32, f32, f32),
}

impl Keep {
    /// Whether the box from (l, t) to (r, b) lies on it anywhere. (An arc is tried by its
    /// outline, a point every few pixels, and by the box's corners: close enough for a box
    /// that keeps a gap anyway.)
    pub fn meets(&self, l: f32, t: f32, r: f32, b: f32) -> bool {
        match *self {
            Keep::Box(k) => l < k.r as f32 && r > k.l as f32 && t < k.b as f32 && b > k.t as f32,
            Keep::Disc(cx, cy, rad) => (cx.clamp(l, r) - cx).hypot(cy.clamp(t, b) - cy) < rad,
            Keep::Arc(cx, cy, r0, r1, a0, a1) => {
                let on = |x: f32, y: f32| {
                    let d = (x - cx).hypot(y - cy);
                    let a = (y - cy).atan2(x - cx).to_degrees();
                    let mid = (a0 + a1) / 2.0;
                    d >= r0 && d <= r1 && ((a - mid + 540.0).rem_euclid(360.0) - 180.0).abs() <= (a1 - a0) / 2.0
                };
                if [(l, t), (r, t), (l, b), (r, b), ((l + r) / 2.0, (t + b) / 2.0)].into_iter().any(|p| on(p.0, p.1)) {
                    return true;
                }
                let inside = |x: f32, y: f32| x > l && x < r && y > t && y < b;
                let n = (((a1 - a0).abs().to_radians() * r1 / 4.0).ceil() as usize).max(2);
                for i in 0..=n {
                    let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
                    if inside(cx + a.cos() * r0, cy + a.sin() * r0) || inside(cx + a.cos() * r1, cy + a.sin() * r1) {
                        return true;
                    }
                }
                let m = (((r1 - r0) / 4.0).ceil() as usize).max(1);
                (0..=m).any(|i| {
                    let d = r0 + (r1 - r0) * i as f32 / m as f32;
                    [a0, a1].into_iter().any(|a| inside(cx + a.to_radians().cos() * d, cy + a.to_radians().sin() * d))
                })
            }
        }
    }
}

/// Where a panel of `w` by `h` goes beside the button at `from`, on the screen `m`: `inset`
/// from its edges, `gap` clear of everything in `keep`. Tried: the side `prefer` points to,
/// the opposite side, and the two sides across; on each the panel slides out from the button
/// until it lies clear (along the screen's edge where it meets one). Of those the one nearest
/// the button wins. None: there is no clear place on any side. (Before, the panel was only
/// kept on the screen: in a corner it lay on the ring and on the very button it opened from.)
pub fn panel_spot(w: i32, h: i32, from: (f32, f32), prefer: (f32, f32), keep: &[Keep], gap: f32, m: R, inset: i32, step: f32) -> Option<(i32, i32)> {
    let (lo_x, hi_x, lo_y, hi_y) = (m.l + inset, m.r - inset - w, m.t + inset, m.b - inset - h);
    if hi_x < lo_x || hi_y < lo_y {
        return None;
    }
    let clear = |x: i32, y: i32| !keep.iter().any(|k| k.meets(x as f32 - gap, y as f32 - gap, (x + w) as f32 + gap, (y + h) as f32 + gap));
    let len = prefer.0.hypot(prefer.1).max(0.001);
    let p = (prefer.0 / len, prefer.1 / len);
    let reach = (m.w() + m.h()) as f32;
    let mut best: Option<(f32, (i32, i32))> = None;
    for (k, d) in [p, (-p.0, -p.1), (-p.1, p.0), (p.1, -p.0)].into_iter().enumerate() {
        let (mut t, mut last) = (0.0f32, None);
        while t <= reach {
            let (cx, cy) = (from.0 + d.0 * t, from.1 + d.1 * t);
            let at = (((cx - w as f32 / 2.0).round() as i32).clamp(lo_x, hi_x), ((cy - h as f32 / 2.0).round() as i32).clamp(lo_y, hi_y));
            // (stopped by the screen's edges: further out there is nothing new)
            if last == Some(at) && !(m.l as f32..m.r as f32).contains(&cx) | !(m.t as f32..m.b as f32).contains(&cy) {
                break;
            }
            last = Some(at);
            if clear(at.0, at.1) {
                let (nx, ny) = (from.0.clamp(at.0 as f32, (at.0 + w) as f32), from.1.clamp(at.1 as f32, (at.1 + h) as f32));
                // (as near as another: the side tried first)
                let far = (nx - from.0).hypot(ny - from.1) + k as f32 * 0.5;
                if best.map(|b| far < b.0).unwrap_or(true) {
                    best = Some((far, at));
                }
                break;
            }
            t += step.max(1.0);
        }
    }
    best.map(|b| b.1)
}

/// What a hue is called.
pub fn hue_name(h: f32, s: f32) -> &'static str {
    if s < 0.08 {
        return "Grey";
    }
    match h.rem_euclid(360.0) as i32 {
        0..=14 | 345..=360 => "Red",
        15..=44 => "Orange",
        45..=69 => "Yellow",
        70..=99 => "Lime",
        100..=149 => "Green",
        150..=174 => "Teal",
        175..=194 => "Cyan",
        195..=249 => "Blue",
        250..=284 => "Violet",
        285..=314 => "Purple",
        _ => "Pink",
    }
}

/// The eyedropper pointer: white with a dark outline, clear on any picture. The picture and
/// its hot spot (the dropper's point).
pub fn dropper_pixmap(scale: f32) -> Option<(tiny_skia::Pixmap, u32, u32)> {
    let size = (24.0 * scale).round();
    let m = (2.0 * scale).ceil() + 1.0;
    let n = (size + 2.0 * m) as u32;
    let mut pix = tiny_skia::Pixmap::new(n, n)?;
    let c = n as f32 / 2.0;
    {
        let mut pm = pix.as_mut();
        let o = (0.8 * scale).max(1.0);
        for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-0.7, -0.7), (0.7, -0.7), (-0.7, 0.7), (0.7, 0.7)] {
            draw_icon(&mut pm, Icon::Dropper, c + dx * o, c + dy * o, size, 0x000000);
        }
        draw_icon(&mut pm, Icon::Dropper, c, c, size, 0xffffff);
    }
    // (the icon's point is at (4, 16) of its 20 units)
    let at = |u: f32| (c - size / 2.0 + u / 20.0 * size).round() as u32;
    Some((pix, at(4.0), at(16.0)))
}

/// The sizes the panel is made of, in pixels of this scaling.
struct Dim {
    pad: i32,
    cell_w: i32,
    cell_h: i32,
    pill_h: i32,
    gap: i32,
    /// The height of a line of small text.
    line: i32,
    w: i32,
    /// The panel's height with the dots, and with the ring.
    h_dots: i32,
    h_ring: i32,
    pick_w: i32,
}

/// What the row under "Recent" says until a colour has been picked from the screen or made on
/// the ring of hues (it was six empty rings, which said nothing of what fills them).
pub const RECENT_NONE: &str = "Colours you pick appear here";

impl Overlay {
    fn pal_dim(&self) -> Dim {
        let sc = self.ui();
        let (pad, cell_h, pill_h, gap) = (self.ux(10.0), self.ux(30.0), self.ux(26.0), self.ux(6.0));
        let line = text::measure("Recent", Font::Small, sc).1;
        // (a pill: its icon, its word, and room at both ends)
        let pill = |word: &str, icon: f32| self.ux(10.0) + self.ux(icon) + self.ux(5.0) + text::measure(word, Font::Small, sc).0 + self.ux(12.0);
        let (pick, custom) = (pill("Pick from screen", 16.0), pill("Custom", 12.0));
        // (six dots across, at least as wide as the two pills side by side)
        let cell_w = ((pick + gap + custom + PALETTE_COLS - 1) / PALETTE_COLS).max(self.ux(30.0));
        let inner = PALETTE_COLS * cell_w;
        let spare = inner - gap - pick - custom;
        Dim {
            pad,
            cell_w,
            cell_h,
            pill_h,
            gap,
            line,
            w: inner + 2 * pad,
            h_dots: pad + 2 * cell_h + self.ux(6.0) + line + self.ux(2.0) + cell_h + self.ux(8.0) + pill_h + pad,
            h_ring: pad + 2 * self.ux(60.0) + self.ux(8.0) + self.ux(16.0) + self.ux(8.0) + pill_h + pad,
            pick_w: pick + spare / 2,
        }
    }

    /// Where a panel of `w` by `h` goes for the toolbar: beyond the row it is opened from, or
    /// on the other side of the toolbar when there is no room, or beside the two (`panel_spot`:
    /// never on a button of either). The last says that it hangs above its button, so that it
    /// grows upward.
    fn bar_palette_at(&self, w: i32, h: i32) -> Option<(i32, i32, bool)> {
        let bar = self.layout()?;
        let row = self.row_layout()?;
        let anchor = row.items.iter().find(|(b, _)| *b == Btn::Palette)?.1;
        let m = self.monitor_of(bar.rect);
        let e = self.ux(8.0);
        let gap = self.ux(10.0);
        // (the toolbar and its row together)
        let u = R { l: bar.rect.l.min(row.rect.l), t: bar.rect.t.min(row.rect.t), r: bar.rect.r.max(row.rect.r), b: bar.rect.b.max(row.rect.b) };
        let from = ((anchor.l + anchor.r) as f32 / 2.0, (anchor.t + anchor.b) as f32 / 2.0);
        // (beyond the row, seen from the toolbar)
        let prefer = match (bar.vertical, row.rect.l > bar.rect.l, row.rect.t > bar.rect.t) {
            (true, true, _) => (1.0, 0.0),
            (true, false, _) => (-1.0, 0.0),
            (false, _, true) => (0.0, 1.0),
            (false, _, false) => (0.0, -1.0),
        };
        if let Some((x, y)) = panel_spot(w, h, from, prefer, &self.palette_keep(), gap as f32, m, e, self.ui() * 2.0) {
            return Some((x, y, (y + h / 2) < from.1 as i32 && !bar.vertical));
        }
        // (no clear place on any side: where it always went, kept on the screen)
        Some(if bar.vertical {
            let outer = row.rect.l > bar.rect.l;
            let mut x = if outer { u.r + gap } else { u.l - gap - w };
            if x + w > m.r - e {
                x = u.l - gap - w;
            } else if x < m.l + e {
                x = u.r + gap;
            }
            (x, ((anchor.t + anchor.b) / 2 - h / 2).min(m.b - h - e).max(m.t + e), false)
        } else {
            let x = ((anchor.l + anchor.r) / 2 - w / 2).min(m.r - w - e).max(m.l + e);
            let outer = row.rect.t > bar.rect.t;
            let mut y = if outer { u.b + gap } else { u.t - gap - h };
            if y + h > m.b - e {
                y = u.t - gap - h;
            } else if y < m.t + e {
                y = u.b + gap;
            }
            (x, y, y < u.t)
        })
    }

    /// What the palette must keep clear of, with the menu it was opened from: the toolbar and
    /// its row; or the ring's commands (all that lies inside them too), and with two rings
    /// the arc of tools and the arc of options that stand outside them.
    pub fn palette_keep(&self) -> Vec<Keep> {
        if self.ring_mode() {
            return self.ring_keep();
        }
        self.layout().map(|b| Keep::Box(b.rect)).into_iter().chain(self.row_layout().map(|r| Keep::Box(r.rect))).collect()
    }

    /// Where everything of the open palette is, as it is at this moment (while it changes
    /// between the dots and the ring its height is on its way).
    pub fn palette_parts(&self) -> Option<Pal> {
        if !self.palette {
            return None;
        }
        let d = self.pal_dim();
        let h_end = if self.pal_custom { d.h_ring } else { d.h_dots };
        let h = (d.h_dots as f32 + (d.h_ring - d.h_dots) as f32 * self.pal_view.val().clamp(0.0, 1.0)).round() as i32;
        let (x, y, hangs) = if self.ring_mode() { self.ring_palette_at(d.w, h_end)? } else { self.bar_palette_at(d.w, h_end)? };
        let y = if hangs { y + h_end - h } else { y };
        let rect = R { l: x, t: y, r: x + d.w, b: y + h };
        let pills = rect.b - d.pad - d.pill_h;
        let pick = R { l: x + d.pad, t: pills, r: x + d.pad + d.pick_w, b: pills + d.pill_h };
        let custom = R { l: pick.r + d.gap, t: pills, r: rect.r - d.pad, b: pills + d.pill_h };
        let label = (x + d.pad + self.ux(4.0), y + d.pad + 2 * d.cell_h + self.ux(6.0));
        let mut p = Pal { rect, dots: Vec::new(), empty: Vec::new(), label, pick, custom, wheel: None };
        if self.pal_custom {
            let (cx, cy) = (x + d.w / 2, y + d.pad + self.ux(60.0));
            let sc = self.ui();
            let (tw, th) = (self.ux(15.0), self.ux(20.0));
            let l0 = cx - (TONES.len() as i32 * tw) / 2;
            let tones = TONES.iter().enumerate().map(|(i, l)| (hsl(self.pal_hue, self.pal_sat, *l), R { l: l0 + i as i32 * tw, t: cy - self.ux(11.0), r: l0 + (i as i32 + 1) * tw, b: cy - self.ux(11.0) + th })).collect();
            // (the slider keeps to the pills, the ring to the top: neither runs into the other
            // while the panel grows)
            let sat = R { l: x + d.pad, t: pills - self.ux(8.0) - self.ux(16.0), r: rect.r - d.pad, b: pills - self.ux(8.0) };
            let k = self.ux(8.0) as f32;
            p.wheel = Some(Wheel { cx, cy, r0: (46.0 * sc).round(), r1: (60.0 * sc).round(), disc: (41.0 * sc).round(), tones, sat, sat_x: (sat.l as f32 + k, sat.r as f32 - k) });
        } else {
            let cell = |col: i32, top: i32| R { l: x + d.pad + col * d.cell_w, t: top, r: x + d.pad + (col + 1) * d.cell_w, b: top + d.cell_h };
            for (i, c) in PALETTE.iter().enumerate() {
                p.dots.push((*c, cell(i as i32 % PALETTE_COLS, y + d.pad + (i as i32 / PALETTE_COLS) * d.cell_h)));
            }
            let top = label.1 + d.line + self.ux(2.0);
            // (with no colour picked yet the row holds a line of words, not six empty places:
            // `RECENT_NONE`; the panel is as high either way)
            for i in 0..crate::config::RECENT_COLORS {
                match self.recent.get(i) {
                    Some(c) => p.dots.push((*c, cell(i as i32, top))),
                    None if self.recent.is_empty() => {}
                    None => p.empty.push(cell(i as i32, top)),
                }
            }
        }
        Some(p)
    }

    /// For the review pictures (`--selftest`): the palette as a click on "More colours" opens
    /// it, with a tool in use; on the round menu beside that tool's options.
    #[allow(dead_code)]
    pub fn selftest_palette(&mut self) {
        if self.tool == Tool::None {
            self.tool = Tool::ALL[0];
        }
        if self.ring_mode() {
            let at = self.ring.as_ref().map(|r| (r.cx, r.cy)).or(self.sel.map(|s| ((s.l + s.r) / 2, (s.t + s.b) / 2)));
            if let Some((x, y)) = at {
                self.reopen_ring(x, y);
            }
        }
        self.palette = true;
        self.refresh();
    }

    /// The palette's panel and its colour dots (see `palette_parts` for all of it).
    pub fn palette_layout(&self) -> Option<(R, Vec<(u32, R)>)> {
        self.palette_parts().map(|p| (p.rect, p.dots))
    }

    /// What of the palette is lit: what the keys have reached, or else what the mouse is on.
    fn pal_hot(&self, p: &Pal) -> Option<PalHit> {
        if self.pal_drag.is_some() {
            return self.pal_drag;
        }
        self.pal_focus.or_else(|| p.hit(self.mouse.0, self.mouse.1))
    }

    /// What follows the palette from one look to the next: its opening and going, and the
    /// tile under what is pointed at, which glides from dot to dot.
    pub(super) fn pal_sync(&mut self, anim: bool) {
        if self.palette && !self.palette_was {
            self.palette_since = anim.then(crate::ui::anim::now);
            self.pal_gone = None;
        }
        if !self.palette && self.palette_was {
            // (it fades away as it stood; opened again it starts with the dots)
            self.pal_gone = self.pal_last.take().filter(|_| anim).map(|p| (crate::ui::anim::now(), p));
            self.pal_custom = false;
            self.pal_focus = None;
            self.pal_drag = None;
            self.pal_view = Glide::at(0.0);
            self.pal_hov_on = Glide::at(0.0);
        }
        self.palette_was = self.palette;
        if self.pal_gone.as_ref().map(|g| crate::ui::anim::since(g.0).as_secs_f32() >= GONE).unwrap_or(false) {
            self.pal_gone = None;
        }
        let parts = self.palette_parts();
        let hot = parts.as_ref().and_then(|p| self.pal_hot(p).and_then(|h| p.tile(h, self.ui()).map(|t| (h, t))));
        match hot {
            Some((hit, (r, round))) => {
                let (x, y) = ((r.l + r.r) as f32 / 2.0, (r.t + r.b) as f32 / 2.0);
                // (from dot to dot it glides; onto anything of another shape it is there at once)
                let dots = matches!((self.pal_hov, hit), (Some(PalHit::Dot(_)), PalHit::Dot(_)));
                if self.pal_hov_on.val() < 0.04 || !dots {
                    self.pal_hov_x = Glide::at(x);
                    self.pal_hov_y = Glide::at(y);
                }
                self.pal_hov_x.go(x, 0.12, anim);
                self.pal_hov_y.go(y, 0.12, anim);
                self.pal_hov_on.go(1.0, HOVER_IN, anim);
                self.pal_hov = Some(hit);
                self.pal_hov_box = (r.w() as f32, r.h() as f32, round);
            }
            None => self.pal_hov_on.go(0.0, HOVER_OUT, anim),
        }
        if parts.is_some() {
            self.pal_last = parts;
        }
    }

    /// Whether the palette is still moving (it goes, it changes its view, its tile glides).
    pub(super) fn pal_busy(&self) -> bool {
        self.pal_gone.as_ref().map(|g| crate::ui::anim::since(g.0).as_secs_f32() < GONE).unwrap_or(false) || self.pal_view.busy() || (self.palette && (self.pal_hov_x.busy() || self.pal_hov_y.busy() || self.pal_hov_on.busy()))
    }

    /// What the palette and the loupe cover, for repainting: also the panel that is fading away.
    pub(super) fn pal_extent(&self) -> Option<R> {
        let join = |a: Option<R>, b: Option<R>| match (a, b) {
            (Some(a), Some(b)) => Some(R { l: a.l.min(b.l), t: a.t.min(b.t), r: a.r.max(b.r), b: a.b.max(b.b) }),
            (a, b) => a.or(b),
        };
        let m = self.ux(50.0);
        let grown = |r: R| R { l: r.l - m, t: r.t - m, r: r.r + m, b: r.b + m };
        let e = join(self.palette_parts().map(|p| grown(p.rect)), self.pal_gone.as_ref().map(|g| grown(g.1.rect)));
        join(e, self.loupe().map(|l| grown(l.whole)))
    }

    /// A colour of the palette was chosen: it is the colour from now on, a custom one is kept
    /// under "Recent", and the palette closes.
    fn pal_take(&mut self, c: u32, custom: bool) {
        self.set_color(c);
        if custom {
            self.remember_color(c);
        }
        self.palette = false;
        // (on the round menu a colour from the palette starts the tool, as a dot does)
        if self.ring_live() {
            match self.ring.as_ref().and_then(|r| r.opts.as_ref()).map(|o| o.tool) {
                Some(t) if t != Tool::None => self.ring_use_tool(t),
                _ => self.close_ring(),
            }
        }
    }

    /// Keeps a custom colour under "Recent", the newest first and each once, also for the
    /// next capture. The palette's own twelve are always there and are not kept twice.
    pub fn remember_color(&mut self, c: u32) {
        let c = c & 0xffffff;
        if PALETTE.contains(&c) {
            return;
        }
        crate::config::recent_color(&mut self.recent, c);
        if crate::config::get().recent_colors != self.recent {
            let list = self.recent.clone();
            crate::config::update(|cfg| cfg.recent_colors = list);
        }
    }

    /// "Custom" opens the ring of hues in the panel (`on`), or goes back to the dots. The ring
    /// starts at the colour in use (a grey has no hue: it starts at blue, fully coloured).
    pub fn palette_custom(&mut self, on: bool) {
        let anim = self.animate && !crate::ui::anim::reduced();
        self.pal_custom = on;
        if self.pal_custom {
            let (h, s, _) = to_hsl(self.color);
            (self.pal_hue, self.pal_sat) = if s < 0.12 { (212.0, 0.9) } else { (h, s) };
        }
        self.pal_view.go(if self.pal_custom { 1.0 } else { 0.0 }, TURN, anim);
    }

    /// "Pick from screen": the palette (and the round menu) step away, and the next click on
    /// the picture takes the colour under it. The tool the options belonged to is in use.
    fn dropper_begin(&mut self) {
        self.palette = false;
        if self.ring_live() {
            match self.ring.as_ref().and_then(|r| r.opts.as_ref()).map(|o| o.tool) {
                Some(t) if t != Tool::None => self.ring_use_tool(t),
                _ => self.close_ring(),
            }
        }
        self.dropper = true;
    }

    /// The ring's handle or the slider's knob follows the mouse.
    fn pal_drag_to(&mut self, x: i32, y: i32) {
        let Some(w) = self.palette_parts().and_then(|p| p.wheel) else { return };
        match self.pal_drag {
            Some(PalHit::Hue) => {
                let (dx, dy) = (x as f32 + 0.5 - w.cx as f32, y as f32 + 0.5 - w.cy as f32);
                if dx.abs() + dy.abs() > 0.5 {
                    self.pal_hue = hue_at(dx, dy);
                }
            }
            Some(PalHit::Sat) => self.pal_sat = ((x as f32 + 0.5 - w.sat_x.0) / (w.sat_x.1 - w.sat_x.0).max(1.0)).clamp(0.0, 1.0),
            _ => {}
        }
    }

    /// The mouse moved while the palette's ring or slider is held. False: nothing is held.
    pub(super) fn pal_moved(&mut self, x: i32, y: i32) -> bool {
        if self.pal_drag.is_none() {
            // (the mouse takes over from the keys once it reaches something)
            if self.pal_focus.is_some() && self.palette_parts().map(|p| p.hit(x, y).is_some()).unwrap_or(false) {
                self.pal_focus = None;
            }
            return false;
        }
        self.pal_drag_to(x, y);
        true
    }

    /// The button was let go: the ring's handle or the slider's knob stays. False: none was held.
    pub(super) fn pal_up(&mut self) -> bool {
        self.pal_drag.take().is_some()
    }

    /// Does what `hit` is for: by a click at (x, y), or by Enter (`at` None).
    fn pal_act(&mut self, hit: PalHit, p: &Pal, at: Option<(i32, i32)>) {
        let tone = |i: usize| p.wheel.as_ref().and_then(|w| w.tones.get(i)).map(|t| t.0);
        match hit {
            PalHit::Dot(i) => {
                if let Some((c, _)) = p.dots.get(i) {
                    self.pal_take(*c, i >= PALETTE.len());
                }
            }
            PalHit::Tone(i) => {
                if let Some(c) = tone(i) {
                    self.pal_take(c, true);
                }
            }
            PalHit::Pick => self.dropper_begin(),
            PalHit::Custom => self.palette_custom(!self.pal_custom),
            PalHit::Hue | PalHit::Sat => match at {
                // (a press takes hold: the hue or the saturation follows the mouse at once)
                Some((x, y)) => {
                    self.pal_drag = Some(hit);
                    self.pal_drag_to(x, y);
                }
                // (Enter on the ring or the slider takes the middle tone)
                None => {
                    if let Some(c) = tone(TONES.len() / 2) {
                        self.pal_take(c, true);
                    }
                }
            },
        }
    }

    /// A press with the palette open. None: the palette closed and the press goes on to what
    /// lies under it.
    pub(super) fn palette_down(&mut self, x: i32, y: i32) -> Option<Action> {
        let p = self.palette_parts()?;
        if let Some(hit) = p.hit(x, y) {
            self.pal_focus = None;
            self.pal_act(hit, &p, Some((x, y)));
            return Some(Action::None);
        }
        // (on the panel between its parts: nothing, and it stays)
        if p.rect.has(x, y) {
            return Some(Action::None);
        }
        self.palette = false;
        if self.bar_hit(x, y).0 == Some(Btn::Palette) {
            return Some(Action::None);
        }
        // (outside the selection the click only closes the palette: it used to start a new
        // selection there and throw the old one away)
        if !self.sel.map(|s| s.has(x, y)).unwrap_or(false) && !self.bar_hit(x, y).1 {
            return Some(Action::None);
        }
        None
    }

    /// A key with the palette open or the eyedropper out. The arrows go from part to part (on
    /// the ring and the slider, left and right turn the hue and the saturation; finer with
    /// Shift), Enter takes what they reached, Esc closes. None: the key is not the palette's.
    pub(super) fn palette_key(&mut self, k: Key, shift: bool) -> Option<Action> {
        // The eyedropper: the arrows move the point it samples (a pixel at a time, ten with
        // Shift), Enter takes the colour there as a click would, Esc puts it away. (Enter used
        // to copy the whole capture, and the arrows moved the selection under the loupe.)
        if self.dropper {
            let step = if shift { 10 } else { 1 };
            let (x, y) = self.mouse;
            let to = match k {
                Key::Esc => {
                    self.dropper = false;
                    self.refresh();
                    return Some(Action::None);
                }
                Key::Enter => {
                    self.dropper_down(x, y);
                    self.refresh();
                    return Some(Action::None);
                }
                Key::Left => (x - step, y),
                Key::Right => (x + step, y),
                Key::Up => (x, y - step),
                Key::Down => (x, y + step),
                _ => return None,
            };
            self.mouse = (to.0.clamp(0, self.shot.w - 1), to.1.clamp(0, self.shot.h - 1));
            self.refresh();
            return Some(Action::None);
        }
        let p = self.palette_parts()?;
        use PalHit::*;
        let ring = p.wheel.is_some();
        // (what the keys reached in the other view is not there any more)
        let focus = self.pal_focus.filter(|f| match f {
            Dot(i) => !ring && *i < p.dots.len(),
            Hue | Tone(_) | Sat => ring,
            Pick | Custom => true,
        });
        let (dx, dy) = match k {
            Key::Esc => {
                self.palette = false;
                self.refresh();
                return Some(Action::None);
            }
            Key::Enter => {
                // (with nothing reached by the keys, Enter is what it always is)
                let f = focus?;
                self.pal_act(f, &p, None);
                self.refresh();
                return Some(Action::None);
            }
            Key::Left => (-1, 0),
            Key::Right => (1, 0),
            Key::Up => (0, -1),
            Key::Down => (0, 1),
            _ => return None,
        };
        let cols = PALETTE_COLS as usize;
        let recent = p.dots.len().saturating_sub(PALETTE.len());
        // (from a pill up: the dot above it, or the slider)
        let above = |col: usize| {
            if ring {
                Sat
            } else if recent > 0 {
                Dot(PALETTE.len() + col.min(recent - 1))
            } else {
                Dot(cols + col)
            }
        };
        self.pal_focus = Some(match focus {
            None if ring => Hue,
            None => Dot(p.dots.iter().position(|(c, _)| *c == self.color).unwrap_or(0)),
            Some(Dot(i)) => {
                let (row, col) = if i < PALETTE.len() { (i / cols, i % cols) } else { (2, i - PALETTE.len()) };
                if dx != 0 {
                    let len = if row == 2 { recent } else { cols } as i32;
                    let c = (col as i32 + dx).clamp(0, len - 1) as usize;
                    Dot(if row == 2 { PALETTE.len() + c } else { row * cols + c })
                } else {
                    match row as i32 + dy {
                        -1 => Dot(i),
                        0 => Dot(col),
                        1 => Dot(cols + col),
                        2 if recent > 0 => Dot(PALETTE.len() + col.min(recent - 1)),
                        _ if col < cols / 2 => Pick,
                        _ => Custom,
                    }
                }
            }
            Some(Pick) if dx > 0 => Custom,
            Some(Pick) if dy < 0 => above(1),
            Some(Pick) => Pick,
            Some(Custom) if dx < 0 => Pick,
            Some(Custom) if dy < 0 => above(4),
            Some(Custom) => Custom,
            Some(Hue) if dx != 0 => {
                self.pal_hue = (self.pal_hue + dx as f32 * if shift { 1.0 } else { 6.0 }).rem_euclid(360.0);
                Hue
            }
            Some(Hue) if dy > 0 => Tone(TONES.len() / 2),
            Some(Hue) => Hue,
            Some(Tone(i)) if dx != 0 => Tone((i as i32 + dx).clamp(0, TONES.len() as i32 - 1) as usize),
            Some(Tone(_)) if dy < 0 => Hue,
            Some(Tone(_)) => Sat,
            Some(Sat) if dx != 0 => {
                self.pal_sat = (self.pal_sat + dx as f32 * if shift { 0.02 } else { 0.1 }).clamp(0.0, 1.0);
                Sat
            }
            Some(Sat) if dy < 0 => Tone(TONES.len() / 2),
            Some(Sat) => Custom,
        });
        self.refresh();
        Some(Action::None)
    }

    /// A press with the eyedropper out: on the picture it takes the colour of the captured
    /// pixel under it (the shot the overlay holds, not the screen as it is now), which is the
    /// colour from now on and kept under "Recent". True: the press was the eyedropper's. On
    /// the toolbar the eyedropper is put away and the press is the toolbar's.
    pub(super) fn dropper_down(&mut self, x: i32, y: i32) -> bool {
        if !self.dropper {
            return false;
        }
        self.dropper = false;
        if self.bar_hit(x, y).1 {
            return false;
        }
        if let Some(c) = self.color_at(x.clamp(0, self.shot.w - 1), y.clamp(0, self.shot.h - 1)) {
            self.set_color(c);
            self.remember_color(c);
        }
        true
    }

    /// Whether the pointer is the eyedropper now (over the toolbar it is the toolbar's hand).
    pub(super) fn dropping(&self) -> bool {
        self.dropper && !self.bar_hit(self.mouse.0, self.mouse.1).1
    }

    /// The palette, open or fading away.
    pub(super) fn draw_palette(&self, pm: &mut PixmapMut) {
        let (p, shown, t) = match (self.palette_parts(), &self.pal_gone) {
            (Some(p), _) => {
                let t = self.palette_since.map(|s| crate::ui::anim::since(s).as_secs_f32()).unwrap_or(1.0);
                (p, ease_out(t / 0.16), t)
            }
            (None, Some((since, p))) => {
                let k = crate::ui::anim::since(since).as_secs_f32() / GONE;
                if k >= 1.0 {
                    return;
                }
                (p.clone(), 1.0 - ease_out(k), 1.0)
            }
            _ => return,
        };
        let m = self.ux(34.0);
        let r = p.rect;
        ghost(pm, R { l: r.l - m, t: r.t - m, r: r.r + m, b: r.b + m }, shown, |pm| self.paint_palette(pm, &p, t));
    }

    /// The panel and all that is on it; `t` is how long it has been open, in seconds.
    fn paint_palette(&self, pm: &mut PixmapMut, p: &Pal, t: f32) {
        let sc = self.ui();
        let (w, h) = (self.shot.w, self.shot.h);
        let r = p.rect;
        let live = self.palette;
        let hot = if live { self.pal_hot(p) } else { None };
        let bd = glass::backdrop(pm.as_ref().data(), w as usize, h as usize, r.l, r.t, r.w(), r.h());
        glass::panel(pm, bd.as_ref(), r.l as f32, r.t as f32, r.w() as f32, r.h() as f32, 12.0 * sc, sc, 160);
        let mid = |r: &R| ((r.l + r.r) as f32 / 2.0, (r.t + r.b) as f32 / 2.0);
        // The two pills, and on them (and on the dots) the glowing tile of what is pointed at.
        for (hit, pr) in [(PalHit::Pick, p.pick), (PalHit::Custom, p.custom)] {
            let (x, y, pw, ph) = (pr.l as f32, pr.t as f32, pr.w() as f32, pr.h() as f32);
            if hit == PalHit::Custom && p.wheel.is_some() {
                in_use_tile(pm, x, y, pw, ph, ph / 2.0, 1.0);
            } else {
                fill_rrect(pm, x, y, pw, ph, ph / 2.0, layer(), la(16));
                stroke_rrect(pm, x, y, pw, ph, ph / 2.0, 1.0, layer(), la(36));
            }
        }
        let on = if live { self.pal_hov_on.val() } else { 0.0 };
        if on > 0.01 {
            let (tw, th, round) = self.pal_hov_box;
            hover_tile(pm, (self.pal_hov_x.val() - tw / 2.0).round(), (self.pal_hov_y.val() - th / 2.0).round(), tw, th, round, on, false, true, sc);
        }
        let line = text::measure("Recent", Font::Small, sc).1;
        for (hit, pr, word) in [(PalHit::Pick, p.pick, "Pick from screen"), (PalHit::Custom, p.custom, "Custom")] {
            let lit = hot == Some(hit) && on > 0.5;
            let fg = if lit {
                lit_ink(false)
            } else if hit == PalHit::Custom && p.wheel.is_some() {
                tool_ink()
            } else {
                ink()
            };
            let icon = self.ux(if hit == PalHit::Pick { 16.0 } else { 12.0 });
            let tw = text::measure(word, Font::Small, sc).0;
            let x = pr.l + (pr.w() - icon - self.ux(5.0) - tw) / 2;
            let cy = (pr.t + pr.b) as f32 / 2.0;
            if hit == PalHit::Pick {
                draw_icon(pm, Icon::Dropper, x as f32 + icon as f32 / 2.0, cy, icon as f32, fg);
            } else {
                draw_spectrum_dot(pm, x as f32 + icon as f32 / 2.0, cy, 5.5 * sc);
            }
            text::draw(pm.data_mut(), w, h, x + icon + self.ux(5.0), pr.t + (pr.h() - line) / 2, word, Font::Small, fg, 255, sc);
        }
        // What is above the pills comes in as the panel changes between the dots and the ring.
        let v = self.pal_view.val().clamp(0.0, 1.0);
        let there = (if p.wheel.is_some() { v - 0.35 } else { 0.65 - v } / 0.65).clamp(0.0, 1.0);
        ghost(pm, R { l: r.l, t: r.t, r: r.r, b: p.pick.t }, there, |pm| {
            for (i, (c, cr)) in p.dots.iter().enumerate() {
                // (they arrive row by row; the one pointed at grows a little)
                let row = if i < PALETTE.len() { i as i32 / PALETTE_COLS } else { 2 };
                let k = radial_pop((t - 0.02 - row as f32 * 0.03) / 0.16);
                if k < 0.05 {
                    continue;
                }
                let lit = hot == Some(PalHit::Dot(i));
                let (cx, cy) = mid(cr);
                let rad = 8.0 * sc * k * if lit { 1.12 } else { 1.0 };
                fill_circle(pm, cx, cy, rad, *c, 255);
                stroke_circle(pm, cx, cy, rad, 1.0, layer(), la(70));
                // The colour in use: the outline of what is chosen, as on the row and the ring.
                if *c == self.color && k > 0.9 {
                    chosen_ring(pm, cx, cy, rad, sc, lit && on > 0.5);
                }
            }
            for cr in &p.empty {
                let (cx, cy) = mid(cr);
                stroke_circle(pm, cx, cy, 8.0 * sc, 1.0, layer(), la(34));
            }
            let Some(wh) = &p.wheel else {
                text::draw(pm.data_mut(), w, h, p.label.0, p.label.1, "Recent", Font::Small, muted(), 255, sc);
                if self.recent.is_empty() {
                    let d = self.pal_dim();
                    let top = p.label.1 + d.line + self.ux(2.0);
                    text::draw(pm.data_mut(), w, h, p.label.0, top + (d.cell_h - d.line) / 2, RECENT_NONE, Font::Small, faint(), 255, sc);
                }
                return;
            };
            let (cx, cy) = (wh.cx as f32, wh.cy as f32);
            hue_ring(pm, cx, cy, wh.r0, wh.r1, 0.0);
            stroke_circle(pm, cx, cy, wh.r1, 1.0, layer(), la(60));
            stroke_circle(pm, cx, cy, wh.r0, 1.0, layer(), la(60));
            // The glass disc in its middle, as the round menu's middle.
            fill_circle(pm, cx, cy, wh.disc, layer(), la(14));
            stroke_circle(pm, cx, cy, wh.disc, 1.0, layer(), la(36));
            // The white handle, on the hue chosen.
            let a = (self.pal_hue - 90.0).to_radians();
            let rm = (wh.r0 + wh.r1) / 2.0;
            let (hx, hy) = (cx + a.cos() * rm, cy + a.sin() * rm);
            let hr = ((wh.r1 - wh.r0) / 2.0 + 2.0 * sc) * if hot == Some(PalHit::Hue) { 1.12 } else { 1.0 };
            fill_circle(pm, hx, hy + sc, hr + sc, 0x000000, 70);
            fill_circle(pm, hx, hy, hr, 0xffffff, 255);
            fill_circle(pm, hx, hy, hr - 2.5 * sc, hsl(self.pal_hue, 0.92, 0.54), 255);
            // Five tones of it, lighter to darker; over them its name, under them the colour
            // of the tone pointed at (or of the middle one).
            let mut shown = wh.tones.get(TONES.len() / 2).map(|t| t.0).unwrap_or(self.color);
            for (i, (c, tr)) in wh.tones.iter().enumerate() {
                let lit = hot == Some(PalHit::Tone(i));
                if lit {
                    shown = *c;
                }
                let (tx, ty) = mid(tr);
                let rad = 6.0 * sc * if lit { 1.12 } else { 1.0 };
                fill_circle(pm, tx, ty, rad, *c, 255);
                stroke_circle(pm, tx, ty, rad, 1.0, layer(), la(70));
                if *c == self.color {
                    chosen_ring(pm, tx, ty, rad, sc, lit && on > 0.5);
                }
            }
            if let Some((_, first)) = wh.tones.first() {
                let name = hue_name(self.pal_hue, self.pal_sat);
                let nw = text::measure(name, Font::Small, sc).0;
                text::draw(pm.data_mut(), w, h, wh.cx - nw / 2, first.t - line - self.ux(1.0), name, Font::Small, muted(), 255, sc);
                let hex = format!("#{:06X}", shown);
                let hw = text::measure(&hex, Font::Small, sc).0;
                text::draw(pm.data_mut(), w, h, wh.cx - hw / 2, first.b + self.ux(1.0), &hex, Font::Small, ink(), 255, sc);
            }
            // The saturation: from grey to the full colour.
            let (x0, x1) = wh.sat_x;
            let ym = (wh.sat.t + wh.sat.b) as f32 / 2.0;
            if let Some(path) = rrect(x0 - 2.0 * sc, ym - 2.0 * sc, x1 - x0 + 4.0 * sc, 4.0 * sc, 2.0 * sc) {
                let stops = vec![tiny_skia::GradientStop::new(0.0, col(hsl(self.pal_hue, 0.0, 0.54), 255)), tiny_skia::GradientStop::new(1.0, col(hsl(self.pal_hue, 1.0, 0.54), 255))];
                if let Some(shader) = tiny_skia::LinearGradient::new((x0, ym).into(), (x1, ym).into(), stops, tiny_skia::SpreadMode::Pad, tiny_skia::Transform::identity()) {
                    let paint = tiny_skia::Paint { shader, anti_alias: true, ..Default::default() };
                    pm.fill_path(&path, &paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
                }
            }
            let kx = x0 + (x1 - x0) * self.pal_sat;
            let kr = 6.0 * sc * if hot == Some(PalHit::Sat) { 1.15 } else { 1.0 };
            fill_circle(pm, kx, ym, kr + 1.0, 0x000000, 70);
            fill_circle(pm, kx, ym, kr, 0xffffff, 255);
        });
    }

    /// The loupe of the eyedropper, when it shows: round, beside the pointer, kept on the
    /// pointer's screen, with the colour's hex under it.
    pub fn loupe(&self) -> Option<Loupe> {
        if !self.dropping() {
            return None;
        }
        let (mx, my) = self.mouse;
        if !self.bounds().has(mx, my) {
            return None;
        }
        // (cells of an even size, so that the middle one sits evenly round the middle)
        let cell = (self.px(8.0).max(4) + 1) & !1;
        let rad = cell * 11 / 2;
        let (rim, gap, off) = (self.px(5.0), self.px(8.0), self.px(20.0));
        let (pw, ph) = self.pill_size("#000000");
        let (bw, bh) = ((2 * (rad + rim)).max(pw), 2 * (rad + rim) + gap + ph);
        let m = self.monitor_of(R { l: mx, t: my, r: mx + 1, b: my + 1 });
        let mut x = mx + off;
        if x + bw > m.r {
            x = mx - off - bw;
        }
        let mut y = my - off - bh;
        if y < m.t {
            y = my + off;
        }
        let (x, y) = (x.min(m.r - bw).max(m.l), y.min(m.b - bh).max(m.t));
        let (cx, cy) = (x + bw / 2, y + rim + rad);
        Some(Loupe { cx, cy, rad, cell, rim, pill: R { l: cx - pw / 2, t: cy + rad + rim + gap, r: cx - pw / 2 + pw, b: y + bh }, whole: R { l: x, t: y, r: x + bw, b: y + bh } })
    }

    /// The captured pixel the loupe shows at (x, y) of the overlay: the one under the pointer
    /// in the loupe's middle, its neighbours around it, each `cell` wide.
    pub fn loupe_pixel(&self, l: &Loupe, x: i32, y: i32) -> (i32, i32) {
        let (mx, my) = self.mouse;
        (mx + (x - (l.cx - l.cell / 2)).div_euclid(l.cell), my + (y - (l.cy - l.cell / 2)).div_euclid(l.cell))
    }

    /// The eyedropper's loupe: the captured pixels round the pointer, large, in a round glass
    /// with a rim in the colour under the pointer; that pixel framed; the colour's hex below.
    pub(super) fn draw_dropper(&self, pm: &mut PixmapMut) {
        let Some(l) = self.loupe() else { return };
        let (mx, my) = self.mouse;
        let Some(rgb) = self.color_at(mx, my) else { return };
        let sc = self.scale;
        let (w, h) = (self.shot.w, self.shot.h);
        let (cx, cy, rad, rim) = (l.cx as f32, l.cy as f32, l.rad as f32, l.rim as f32);
        // A soft shadow under it, as under every glass panel.
        for i in (1..=10).rev() {
            let f = 1.0 - i as f32 / 11.0;
            fill_circle(pm, cx, cy + 5.0 * sc, rad + rim + i as f32 * 1.6 * sc, 0x000000, (12.0 * f * f).round().max(1.0) as u8);
        }
        // The rim in the colour, then the pixels inside it (each worked out by itself: the
        // circle cuts through the cells).
        fill_circle(pm, cx, cy, rad + rim, rgb, 255);
        {
            let data = pm.data_mut();
            for y in (l.cy - l.rad - 1).max(0)..(l.cy + l.rad + 1).min(h) {
                for x in (l.cx - l.rad - 1).max(0)..(l.cx + l.rad + 1).min(w) {
                    let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                    let cover = (rad - d + 0.5).clamp(0.0, 1.0);
                    if cover <= 0.0 {
                        continue;
                    }
                    let (sx, sy) = self.loupe_pixel(&l, x, y);
                    // (beyond the screen it stays dark)
                    let c = self.color_at(sx, sy).unwrap_or(0x101010);
                    let i = ((y * w + x) * 4) as usize;
                    for (j, v) in [c & 0xff, (c >> 8) & 0xff, (c >> 16) & 0xff, 255].into_iter().enumerate() {
                        let old = data[i + j] as f32;
                        data[i + j] = (old + (v as f32 - old) * cover).round() as u8;
                    }
                }
            }
        }
        // Hairlines that show the rim on any colour: dark outside, light on both its edges.
        stroke_circle(pm, cx, cy, rad + rim + 0.5, 1.0, 0x000000, 120);
        stroke_circle(pm, cx, cy, rad + rim - 0.5, 1.0, 0xffffff, 150);
        stroke_circle(pm, cx, cy, rad, 1.0, 0xffffff, 200);
        // The pixel under the pointer: framed black and white, to show on any colour.
        let t = sc.round().max(1.0);
        let (fx, fy, fc) = ((l.cx - l.cell / 2) as f32, (l.cy - l.cell / 2) as f32, l.cell as f32);
        stroke_rrect(pm, fx - t, fy - t, fc + 2.0 * t, fc + 2.0 * t, 0.01, t, 0x000000, 200);
        stroke_rrect(pm, fx, fy, fc, fc, 0.01, t, 0xffffff, 230);
        let hex = format!("#{:06X}", rgb);
        let (tx, ty) = self.pill(pm, &hex, l.pill.l, l.pill.t);
        text::draw(pm.data_mut(), w, h, tx, ty, &hex, Font::Small, ink(), 255, sc);
    }
}

/// Where the eyedropper's loupe is: its middle, the radius of its glass, how large it shows a
/// pixel, the width of its rim, the pill with the hex under it, and all of it together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loupe {
    pub cx: i32,
    pub cy: i32,
    pub rad: i32,
    pub cell: i32,
    pub rim: i32,
    pub pill: R,
    pub whole: R,
}
