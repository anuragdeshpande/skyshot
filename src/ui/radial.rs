//! The round menu (Settings > Menu): once an area is chosen, the commands lie in a ring of
//! glass around the pointer instead of on the toolbar. Moving towards a command lights it, a
//! click (or letting go of the button) runs it. A drawing tool opens one more ring outward, with
//! its variants, the colours and the size. Two layouts: one ring, with the drawing tools in an
//! inner band; or two, where "Mark up" opens an arc of the tools outside the commands.
//!
//! The part of the ring towards the pointer is solid; the far side goes see-through, so that
//! what is under it still shows. Right-click opens the ring again; pressing on the selection's
//! edges or dragging it puts the ring aside until the button is let go.
//!
//! This is a part of the overlay (a child module: it reaches the overlay's own fields).

use super::*;
use crate::ui::anim::{ease_out, Glide};
use std::time::Instant;

/// "Mark up", on the ring of two: it opens the arc of drawing tools. (`Tool::None` is no tool
/// the toolbar shows, so it can stand for it.)
pub const MARKUP: Btn = Btn::Tool(Tool::None);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// One ring: the commands outside, the drawing tools in a band inside it.
    One,
    /// Two rings: "Mark up" among the commands opens an arc of the drawing tools outside them.
    Two,
}

/// The round menu chosen in Settings, if any.
pub fn chosen() -> Option<Kind> {
    match crate::config::get().capture_menu {
        1 => Some(Kind::One),
        2 => Some(Kind::Two),
        _ => None,
    }
}

/// How the round menu and the toolbar look and behave (Settings > Appearance and Menu), read when they open.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    /// Hairline outlines that light up, instead of the gliding tile on plain glass.
    pub halo: bool,
    /// 0 off, 1 spotlight, 2 near only, 3 lens (`config.menu_focus`).
    pub focus: u8,
    /// How solid the far side stays, 0.3 to 0.95.
    pub far: f32,
    /// Names along the ring; the shortcut in the middle.
    pub labels: bool,
    pub keys: bool,
    /// The most used command is lit when it opens; the most used sit first.
    pub fav: bool,
    pub order: bool,
    /// How big the toolbar and the rings are, 0.5 to 1.5 of their own size (Settings > Appearance).
    pub size: f32,
    /// Graduated sizes: the commands are largest, the tools and what opens are each a step
    /// smaller (Settings > Menu).
    pub grad: bool,
}

pub fn look() -> Look {
    let c = crate::config::get().menu();
    Look { halo: c.menu_look == 1, focus: c.menu_focus.min(3), far: c.menu_far.clamp(30, 95) as f32 / 100.0, labels: c.menu_labels, keys: c.menu_keys, fav: c.menu_fav, order: c.menu_order, size: size_of(c.menu_size), grad: c.menu_grad }
}

/// The size of the toolbar and the rings for a setting in per cent (kept within 50 to 150).
pub fn size_of(per_cent: u16) -> f32 {
    per_cent.clamp(50, 150) as f32 / 100.0
}

impl Default for Look {
    fn default() -> Look {
        Look { halo: false, focus: 1, far: 0.7, labels: false, keys: false, fav: false, order: false, size: 1.0, grad: false }
    }
}

/// How much of a thing shows, `d` (degrees round the ring, or units along the toolbar) away
/// from where the pointer is: all of it within `hold`, then smoothly less over `fall`, down to
/// `far` (with `strength` 0 all of it everywhere).
pub fn focus_alpha(d: f32, hold: f32, fall: f32, far: f32, strength: f32) -> f32 {
    let d = d.abs();
    let plateau = if d <= hold {
        1.0
    } else if d >= hold + fall {
        0.0
    } else {
        let x = (d - hold) / fall;
        1.0 - x * x * (3.0 - 2.0 * x)
    };
    1.0 - strength * (1.0 - far) * (1.0 - plateau)
}

/// The name a command is counted under (for "most used").
pub fn use_name(b: Btn) -> Option<&'static str> {
    Some(match b {
        Btn::Copy => "copy",
        Btn::Save => "save",
        Btn::Pin => "pin",
        Btn::Pdf => "pdf",
        Btn::Print => "print",
        Btn::Undo => "undo",
        Btn::Ocr => "ocr",
        Btn::Private => "private",
        Btn::Scroll => "page",
        Btn::Record => "video",
        Btn::Gif => "gif",
        Btn::Backdrop => "backdrop",
        Btn::Tool(Tool::None) => "markup",
        Btn::Tool(_) => "markup",
        _ => return None,
    })
}

/// The uses of a capture (from the ring and the toolbar), counted into the settings at once:
/// one write when the capture closes, not one for every click.
pub fn used_all(uses: &[Btn]) {
    let names: Vec<&str> = uses.iter().filter_map(|b| use_name(*b)).collect();
    if !names.is_empty() {
        crate::config::update(|c| {
            for n in names {
                *c.menu_uses.entry(n.to_string()).or_insert(0) += 1;
            }
        });
    }
}

/// The commands by use, most used first: worked out again at most once a day, so that the
/// places do not change under the hand from one capture to the next.
pub fn ranked() -> Vec<String> {
    let today = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0);
    let c = crate::config::get();
    if c.menu_ranked_day == today && !c.menu_ranked.is_empty() {
        return c.menu_ranked;
    }
    let mut v: Vec<(String, u32)> = c.menu_uses.into_iter().filter(|(_, n)| *n > 0).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let names: Vec<String> = v.into_iter().map(|(n, _)| n).collect();
    if !names.is_empty() {
        let keep = names.clone();
        crate::config::update(|c| {
            c.menu_ranked = keep;
            c.menu_ranked_day = today;
        });
    }
    names
}

/// The commands in the order the toolbar and the ring use: as they are, or the most used first
/// (Close always last).
pub fn by_use(v: Vec<Btn>, on: bool) -> Vec<Btn> {
    if !on {
        return v;
    }
    by_rank(v, &ranked())
}

/// The commands with the most used first, by `rank` (names, most used first). Delay capture,
/// Record and GIF, the three in red, and Close keep their places whatever was used: the
/// others arrange themselves in the places around them.
pub fn by_rank(v: Vec<Btn>, rank: &[String]) -> Vec<Btn> {
    ranked_but(v, rank, false)
}

/// `by_rank`; on a ring (`ring`) Whole page and Backdrop keep their places too, beside the
/// three in red: the five that open a band of choices stand side by side there, so that the
/// band stays open from one to the next (`open_arc`).
fn ranked_but(v: Vec<Btn>, rank: &[String], ring: bool) -> Vec<Btn> {
    let at = |b: &Btn| use_name(*b).and_then(|n| rank.iter().position(|x| x == n)).unwrap_or(usize::MAX);
    let fixed = |b: &Btn| trio(*b) || *b == Btn::Close || (ring && matches!(b, Btn::Scroll | Btn::Backdrop));
    let mut free: Vec<Btn> = v.iter().copied().filter(|b| !fixed(b)).collect();
    // (a stable sort: what was never used keeps its own order, after the rest)
    free.sort_by_key(|b| at(b));
    let mut free = free.into_iter();
    v.into_iter().map(|b| if fixed(&b) { b } else { free.next().unwrap_or(b) }).collect()
}

/// The rings' radii, in units: the hub, the band of commands (a), the band or arc of tools (b);
/// and how many degrees each tool takes.
struct Geo {
    hub: f32,
    a0: f32,
    a1: f32,
    b0: f32,
    b1: f32,
    tstep: f32,
    /// How thick the ring of options is.
    ow: f32,
    /// How large the icons are drawn against their own size: the commands, the tools, a tool's
    /// options, the seconds.
    sa: f32,
    sb: f32,
    so: f32,
    sd: f32,
}

/// With `grad` ("Graduated sizes") the bands differ. Ring with tools: the tools' band is the
/// thinnest, a band that opens takes the second width, and the commands' is the widest (and
/// widens again when it steps out). Compact ring: each arc further out is a step smaller.
fn geo(k: Kind, grad: bool) -> Geo {
    match (k, grad) {
        (Kind::Two, false) => Geo { hub: 46.0, a0: 88.0, a1: 132.0, b0: 138.0, b1: 182.0, tstep: 17.0, ow: OPT_W, sa: 1.0, sb: 1.0, so: 1.0, sd: 1.0 },
        (Kind::Two, true) => Geo { hub: 46.0, a0: 88.0, a1: 136.0, b0: 142.0, b1: 182.0, tstep: 17.0, ow: 34.0, sa: 1.12, sb: 0.9, so: 0.8, sd: 0.9 },
        (Kind::One, false) => Geo { hub: 42.0, b0: 47.0, b1: 91.0, a0: 96.0, a1: 140.0, tstep: 360.0 / 7.0, ow: OPT_W, sa: 1.0, sb: 1.0, so: 1.0, sd: 1.0 },
        (Kind::One, true) => Geo { hub: 42.0, b0: 47.0, b1: 83.0, a0: 88.0, a1: 136.0, tstep: 360.0 / 7.0, ow: 42.0, sa: 1.1, sb: 0.86, so: 1.0, sd: 1.0 },
    }
}

/// How far from its middle a ring reaches at the most, in units: with everything that can
/// open on it open. The ring with tools: its commands stepped out for a band inside them. The
/// compact ring: a tool's options outside its arc of tools. And the names along the edge, the
/// glow of what is lit and the near part of the shadow: 10 units more.
pub fn reach_units(k: Kind, grad: bool) -> f32 {
    let g = geo(k, grad);
    let out = match k {
        Kind::One => g.a1 + Ring::step(&g, grad) + if grad { 4.0 } else { 0.0 },
        Kind::Two => g.b1 + OPT_GAP + g.ow,
    };
    out + 10.0
}

/// The empty middle, in units: closer than this the pointer means nothing (a little less once
/// something is lit, so it does not flicker on the edge).
const DEAD_IN: f32 = 24.0;
const DEAD_OUT: f32 = 18.0;
/// How long the ring takes to draw itself, the whole opening, the tool arc and a ring of options
/// to open, how long the pointer rests on a tool before its options open, and the closing; s.
const SWEEP: f32 = 0.25;
const OPEN: f32 = 0.43;
const SUB: f32 = 0.30;
const DWELL: f32 = 0.25;
const CLOSE: f32 = 0.25;
/// With less motion asked for: how long it dissolves in and out (s).
const DISSOLVE: f32 = 0.13;
/// The ring that comes back by itself after a mark was drawn: it fades in over this long (s),
/// its icons coming no further than this (units), instead of drawing itself again. The hand
/// is on its way to Copy or Save by then; the first opening, and one asked for with the right
/// button, keep the whole entrance.
const RETURN: f32 = 0.14;
const RETURN_TRAVEL: f32 = 3.0;
/// How far the icons travel in the whole entrance (units).
const TRAVEL: f32 = 10.0;
/// How much of a command's or a tool's icon shows at the least while another one is lit and
/// while it lies on the far side: enough to tell at a glance from one that cannot be used,
/// which shows this much (`GLYPH_OFF`). On the far side the two used to be nearly the same grey.
const GLYPH_FAR: f32 = 0.78;
const GLYPH_OFF: f32 = 0.35;
/// The ring of options: how far outside the last band it begins, and how thick it is (units).
const OPT_GAP: f32 = 6.0;
const OPT_W: f32 = 40.0;
/// One ring, where a tool's options lie in the room the commands make by stepping out. Opening:
/// the commands go first (`PUSH`), the options begin `OPT_WAIT` later and unfold over `SUB`,
/// never further out than the room there is (0.38 s in all). Closing runs the other way: the
/// options fold back into their tool over `FOLD`, and `BACK_WAIT` after they began the commands
/// step back (0.35 s in all). Seconds.
const PUSH: f32 = 0.28;
const OPT_WAIT: f32 = 0.08;
const FOLD: f32 = 0.14;
const BACK_WAIT: f32 = 0.07;
/// A tool's options following another tool's: the band stays open (the commands of the ring
/// with tools stay stepped out) and its arc moves over to the new tool while the old choices
/// fade out and the new ones in, over `SWAP`. On a tool that has no options the open ones stay
/// for `LINGER` before they fold away, so that passing over it does not fold and unfold them. s.
const SWAP: f32 = 0.14;
const LINGER: f32 = 0.2;
/// How long the pointer lies on a neighbour, where it may only be passing on its way to the
/// choices that stand open, before that neighbour takes over (s).
const PASS: f32 = 0.13;

/// "Now", the first of the seconds: how large its dot is (units; a recording's is 5) and how
/// long one breath of its glow takes while it is pointed at (s), as round the seconds after it.
pub const NOW_DOT: f32 = 6.0;
const NOW_BEAT: f32 = 1.1;

#[cfg(test)]
thread_local! {
    /// For the tests: every chip of the red commands as drawn in the last frames (its choice,
    /// its middle x and y, its size, how much it shows, whether its arc is the live one).
    pub static CHIPS_DRAWN: std::cell::RefCell<Vec<(Btn, f32, f32, f32, f32, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// And where each one's icon and word were drawn (icon x, y; word x, y).
    pub static WORDS_DRAWN: std::cell::RefCell<Vec<(Btn, f32, f32, f32, f32)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// And the middle of the open arc as drawn with them (degrees).
    pub static ARC_DRAWN: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

/// The ring that comes back after a drawn mark is put where it covers none of the mark: its
/// disc is counted this much wider than the band of commands, and it stays this far from the
/// pointer, so the pointer is beside the ring and not on it (units).
const CLEAR_EDGE: f32 = 6.0;
const CLEAR_GAP: f32 = 12.0;

/// Points all over a mark, for counting how much of it something covers, and where the drag
/// that drew it began (`end` is where it ended; a box began at the corner opposite).
fn mark_points(m: &Mark, end: (f32, f32)) -> (Vec<(f32, f32)>, (f32, f32)) {
    match m {
        Mark::Arrow(a) => {
            // (a new arrow is straight; a bent one goes through its middle)
            let (mx, my) = a.mid();
            let mut v = Vec::new();
            for i in 0..=16 {
                let t = i as f32 / 16.0;
                v.push((a.x1 + (mx - a.x1) * t, a.y1 + (my - a.y1) * t));
                v.push((mx + (a.x2 - mx) * t, my + (a.y2 - my) * t));
            }
            (v, (a.x1, a.y1))
        }
        Mark::Pen { pts, .. } if !pts.is_empty() => {
            let step = (pts.len() / 200).max(1);
            let mut v: Vec<(f32, f32)> = pts.iter().step_by(step).copied().collect();
            v.push(pts[pts.len() - 1]);
            (v, pts[0])
        }
        _ => {
            let (l, t, r, b) = m.bbox();
            let mut v = Vec::new();
            for i in 0..=8 {
                for j in 0..=8 {
                    v.push((l + (r - l) * i as f32 / 8.0, t + (b - t) * j as f32 / 8.0));
                }
            }
            let far = |a: f32, b: f32, p: f32| if (p - a).abs() >= (p - b).abs() { a } else { b };
            (v, (far(l, r, end.0), far(t, b, end.1)))
        }
    }
}

/// Where a disc of radius `rad` is centred to cover as few of `pts` as it can, as near `at`
/// (the pointer) as that allows. Tried: around the pointer, every direction just beside it,
/// just outside the box around the points on each side, and `start`. `fit` moves a centre onto
/// the screen; `near` says whether one is close enough to the selection. With several that
/// cover nothing the nearest wins, and of those as near the one furthest from the points
/// (straight on from an arrow, not beside it). With none that covers nothing: `start`, the far
/// end of the mark, so at least the end just drawn stays in view.
pub fn clear_spot(pts: &[(f32, f32)], start: (f32, f32), at: (f32, f32), rad: f32, gap: f32, fit: impl Fn((f32, f32)) -> (f32, f32), near: impl Fn((f32, f32)) -> bool) -> (f32, f32) {
    let covered = |c: (f32, f32)| pts.iter().filter(|p| (p.0 - c.0).hypot(p.1 - c.1) < rad).count();
    // (how far from the points, all told: the nearest one alone is the same all round an end)
    let room = |c: (f32, f32)| pts.iter().map(|p| (p.0 - c.0).hypot(p.1 - c.1)).sum::<f32>();
    let mut tries = vec![at];
    let off = rad + gap;
    for i in 0..48 {
        let a = (i as f32 * 7.5).to_radians();
        tries.push((at.0 + a.cos() * off, at.1 + a.sin() * off));
    }
    let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in pts {
        (l, t, r, b) = (l.min(p.0), t.min(p.1), r.max(p.0), b.max(p.1));
    }
    if !pts.is_empty() {
        let (px, py) = (at.0.clamp(l, r), at.1.clamp(t, b));
        tries.extend([(l - off, py), (r + off, py), (px, t - off), (px, b + off)]);
    }
    let key = |c: (f32, f32)| ((c.0 - at.0).hypot(c.1 - at.1), room(c));
    let mut best: Option<((f32, f32), (f32, f32))> = None;
    for c in tries {
        let c = fit(c);
        // (the pointer itself stays off the ring too: on it, the next press would be the ring's)
        if !near(c) || covered(c) > 0 || (c.0 - at.0).hypot(c.1 - at.1) < rad + gap / 2.0 {
            continue;
        }
        let k = key(c);
        // (nearer the pointer by more than a hair from rounding, or as near and further from
        // the mark)
        if best.map(|(_, bk)| k.0 < bk.0 - 2.0 || (k.0 <= bk.0 + 2.0 && k.1 > bk.1)).unwrap_or(true) {
            best = Some((c, k));
        }
    }
    best.map(|b| b.0).unwrap_or_else(|| fit(start))
}

/// The arc of choices that stands open on a ring: none, the drawing tools (the compact ring's
/// arc of them, or on either ring a tool's own options), or the chips of a command (the
/// seconds of the three in red, the two ways to scroll a whole page). Only ever one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Arc {
    None,
    Tools,
    Chips(Btn),
}

/// Something the pointer can light: a command, a drawing tool, a part of the ring of options.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Slot {
    Act(usize),
    Tool(usize),
    Opt(usize),
}

/// The ring of options of a tool (or of the selected mark): its parts, each with where it
/// begins and ends (degrees), and where the ring is centred.
#[derive(Clone)]
pub struct Opts {
    pub tool: Tool,
    /// What of the colours and the size applies (as `Tool::style`).
    pub style: u8,
    /// The tool it belongs to, as its place among `Tool::ALL` (None: the selected mark's).
    pub parent: Option<usize>,
    /// The seconds of a red command (now, 3 s, 5 s, 10 s) instead of a tool's options: the
    /// command, where it is among the ring's commands, and whether a click on Delay capture
    /// (or its key) opened them, so that they stay while the pointer is in the middle.
    pub cmd: Option<Btn>,
    pub owner: usize,
    pub sticky: bool,
    pub segs: Vec<(Btn, f32, f32)>,
    /// Its middle (degrees) and the angle it unfolds from.
    pub mid: f32,
    pub from: f32,
    pub span: f32,
    since: Option<Instant>,
    /// They took another tool's place (`SWAP`): the arc as it was drawn then (from and to,
    /// degrees), and since when it moves over from there.
    was: Option<(f32, f32, Instant)>,
}

pub struct Ring {
    pub kind: Kind,
    /// The centre, in the overlay's pixels.
    pub cx: i32,
    pub cy: i32,
    /// The commands, clockwise from the top.
    pub acts: Vec<Btn>,
    pub hover: Option<Slot>,
    pub opts: Option<Opts>,
    /// Options just shut, still folding away: since when, and how far open they were (only
    /// drawn; the pointer no longer means them).
    gone: Option<(Opts, Instant, f32)>,
    /// The options another tool's just took the place of (`SWAP`): only their choices are
    /// still drawn, fading out on the arc as it moves over; since when.
    faded: Option<(Opts, Instant)>,
    /// A tool without options the pointer is on while another tool's are open, and since
    /// when (`LINGER`).
    lingers: Option<(usize, Instant)>,
    /// Since when it opens (None: it is there at once) and since when it closes.
    since: Option<Instant>,
    closing: Option<Instant>,
    /// It closes because the capture leaves (`ring_leave`): within `overlay::LEAVE`.
    leave: bool,
    /// The arc of tools (two rings), 0 shut to 1 open.
    sub: Glide,
    /// The highlight on the band of commands and on the tools: its angle and how much it shows.
    wedge: Glide,
    wedge_on: Glide,
    twedge: Glide,
    twedge_on: Glide,
    /// How strongly the far side goes see-through, 0 to 1.
    focus: Glide,
    /// The pointer, seen from the centre: its angle (degrees) and distance (units).
    pub ang: f32,
    pub dist: f32,
    /// The pointer has moved since the ring opened (a ring moved in from the screen's edge
    /// waits for this, so the place it was opened from lights nothing).
    armed: bool,
    origin: (i32, i32),
    /// Opened beside the pointer, not around it (after a mark was drawn): the pointer lights
    /// nothing until it has come onto the ring.
    away: bool,
    /// It came back by itself after a mark was drawn: it fades in at once (`RETURN`) instead
    /// of drawing itself again.
    quick: bool,
    /// The keyboard leads: the pointer is not heard until it moves on.
    pub kb: bool,
    /// The button went down on the ring; the size's arc is being dragged.
    pub pressed: bool,
    pub sliding: bool,
    /// A tool the pointer rests on, and since when (its options open after `DWELL`).
    dwell: Option<(usize, Instant)>,
    /// A tool whose options Esc just shut: resting on it does not open them again until the
    /// pointer has left it (a click still does).
    rested: Option<usize>,
    /// Where the pointer last lay on what is lit itself, a tool or a command (its angle, its
    /// distance): from there on it is either heading for the choices that stand open, across
    /// a neighbour, or along the band to that neighbour (`ring_pick`).
    anchor: Option<(f32, f32)>,
    /// The commands were last sent out (`step_out`).
    stepped: bool,
    /// Which of the seconds ("now" or one of the others) is pointed at, and since when: a glow
    /// breathes round it.
    pulse: Option<(usize, Instant)>,
    pub look: Look,
    /// The most used command, lit when the ring opens ("Favourite under pointer").
    pub fav: Option<Slot>,
    /// How thick, at the least, a band of choices is (units; 0: as drawn): on a small menu the
    /// words of the choices keep a least size of their own (`CHIP_LEAST`), and the band is
    /// made as thick as they and their icons need (`Overlay::chip_least`). A tool's options,
    /// which have no words, keep their own band.
    least: f32,
    /// How thick the band that opens inside the commands is (ring with tools, units): a tool's
    /// options' own, or the choices' (`least`) while they are open, gliding between the two
    /// as the commands step out further or back.
    band: Glide,
    /// The light on the outer edge that follows the pointer: its angle and how much it shows.
    rim: Glide,
    rim_on: Glide,
    /// How far the commands have stepped out for a tool's options (one ring), 0 to 1.
    push: Glide,
    /// What the middle says, and since when (a new word slides in).
    said: std::cell::RefCell<(String, Option<Instant>)>,
    /// The names on the ring, drawn once (by word, size and colour) and lent out, not copied.
    words: std::cell::RefCell<Vec<(String, u32, u32, std::rc::Rc<tiny_skia::Pixmap>)>>,
    /// The hub's glass as last drawn: a key of all it is drawn from, what lay under it, and
    /// the picture of it (`draw_ring`). Over the same, it is put back instead of drawn again.
    hub_kept: std::cell::RefCell<Option<(u64, R, Vec<u8>, Vec<u8>)>>,
    /// The lit tiles (the one on the commands, on the tools, on the options) as last drawn,
    /// each with a key of what it is drawn from, its box, and what lay under it: the same
    /// tile over the same pixels is put back, not drawn again (its glow is four wide strokes).
    tiles_kept: [std::cell::RefCell<Option<(u64, R, Vec<u8>, Vec<u8>)>>; 3],
    /// How far the ring's box has reached at the most (units, `ring_extent`).
    ext_kept: std::cell::Cell<f32>,
    /// The blurred picture under the ring, worked out once while what is under it stays as it
    /// is (by a key of the box, the marks, the selection, the theme and the scaling).
    /// (with what the glass takes from it, `glass::stats`, worked out once with it)
    under: std::cell::RefCell<Option<(u64, Option<std::rc::Rc<(tiny_skia::Pixmap, glass::Stats)>>)>>,
    /// The ring's glass and its shadow as last drawn, each with a key of all it was drawn from
    /// (`draw_ring`), and what lay under them then (`was`): while neither changes, as when the
    /// pointer only moves over the ring, they are put back as they were instead of drawn again.
    /// Three pictures, each with the one before under it: the shadow and the bands, the arc of
    /// tools on them, the options on those; so that while the options open or fold away the
    /// bands and the arc under them are not drawn again either. And the keys of the frame
    /// before, so that only what stays for two frames is kept. Each picture comes with the
    /// part of the box where it differs from what lay under it: only that is put back.
    was: std::cell::RefCell<std::rc::Rc<Vec<u8>>>,
    kept: [std::cell::RefCell<Option<(u64, Vec<u8>, R)>>; 3],
    kept_last: [std::cell::Cell<u64>; 3],
}

/// The shortest turn from `a` to `b`, in degrees (-180 to 180).
fn turn(a: f32, b: f32) -> f32 {
    (b - a + 540.0).rem_euclid(360.0) - 180.0
}

/// A damped spring as an easing, for what pops into place (about 11 % past it).
pub fn pop(x: f32) -> f32 {
    if x >= 1.0 {
        return 1.0;
    }
    let x = x.max(0.0);
    let (a, b) = (7.0f32, 10.0f32);
    1.0 - (-a * x).exp() * ((b * x).cos() + a / b * (b * x).sin())
}

/// Points along a circle from `a0` to `a1` (degrees), at least one every 4 degrees.
fn arc_pts(cx: f32, cy: f32, r: f32, a0: f32, a1: f32) -> Vec<(f32, f32)> {
    let n = (((a1 - a0).abs() / 4.0).ceil() as usize).max(2);
    (0..=n)
        .map(|i| {
            let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// A part of a ring between the radii r0 and r1 and the angles a0 and a1 (degrees); a whole
/// ring when it goes all the way round. (The inner edge runs back the other way, so it is a
/// hole for the usual fill.)
pub(super) fn band_path(cx: f32, cy: f32, r0: f32, r1: f32, a0: f32, a1: f32) -> Option<tiny_skia::Path> {
    let mut pb = tiny_skia::PathBuilder::new();
    if a1 - a0 >= 359.9 {
        pb.push_circle(cx, cy, r1);
        let inner = arc_pts(cx, cy, r0, 360.0, 0.0);
        pb.move_to(inner[0].0, inner[0].1);
        for p in &inner[1..] {
            pb.line_to(p.0, p.1);
        }
        pb.close();
    } else {
        let outer = arc_pts(cx, cy, r1, a0, a1);
        let inner = arc_pts(cx, cy, r0, a1, a0);
        pb.move_to(outer[0].0, outer[0].1);
        for p in outer[1..].iter().chain(&inner) {
            pb.line_to(p.0, p.1);
        }
        pb.close();
    }
    pb.finish()
}

/// A rounded tile of a ring: from r0 to r1 and from a0 to a1 (degrees), with corners of radius
/// `c` and a gap of `gap` on each side that keeps its width outwards.
fn tile_path(cx: f32, cy: f32, r0: f32, r1: f32, a0: f32, a1: f32, gap: f32, c: f32) -> Option<tiny_skia::Path> {
    let h = gap / 2.0;
    let c = c.min((r1 - r0) / 2.0 - 0.5).max(0.0);
    // A point on the straight side edge `off` away from the radius at `a`, at distance `r`
    // from the centre (the side edges keep the gap's width all the way out).
    let side = |a: f32, off: f32, r: f32| {
        let ar = a.to_radians();
        let l = (r * r - off * off).max(0.0).sqrt();
        (cx + l * ar.cos() - off * ar.sin(), cy + l * ar.sin() + off * ar.cos())
    };
    let on = |r: f32, a: f32| {
        let ar = a.to_radians();
        (cx + r * ar.cos(), cy + r * ar.sin())
    };
    // where a corner's rounding begins along each arc (the angle of the side edge at that
    // radius, plus the rounding)
    let edge = |r: f32| (h / r).clamp(-1.0, 1.0).asin().to_degrees();
    let (e1, e0) = (edge(r1), edge(r0));
    let (k1, k0) = ((c / r1).to_degrees(), (c / r0.max(1.0)).to_degrees());
    if a1 - a0 <= 2.0 * (e1 + k1).max(e0 + k0) + 0.5 {
        return band_path(cx, cy, r0, r1, a0 + e1, a1 - e1);
    }
    let mut pb = tiny_skia::PathBuilder::new();
    let outer = arc_pts(cx, cy, r1, a0 + e1 + k1, a1 - e1 - k1);
    pb.move_to(outer[0].0, outer[0].1);
    for p in &outer[1..] {
        pb.line_to(p.0, p.1);
    }
    // the outer corner at a1, down the side, the inner corner
    let (kx, ky) = side(a1, -h, r1);
    let (sx, sy) = side(a1, -h, r1 - c);
    pb.quad_to(kx, ky, sx, sy);
    let (sx, sy) = side(a1, -h, r0 + c);
    pb.line_to(sx, sy);
    let (kx, ky) = side(a1, -h, r0);
    let (ex, ey) = on(r0, a1 - e0 - k0);
    pb.quad_to(kx, ky, ex, ey);
    for p in &arc_pts(cx, cy, r0, a1 - e0 - k0, a0 + e0 + k0)[1..] {
        pb.line_to(p.0, p.1);
    }
    let (kx, ky) = side(a0, h, r0);
    let (sx, sy) = side(a0, h, r0 + c);
    pb.quad_to(kx, ky, sx, sy);
    let (sx, sy) = side(a0, h, r1 - c);
    pb.line_to(sx, sy);
    let (kx, ky) = side(a0, h, r1);
    pb.quad_to(kx, ky, outer[0].0, outer[0].1);
    pb.close();
    pb.finish()
}

/// An arc of glass that opens on a ring (the tools' arc, a ring of options), from r0 to r1
/// (units) and a0 to a1 (degrees) round (cx, cy): the layers of its shadow and its own shape.
/// The shadow is six soft layers, drawn only round the glass: the glass covers all of its
/// inside, and a hole a pixel and a half in from its edge keeps the soft edge on the shadow.
fn arc_shapes(cx: f32, cy: f32, sc: f32, r0: f32, r1: f32, a0: f32, a1: f32) -> (Vec<tiny_skia::Path>, Option<tiny_skia::Path>) {
    let hole = tile_path(cx, cy, r0 * sc + 1.5, r1 * sc - 1.5, a0, a1, 3.0, (12.0 * sc - 1.5).max(0.0));
    let layers = (1..=6)
        .rev()
        .filter_map(|k| {
            let e = k as f32 * 2.0;
            let path = tile_path(cx, cy + 9.0 * sc, (r0 - e * 0.4) * sc, (r1 + e) * sc, a0 - e * 0.25, a1 + e * 0.25, 0.0, (12.0 + e) * sc)?;
            let Some(hole) = &hole else { return Some(path) };
            let mut pb = tiny_skia::PathBuilder::new();
            pb.push_path(&path);
            pb.push_path(hole);
            pb.finish()
        })
        .collect();
    (layers, tile_path(cx, cy, r0 * sc, r1 * sc, a0, a1, 0.0, 12.0 * sc))
}

/// A fast angle (degrees, -180 to 180) of the point (x, y) from the origin: within a few
/// hundredths of a degree, cheap enough for every pixel of the ring.
fn fast_angle(y: f32, x: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    let (mn, mx) = (ax.min(ay), ax.max(ay));
    if mx == 0.0 {
        return 0.0;
    }
    let a = mn / mx;
    let s = a * a;
    let mut r = ((-0.046_496_475 * s + 0.159_314_22) * s - 0.327_622_76) * s * a + a;
    if ay > ax {
        r = std::f32::consts::FRAC_PI_2 - r;
    }
    if x < 0.0 {
        r = std::f32::consts::PI - r;
    }
    if y < 0.0 {
        r = -r;
    }
    r.to_degrees()
}

impl Ring {
    /// The radii now: with one ring, while a tool's options are open, the band of commands
    /// stands further out and the options lie between it and the tools.
    fn g(&self) -> Geo {
        let grad = self.look.grad;
        let mut g = self.base();
        if self.kind == Kind::One {
            let p = self.push.val();
            let k = p * Self::step(&g, grad);
            g.a0 += k;
            g.a1 += k;
            if grad {
                // (stepped out, the commands' band is wider still, and its icons larger)
                g.a1 += 4.0 * p;
                g.sa += 0.12 * p;
            }
        }
        g
    }

    /// The radii as they rest, with the bands of options and of choices as thick as their
    /// words need (`least`).
    fn base(&self) -> Geo {
        let mut g = geo(self.kind, self.look.grad);
        if self.kind == Kind::One {
            g.ow = self.band.val();
        }
        g
    }

    /// How far the commands step out for a band that opens inside them (ring with tools).
    fn step(g: &Geo, grad: bool) -> f32 {
        g.ow + OPT_GAP + if grad { 1.0 } else { 0.0 }
    }

    /// For the countdown, which draws the ring as it shrinks: whether it has the tools inside,
    /// the hub, the tools' band, the commands' band as it stands now and as it rests, and how
    /// large the commands' and the tools' icons are.
    #[allow(clippy::type_complexity)]
    pub(super) fn count_geo(&self) -> (bool, f32, f32, f32, f32, f32, f32, f32, f32, f32) {
        let (g, rest) = (self.g(), geo(self.kind, self.look.grad));
        let one = self.kind == Kind::One;
        (one, g.hub, if one { g.b0 } else { 0.0 }, if one { g.b1 } else { 0.0 }, g.a0, g.a1, rest.a0, rest.a1, rest.sa, rest.sb)
    }

    /// For the countdown: the ring as it rests, with nothing open and nothing lit, which is
    /// how it stands when it is back.
    pub(super) fn count_rest(&mut self) {
        self.opts = None;
        self.gone = None;
        self.faded = None;
        self.lingers = None;
        self.dwell = None;
        self.rested = None;
        self.anchor = None;
        self.stepped = false;
        self.pulse = None;
        self.hover = None;
        self.kb = false;
        self.pressed = false;
        self.sliding = false;
        self.push = Glide::at(0.0);
        self.band = Glide::at(geo(self.kind, self.look.grad).ow);
        self.sub = Glide::at(0.0);
        for g in [&mut self.wedge_on, &mut self.twedge_on, &mut self.focus, &mut self.rim_on] {
            *g = Glide::at(0.0);
        }
        self.since = None;
        self.quick = false;
        self.forget_glass();
    }

    /// The picture under the ring changed (the screen was taken again): the blurred picture
    /// kept for its glass, and the glass kept as drawn, are of the old one.
    pub(super) fn forget_glass(&self) {
        *self.under.borrow_mut() = None;
        *self.hub_kept.borrow_mut() = None;
        self.kept.iter().for_each(|k| *k.borrow_mut() = None);
        self.kept_last.iter().for_each(|k| k.set(0));
    }

    /// The middle of the band of commands, in units from the centre.
    pub fn act_mid(&self) -> f32 {
        let g = self.g();
        (g.a0 + g.a1) / 2.0
    }

    /// Where command `i` sits (degrees; -90 is the top).
    pub fn act_angle(&self, i: usize) -> f32 {
        -90.0 + i as f32 * 360.0 / self.acts.len().max(1) as f32
    }

    fn markup(&self) -> Option<usize> {
        self.acts.iter().position(|b| *b == MARKUP)
    }

    /// Where tool `k` sits: round the inner band, or on the arc beside "Mark up".
    pub fn tool_angle(&self, k: usize) -> f32 {
        let g = self.g();
        match self.kind {
            Kind::One => -90.0 + k as f32 * g.tstep,
            Kind::Two => self.markup().map(|m| self.act_angle(m)).unwrap_or(-90.0) + (k as f32 - 3.0) * g.tstep,
        }
    }

    /// How far round the arc of tools reaches (two rings), in degrees.
    fn tool_span(&self) -> f32 {
        Tool::ALL.len() as f32 * self.g().tstep
    }

    /// Which arc of choices is open: the one place that decides it. Chips that were opened
    /// (by resting on their command, a click on Delay capture or its key) are the arc until
    /// they are shut; otherwise the drawing tools, while "Mark up" or a tool or one of its
    /// options is lit (the compact ring) or a tool's options are open. Everything that opens
    /// or draws an arc asks here or goes through `open_arc` and `arcs_settle`.
    pub fn arc(&self) -> Arc {
        if let Some(cmd) = self.opts.as_ref().and_then(|o| o.cmd) {
            return Arc::Chips(cmd);
        }
        let lit = matches!(self.hover, Some(Slot::Tool(_)) | Some(Slot::Opt(_))) || (self.hover.is_some() && self.hover == self.markup().map(Slot::Act));
        if (self.kind == Kind::Two && lit) || self.opts.is_some() { Arc::Tools } else { Arc::None }
    }

    /// Opens the arc `new` in place of whatever is open. An arc of another kind goes first:
    /// the new one begins to unfold only once that has folded out of its way (a tool's options
    /// following another tool's unfold at once, as they always did).
    fn open_arc(&mut self, mut new: Opts, anim: bool) {
        let chips = new.cmd.is_some();
        // A tool's options in place of another tool's, or a command's choices in place of
        // another command's: the band stays as far open as it is, its arc moves over from
        // where it is drawn now, and the choices cross-fade (`SWAP`).
        let follows = |o: &Opts| if chips { o.cmd.is_some() && o.cmd != new.cmd } else { o.cmd.is_none() && o.parent.is_some() && new.parent.is_some() && o.parent != new.parent };
        let swap = self.opts.as_ref().filter(|o| follows(o)).and_then(|o| Some((o, self.opt_q().filter(|q| *q > 0.0)?)));
        if let Some((old, q)) = swap {
            let now = crate::ui::anim::now();
            if anim {
                // (the short way round: from the last tool of the ring with tools to the
                // first, the arc went all the way round the ring)
                new.was = self.opt_arc(old, q).map(|(a0, a1, _)| {
                    let by = new.mid - turn((a0 + a1) / 2.0, new.mid) - (a0 + a1) / 2.0;
                    (a0 + by, a1 + by, now)
                });
                new.since = old.since;
                self.faded = Some((old.clone(), now));
            } else {
                new.since = None;
            }
            self.opts = Some(new);
            self.dwell = None;
            self.lingers = None;
            self.arcs_settle(anim);
            return;
        }
        if self.opts.as_ref().map(|o| o.parent != new.parent || o.cmd != new.cmd).unwrap_or(false) {
            self.shut_opts(anim);
        }
        self.opts = None;
        let mut wait = 0.0f32;
        if anim {
            if let Some((o, at, q)) = self.gone.as_ref() {
                if o.cmd.is_some() != chips && *q > 0.0 {
                    wait = (FOLD - crate::ui::anim::since(at).as_secs_f32()).max(0.0);
                }
            }
            // (the compact ring's arc of tools lies where the chips will)
            if chips && self.kind == Kind::Two && self.sub.val() > 0.001 {
                wait = wait.max(SUB / 1.7);
            }
        }
        if wait > 0.0 {
            new.since = new.since.map(|s| s + std::time::Duration::from_secs_f32(wait));
        }
        self.opts = Some(new);
        self.dwell = None;
        self.arcs_settle(anim);
    }

    /// Brings what glides up to date with `arc`: the compact ring's arc of tools is open only
    /// while it is the arc, and not before chips that fold away are gone; the commands of the
    /// ring with tools stand out while an arc is open inside them.
    fn arcs_settle(&mut self, anim: bool) {
        self.step_out(anim);
        let folding = self.gone_q().map(|(o, q)| o.cmd.is_some() && q > 0.0).unwrap_or(false);
        let up = self.tools_up() && !folding;
        self.sub.go(if up { 1.0 } else { 0.0 }, if up { SUB } else { SUB / 1.7 }, anim);
    }

    /// For the tests: which of the seconds a glow breathes round, and since when.
    #[cfg(test)]
    pub fn beat(&self) -> Option<(usize, Instant)> {
        self.pulse
    }

    /// For the tests: whether the arc of tools (with a tool's options) and an arc of chips
    /// are drawn now.
    #[cfg(test)]
    pub fn arcs_drawn(&self) -> (bool, bool) {
        let chips = |o: &Opts| o.cmd.is_some();
        let live = self.opts.as_ref().zip(self.opt_q()).filter(|(o, q)| self.opt_arc(o, *q).is_some() && (*q > 0.0 || o.since.is_none()));
        let gone = self.gone_q().filter(|(o, q)| *q > 0.0 && self.opt_arc(o, *q).is_some());
        let tools = (self.kind == Kind::Two && self.sub.val() > 0.001) || live.map(|(o, _)| !chips(o)).unwrap_or(false) || gone.map(|(o, _)| !chips(o)).unwrap_or(false);
        (tools, live.map(|(o, _)| chips(o)).unwrap_or(false) || gone.map(|(o, _)| chips(o)).unwrap_or(false))
    }

    /// Whether the arc of tools stands open (two rings): it is the arc (`arc`), and "Mark up",
    /// a tool or an option is lit.
    fn tools_up(&self) -> bool {
        self.kind == Kind::Two && self.arc() == Arc::Tools && (matches!(self.hover, Some(Slot::Tool(_)) | Some(Slot::Opt(_))) || (self.hover.is_some() && self.hover == self.markup().map(Slot::Act)))
    }

    /// The radii of the ring of options (units).
    fn opt_radii(&self) -> (f32, f32) {
        self.radii_of(self.opts.as_ref().map(|o| o.cmd.is_some()).unwrap_or(false))
    }

    /// The radii of a ring of options: a tool's, or (`secs`) the seconds of a red command.
    fn radii_of(&self, secs: bool) -> (f32, f32) {
        // (two rings: outside the arc of tools; one ring: right outside the band of tools, where
        // the commands have made room. The seconds lie the same way on the ring with tools; on
        // the compact ring they lie where its arc of tools opens, right outside the commands)
        let g = self.base();
        if secs && self.kind == Kind::Two {
            return (g.b0, g.b1.max(g.b0 + self.least));
        }
        let c0 = g.b1 + OPT_GAP;
        (c0, c0 + g.ow)
    }

    /// How far a tool's options have unfolded, 0 to 1 (None: none are open).
    fn opt_q(&self) -> Option<f32> {
        self.opts.as_ref().map(|o| o.since.map(|s| (crate::ui::anim::since(s).as_secs_f32() / SUB).clamp(0.0, 1.0)).unwrap_or(1.0))
    }

    /// How far the open options have taken another tool's place, 0 to 1 (1: they are in
    /// their own place, as always but for `SWAP` after they followed another tool's).
    fn swap_q(&self) -> f32 {
        self.opts.as_ref().and_then(|o| o.was).map(|(_, _, at)| (crate::ui::anim::since(at).as_secs_f32() / SWAP).clamp(0.0, 1.0)).unwrap_or(1.0)
    }

    /// The options that fold away, and how far open they still are.
    fn gone_q(&self) -> Option<(&Opts, f32)> {
        self.gone.as_ref().map(|(o, at, q)| (o, q * (1.0 - crate::ui::anim::since(at).as_secs_f32() / FOLD).clamp(0.0, 1.0)))
    }

    /// The arc of options `o` as it is drawn when `q` of it has unfolded: from and to (degrees)
    /// and its outer radius (units). With one ring it never reaches further than the commands
    /// have stepped out, so the two never lie over each other; None while there is no room yet.
    /// (What is drawn and what the pointer means both come from here.)
    fn opt_arc(&self, o: &Opts, q: f32) -> Option<(f32, f32, f32)> {
        let (c0, c1) = self.radii_of(o.cmd.is_some());
        let k = pop(q).min(1.04);
        let mut a0 = o.from - 7.0 + (o.mid - o.span / 2.0 - (o.from - 7.0)) * k;
        let mut a1 = o.from + 7.0 + (o.mid + o.span / 2.0 - (o.from + 7.0)) * k;
        // (moving over from another tool's place, `SWAP`)
        if let Some((w0, w1, at)) = o.was {
            let t = crate::ui::anim::ease_in_out(crate::ui::anim::since(at).as_secs_f32() / SWAP);
            (a0, a1) = (w0 + (a0 - w0) * t, w1 + (a1 - w1) * t);
        }
        let mut r1 = c1 - 12.0 * (1.0 - ease_out(q / 0.67));
        if self.kind == Kind::One {
            // (the same gap to the commands as the tools keep when nothing is open)
            let g = geo(Kind::One, self.look.grad);
            r1 = r1.min(self.g().a0 - (g.a0 - g.b1));
            if r1 < c0 + 6.0 {
                return None;
            }
        }
        Some((a0, a1, r1))
    }

    /// How much of part `j` of the options shows when `q` of them has unfolded and their arc
    /// reaches out to `r1`, 0 to 1: the parts come one after the other, and with one ring only
    /// once the arc is wide enough to hold them.
    fn opt_part(&self, j: usize, q: f32, r1: f32) -> f32 {
        let l = ((q * SUB - 0.05 - j as f32 * 0.012) / 0.16).clamp(0.0, 1.0);
        if self.kind == Kind::One {
            let (c0, c1) = self.opt_radii();
            l * ((r1 - (c0 + c1) / 2.0 - 4.0) / 8.0).clamp(0.0, 1.0)
        } else {
            l
        }
    }

    /// For the tests: the middle of the band the open choices lie in (units).
    #[cfg(test)]
    pub fn opts_mid(&self) -> Option<f32> {
        self.opts.as_ref().map(|_| {
            let (c0, c1) = self.opt_radii();
            (c0 + c1) / 2.0
        })
    }

    /// For the tests: the arc of the open options as drawn now (from and to, degrees).
    #[cfg(test)]
    pub fn arc_now(&self) -> Option<(f32, f32)> {
        self.opts.as_ref().zip(self.opt_q()).and_then(|(o, q)| self.opt_arc(o, q)).map(|a| (a.0, a.1))
    }

    /// For the tests: the inner edge of the commands, the outer edge of the open options and
    /// that of options folding away, as drawn now (units; None: not drawn).
    #[cfg(test)]
    pub fn radii_now(&self) -> (f32, Option<f32>, Option<f32>) {
        let open = self.opts.as_ref().zip(self.opt_q()).and_then(|(o, q)| self.opt_arc(o, q)).map(|a| a.2);
        let folding = self.gone_q().and_then(|(o, q)| self.opt_arc(o, q)).map(|a| a.2);
        (self.g().a0, open, folding)
    }

    /// Shuts the options: when animated they fold away (`gone`) instead of vanishing.
    fn shut_opts(&mut self, anim: bool) -> Option<Opts> {
        let q = self.opt_q();
        let o = self.opts.take()?;
        self.faded = None;
        self.lingers = None;
        self.gone = match (anim, q) {
            (true, Some(q)) if q > 0.0 => Some((o.clone(), crate::ui::anim::now(), q)),
            _ => None,
        };
        Some(o)
    }

    /// How far out anything of it reaches now (units).
    fn reach(&self) -> f32 {
        let g = self.g();
        let mut reach = g.a1;
        // (options folding away count too: their last frames lay outside, and stayed on the
        // screen beside the ring once it was painted without them)
        if self.opts.is_some() || self.gone.is_some() {
            reach = reach.max(self.opt_radii().1);
        }
        if self.kind == Kind::Two && self.sub.val() > 0.0 {
            reach = reach.max(g.b1);
        }
        reach
    }

    /// How far the opening has come, in seconds (all of it when it is not animated).
    fn opened(&self) -> f32 {
        self.since.map(|s| crate::ui::anim::since(s).as_secs_f32()).unwrap_or(OPEN + 1.0)
    }

    /// How it comes in: how long that takes (s) and how far its icons travel meanwhile
    /// (units). The whole entrance; a short fade when it came back by itself after a mark;
    /// with less motion asked for, the dissolve, and nothing travels.
    pub fn entrance(&self) -> (f32, f32) {
        if crate::ui::anim::reduced() {
            (DISSOLVE, 0.0)
        } else if self.quick {
            (RETURN, RETURN_TRAVEL)
        } else {
            (OPEN, TRAVEL)
        }
    }

    /// Whether anything of it is still moving.
    pub fn busy(&self) -> bool {
        self.opened() < self.entrance().0 + 0.05
            || self.closing.is_some()
            || [&self.sub, &self.wedge, &self.wedge_on, &self.twedge, &self.twedge_on, &self.focus].iter().any(|g| g.busy())
            || self.opts.as_ref().and_then(|o| o.since).map(|s| crate::ui::anim::since(s).as_secs_f32() < SUB + 0.05).unwrap_or(false)
            || self.dwell.is_some()
            || self.gone.is_some()
            || self.faded.is_some()
            || self.lingers.is_some()
            || self.pulse.is_some()
            || self.swap_q() < 1.0
            || [&self.rim, &self.rim_on, &self.push, &self.band].iter().any(|g| g.busy())
            || self.said.borrow().1.map(|s| crate::ui::anim::since(s).as_secs_f32() < 0.2).unwrap_or(false)
    }

    /// Whether the point (units from the centre, angle in degrees) lies on the ring.
    fn has(&self, d: f32, ang: f32) -> bool {
        let g = self.g();
        if d <= g.a1 + 10.0 {
            return true;
        }
        if self.kind == Kind::Two && self.sub.val() > 0.5 && d <= g.b1 + 10.0 {
            let m = self.markup().map(|m| self.act_angle(m)).unwrap_or(-90.0);
            if turn(m, ang).abs() <= self.tool_span() / 2.0 + 6.0 {
                return true;
            }
        }
        if let Some(o) = &self.opts {
            let (_, c1) = self.opt_radii();
            if d <= c1 + 10.0 && turn(o.mid, ang).abs() <= o.span / 2.0 + 6.0 {
                return true;
            }
        }
        false
    }
}

/// The least room the hub has for its words, in units: one ring's, the smaller of the two
/// (its hub is 42 units, with 3.5 kept free at each side). The words below are written for it,
/// with the Mac's system font in mind too, which measures a little wider than Windows' at 100 %:
/// "Delay capture" is 76 px there at 100 %, so the side kept free is 3.5 (it was 4.5, and the
/// name ended in an ellipsis on a Mac).
#[cfg(test)]
pub const HUB_ROOM: f32 = 77.0;

/// The room the hub of a ring has for its words, in units.
pub fn hub_room(k: Kind) -> f32 {
    2.0 * geo(k, false).hub - 7.0
}

/// A short name and a line under it, for the hub. Both are written to fit `HUB_ROOM` whole:
/// "Copy" over "to the clipboard" ended in an ellipsis in both rings. A test measures every
/// pair (`hub_fit`).
fn act_words(b: Btn, hidden_private: bool) -> (&'static str, &'static str) {
    match b {
        Btn::Copy => (names::COPY, "Clipboard"),
        Btn::Save => (names::SAVE, "File"),
        Btn::Pin => (names::PIN, "Stays on top"),
        Btn::Pdf => ("PDF", "Document"),
        Btn::Print => (names::PRINT, "Printer"),
        MARKUP => ("Mark up", "7 tools"),
        Btn::Undo => (names::UNDO, "Last change"),
        Btn::Ocr => (names::OCR, "Read text"),
        Btn::Private if hidden_private => ("Show details", "Hidden now"),
        Btn::Private => (names::PRIVATE, "Details"),
        Btn::Scroll => (names::SCROLL, "Scrolling"),
        Btn::Record => (names::RECORD, "Of an area"),
        Btn::Gif => (names::GIF, "Of an area"),
        Btn::Delay => (names::DELAY, "Seconds"),
        Btn::Backdrop => (names::BACKDROP, "Background"),
        Btn::Close => (names::CLOSE, "Esc"),
        _ => ("", ""),
    }
}

fn tool_words(t: Tool) -> (&'static str, &'static str) {
    match t {
        Tool::Arrow => ("Arrow", "Drag to draw"),
        Tool::Shape => (names::SHAPES, "Drag to draw"),
        Tool::Pen => ("Pen", "Draw freely"),
        Tool::Text => ("Text", "Click to type"),
        Tool::Step => (names::STEP, "Click to place"),
        Tool::Hide => ("Blur", "Drag to hide"),
        Tool::Focus => ("Spotlight", "Drag to show"),
        Tool::None => ("", ""),
    }
}

/// What the hub calls a tool's variant: the tooltip's name without how it is used, and shorter
/// where that is still too long for the hub ("Blur a shape you draw").
fn var_name(t: Tool, v: u8) -> &'static str {
    match (t, v) {
        (Tool::Hide, 1) => "Pixelate",
        (Tool::Hide, 2) => "Blur a shape",
        (Tool::Hide, _) => "Blur",
        _ => {
            let full = t.var(v).1;
            full.split(" (").next().unwrap_or(full).split(':').next().unwrap_or(full)
        }
    }
}

/// What the hub says of a part of a tool's options: a variant (with how the tool is used under
/// it), a colour, "More colours", the size (`width` is the size now).
fn opt_words(tool: Tool, style: u8, b: Btn, width: f32) -> (String, String) {
    match b {
        Btn::Var(v) => (var_name(tool, v).into(), tool_words(tool).1.into()),
        Btn::Color(i) => (COLOR_NAMES[i].into(), "Colour".into()),
        Btn::Palette => ("More colours".into(), "Palette".into()),
        Btn::Slider => (format!("{} {}", if style == 2 { "Strength" } else { "Size" }, width as i32), "Drag the arc".into()),
        _ => (String::new(), String::new()),
    }
}

/// The other things the hub can say: of the empty middle (under the area's size), of Undo with
/// nothing to undo, of the favourite that waits in the middle, of a command that keeps no marks.
const HUB_DRAW: &str = "Click to draw";
/// (it hides the ring, and a right-click brings it back; Close and Esc end the capture)
const HUB_CLOSE: &str = "Click to hide";
/// Said once ever, where the ring was, when it is first hidden by a click in its middle
/// (`config.ring_hint_seen`): until the next click or key.
pub const RING_BACK: &str = "Right-click brings the menu back";
const HUB_NO_UNDO: &str = "No marks yet";
const HUB_FAV: &str = "Click centre";
const HUB_WARN: (&str, &str) = ("No marks", "Click again");

/// A name and its helper as the hub writes them in `room` pixels at scaling `sc`: the name at
/// the strong size, or at the small one when it is too wide for that (cut with an ellipsis
/// only when it is too wide even so: the size of a very large area); the helper whole, or left
/// out when it cannot fit, for half a helper says less than none.
pub fn hub_fit(name: &str, helper: &str, room: i32, sc: f32) -> (String, Font, String) {
    let font = if text::measure(name, Font::Strong, sc).0 <= room { Font::Strong } else { Font::Small };
    let mut shown = name.to_string();
    if text::measure(&shown, font, sc).0 > room {
        let mut cs: Vec<char> = name.chars().collect();
        while !cs.is_empty() && text::measure(&format!("{}…", cs.iter().collect::<String>().trim_end()), font, sc).0 > room {
            cs.pop();
        }
        shown = format!("{}…", cs.iter().collect::<String>().trim_end());
    }
    let helper = if text::measure(helper, Font::Small, sc).0 <= room { helper.to_string() } else { String::new() };
    (shown, font, helper)
}

/// Every name and helper the hub can say (the shortcuts and the area's size apart), for the
/// test that measures them.
#[cfg(test)]
pub fn hub_says() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    let own = |p: (&str, &str)| (p.0.to_string(), p.1.to_string());
    for b in [Btn::Copy, Btn::Save, Btn::Pin, Btn::Pdf, Btn::Print, Btn::Backdrop, MARKUP, Btn::Undo, Btn::Ocr, Btn::Private, Btn::Scroll, Btn::Delay, Btn::Record, Btn::Gif, Btn::Close] {
        v.push(own(act_words(b, false)));
        v.push((act_words(b, false).0.to_string(), HUB_FAV.to_string()));
    }
    for pad in backdrop::PADS {
        v.push(("Margin".into(), pad.into()));
    }
    for b in [Btn::Delay, Btn::Record, Btn::Gif, Btn::Scroll, Btn::Backdrop] {
        for chip in chips(b) {
            v.push(secs_words(b, chip));
        }
    }
    v.push(own(act_words(Btn::Private, true)));
    v.push(("Undo".into(), HUB_NO_UNDO.into()));
    v.push(own(HUB_WARN));
    for t in Tool::ALL {
        v.push(own(tool_words(t)));
        for k in 0..t.count() {
            v.push(opt_words(t, t.style(), Btn::Var(k), 5.0));
        }
        for style in [2, 3] {
            v.push(opt_words(t, style, Btn::Slider, SIZE_MAX));
        }
    }
    for i in 0..COLORS.len() {
        v.push(opt_words(Tool::Arrow, 3, Btn::Color(i), 5.0));
    }
    v.push(opt_words(Tool::Arrow, 3, Btn::Palette, 5.0));
    v.push(("1920 × 1080".into(), HUB_DRAW.into()));
    v.push(("1920 × 1080".into(), HUB_CLOSE.into()));
    v
}

const COLOR_NAMES: [&str; 5] = ["Red", "Yellow", "Green", "Blue", "Black"];

/// What the hub says of a seconds chip of the red command `cmd`.
fn secs_words(cmd: Btn, chip: Btn) -> (String, String) {
    let sub = match chip {
        Btn::Back(k) => backdrop::NAMES[k.min(backdrop::KINDS - 1) as usize].to_string(),
        // (the margin says what it is now; a click takes the next)
        Btn::BackPad => return ("Margin".into(), backdrop::PADS[backdrop::Choice::last().pad as usize].into()),
        Btn::Secs(n) => format!("in {n} s"),
        // (the sound of the recording: what it is, and whether it is in)
        Btn::Sound(i) => format!("{} {}", if i == 0 { "sound" } else { "mic" }, if sound_on(i) { "on" } else { "off" }),
        Btn::Auto => "automatic".to_string(),
        Btn::ByHand => "you scroll".to_string(),
        _ => "now".to_string(),
    };
    (act_words(cmd, false).0.to_string(), sub)
}

/// The soft red glow that breathes round one of the seconds pointed at, about once a second,
/// from `at` on: round its dot (`dot`, radius `hw`), or round its icon and word (`hw`, `hh`:
/// half its width and height). The same on the rings and in the toolbar's row.
#[allow(clippy::too_many_arguments)]
pub fn beat_glow(pm: &mut PixmapMut, x: f32, y: f32, hw: f32, hh: f32, dot: bool, at: Instant, sc: f32, al: f32) {
    let k = 0.5 - 0.5 * (crate::ui::anim::since(at).as_secs_f32() * std::f32::consts::TAU / NOW_BEAT).cos();
    for (grow, a) in [(5.5, 26.0), (3.6, 44.0), (1.8, 70.0)] {
        let (g, a) = (grow * sc * (0.45 + 0.55 * k), (a * (0.25 + 0.75 * k) * al) as u8);
        if dot {
            fill_circle(pm, x, y, hw + g, lit_colors(true).1, a);
        } else {
            stroke_rrect(pm, x - hw - g / 2.0, y - hh - g / 2.0, 2.0 * hw + g, 2.0 * hh + g, hh.min(hw) + g / 2.0, g, lit_colors(true).1, a);
        }
    }
}

/// Whether two sets of chips look the same (the seconds of the three in red): one in place
/// of the other moves over as it is, instead of cross-fading (`draw_ring`).
fn same_chips(a: &Opts, b: &Opts) -> bool {
    // (Record has its sound after the seconds that GIF and Delay capture have too: the
    // seconds are the same, and only the sound comes or goes)
    let n = a.segs.len().min(b.segs.len());
    let rest = a.segs[n..].iter().chain(&b.segs[n..]).all(|s| matches!(s.0, Btn::Sound(_)));
    a.cmd.is_some() && b.cmd.is_some() && rest && a.segs[..n].iter().zip(&b.segs[..n]).all(|(x, y)| x.0 == y.0 && (x.0 == Btn::Now || chip_face(x.0, a.cmd) == chip_face(y.0, b.cmd)))
}

/// Whether `b` is one of the commands in red.
fn red(b: Btn) -> bool {
    matches!(b, Btn::Record | Btn::Gif | Btn::Delay | Btn::Close)
}

impl Ring {
    /// One ring: the commands step out while a tool's options are open, and back after. (Called
    /// wherever the options open or shut, not only when the pointer moves: a click or a rest on
    /// a tool opens them with the hand still.)
    fn step_out(&mut self, anim: bool) {
        // (the choices another tool's took the place of have faded)
        if self.faded.as_ref().map(|(_, at)| !anim || crate::ui::anim::since(at).as_secs_f32() >= SWAP).unwrap_or(false) {
            self.faded = None;
        }
        if self.swap_q() >= 1.0 {
            if let Some(o) = self.opts.as_mut() {
                o.was = None;
            }
        }
        // (options that have folded away are forgotten)
        if self.gone.as_ref().map(|(_, at, _)| !anim || crate::ui::anim::since(at).as_secs_f32() >= FOLD).unwrap_or(false) {
            self.gone = None;
        }
        // (stepped out for options that are gone, they stay out while the pointer lies on the
        // part of them that is beyond where they rest: they would step back from under it,
        // and a click meant for a command would fall beside the ring)
        let held = self.stepped && self.armed && !self.kb && matches!(self.hover, Some(Slot::Act(_))) && self.dist > geo(self.kind, self.look.grad).a1 - 2.0 && self.dist <= self.g().a1 + 10.0;
        let out = self.kind == Kind::One && (self.opts.is_some() || held);
        // (the band as thick as what is open in it, or folding away in it, needs)
        if self.kind == Kind::One {
            let chips = match (&self.opts, &self.gone) {
                (Some(o), _) => o.cmd.is_some(),
                (None, Some((o, _, _))) => o.cmd.is_some(),
                _ => false,
            };
            let ow = geo(self.kind, self.look.grad).ow;
            self.band.go(if chips { ow.max(self.least) } else { ow }, PUSH, anim);
        }
        // (stepping back waits a moment for the options to fold out of the way; `ring_tick`
        // asks again every frame)
        if !out && self.gone.as_ref().map(|(_, at, _)| crate::ui::anim::since(at).as_secs_f32() < BACK_WAIT).unwrap_or(false) {
            return;
        }
        self.push.go(if out { 1.0 } else { 0.0 }, PUSH, anim);
        self.stepped = out;
    }

    /// For the tests: forgets the pictures kept of it, so that it is drawn afresh.
    #[cfg(test)]
    pub fn forget_kept(&self) {
        self.tiles_kept.iter().for_each(|k| *k.borrow_mut() = None);
        *self.hub_kept.borrow_mut() = None;
        self.kept.iter().for_each(|k| *k.borrow_mut() = None);
        self.kept_last.iter().for_each(|k| k.set(0));
    }

    pub fn closing_is_none(&self) -> bool {
        self.closing.is_none()
    }

    /// The keys reach choice `k` of the chips that stand open (opened by the command's key):
    /// Left and Right go on from it, Enter runs it, Esc and Up go back to the command.
    pub(super) fn focus_chip(&mut self, k: usize, mouse: (i32, i32), anim: bool) {
        if let Some(n) = self.opts.as_ref().filter(|o| o.cmd.is_some()).map(|o| o.segs.len()) {
            self.hover = Some(Slot::Opt(k.min(n.saturating_sub(1))));
            self.kb = true;
            self.origin = mouse;
            self.beat_on(anim, crate::ui::anim::now());
        }
    }

    /// The glow round the seconds pointed at (or reached by the keys): it breathes from the
    /// moment one of them is, anew for each; none with less motion asked for.
    fn beat_on(&mut self, anim: bool, now: Instant) {
        let on = match (self.hover, self.opts.as_ref()) {
            (Some(Slot::Opt(j)), Some(o)) if anim && o.segs.get(j).map_or(false, |s| matches!(s.0, Btn::Now | Btn::Secs(_))) => Some(j),
            _ => None,
        };
        self.pulse = on.map(|j| self.pulse.filter(|p| p.0 == j).unwrap_or((j, now)));
    }

    /// A name on the ring as a picture, made once and kept (by its size and colour: the
    /// theme can change while the ring is open). What is kept is lent out, not copied: a
    /// copy of it for every name of every frame was a cost of its own.
    fn word(&self, s: &str, px: f32) -> Option<std::rc::Rc<tiny_skia::Pixmap>> {
        let (key, rgb) = ((px * 10.0) as u32, muted());
        let mut words = self.words.borrow_mut();
        if let Some((_, _, _, p)) = words.iter().find(|(w, k, c, _)| w == s && *k == key && *c == rgb) {
            return Some(p.clone());
        }
        let p = std::rc::Rc::new(word_pixmap(s, px, rgb)?);
        words.push((s.to_string(), key, rgb, p.clone()));
        Some(p)
    }
}

impl Overlay {
    /// The choices with a word, each with the corners of its icon over its word (each of its
    /// words: the margin has three) as `draw_ring` lays them upright wherever round the ring
    /// they are, in units from the choice's middle; and the margin to keep round them (units).
    /// None where the words are drawn at the menu's own size: there the choices' tiles are as
    /// they always were. Their words and icons are never drawn smaller than `CHIP_LEAST` of
    /// their own size at the screen's scaling; on a small menu that is larger than the menu
    /// itself, and "By hand", "Medium" and "10 s" ran over the edges of their tiles at 50 %.
    #[allow(clippy::type_complexity)]
    fn chip_shapes(&self, kind: Kind, grad: bool) -> Option<(Vec<(Btn, Vec<[(f32, f32); 8]>)>, f32, f32)> {
        let sc = self.ui();
        let os = geo(kind, grad).sd;
        let ts = (sc * os).max(CHIP_LEAST * self.scale);
        if ts <= sc * os * 1.001 {
            return None;
        }
        let words: Vec<(Btn, Vec<String>)> = [Btn::ByHand]
            .into_iter()
            .chain(count::SECS.iter().map(|s| Btn::Secs(*s)))
            .map(|b| (b, vec![chip_face(b, None).1]))
            .chain([(Btn::BackPad, backdrop::PADS.iter().map(|p| p.to_string()).collect())])
            .collect();
        let shapes = words
            .into_iter()
            .map(|(b, all)| {
                let size = chip_face(b, None).2 * ts;
                let stacks = all
                    .iter()
                    .map(|word| {
                        let (tw, th) = text::measure(word, Font::Small, ts);
                        let (tw, th) = (tw as f32, th as f32);
                        let top = -(size + sc + th) / 2.0;
                        let wt = top + size + sc;
                        [(-size / 2.0, top), (size / 2.0, top), (-size / 2.0, top + size), (size / 2.0, top + size), (-tw / 2.0, wt), (tw / 2.0, wt), (-tw / 2.0, wt + th), (tw / 2.0, wt + th)].map(|(x, y)| (x / sc, y / sc))
                    })
                    .collect();
                (b, stacks)
            })
            .collect();
        // (4 of the words' units clear of the band's inner and outer edge; 3.5 clear of each
        // side of the tile, as "By hand" has at 100 %)
        Some((shapes, 4.0 * ts / sc, 3.5 * ts / sc))
    }

    /// How thick a band of choices is at the least on a ring of `kind` (units; 0: as drawn):
    /// every choice's icon and word inside it, 4 of the words' units clear of its edges,
    /// wherever round the ring it lies (`chip_shapes`).
    pub(super) fn chip_least(&self, kind: Kind, grad: bool) -> f32 {
        let Some((shapes, edge, _)) = self.chip_shapes(kind, grad) else { return 0.0 };
        let g = geo(kind, grad);
        // (the inner edge of the band the choices lie in: `Ring::radii_of`)
        let c0 = if kind == Kind::Two { g.b0 } else { g.b1 + OPT_GAP };
        let mut thick = 0.0f32;
        // (its middle moves out as it thickens: three rounds settle it)
        for _ in 0..3 {
            let rm = c0 + thick / 2.0;
            let mut half = 0.0f32;
            for (_, stacks) in &shapes {
                for pts in stacks {
                    for k in 0..120 {
                        half = half.max(chip_reach(pts, k as f32 * 3.0, rm).0);
                    }
                }
            }
            thick = 2.0 * (half + edge);
        }
        thick
    }

    /// For the tests: the open choices that have a word, each with its tile (from and to, in
    /// degrees; inner and outer radius, in units) and the corners of its icon and its word as
    /// `draw_ring` lays them all the way open, in units from the ring's middle.
    #[cfg(test)]
    #[allow(clippy::type_complexity)]
    pub fn chip_layout(&self) -> Vec<(Btn, (f32, f32, f32, f32), Vec<(f32, f32)>)> {
        let Some(r) = self.ring.as_ref() else { return Vec::new() };
        let Some(o) = r.opts.as_ref().filter(|o| o.cmd.is_some()) else { return Vec::new() };
        let sc = self.ui();
        let os = r.g().sd;
        let (c0, c1) = r.radii_of(true);
        let rm = (c0 + c1) / 2.0;
        let mut v = Vec::new();
        for (b, a0, a1) in &o.segs {
            let (_, word, size) = chip_face(*b, o.cmd);
            let word = if *b == Btn::BackPad { self.back_pad_word().to_string() } else { word };
            if word.is_empty() {
                continue;
            }
            let ts = (sc * os).max(CHIP_LEAST * self.scale);
            let (tw, th) = text::measure(&word, Font::Small, ts);
            let am = ((a0 + a1) / 2.0).to_radians();
            let (x, y) = (am.cos() * rm * sc, am.sin() * rm * sc);
            let top = y - (size * ts + sc + th as f32) / 2.0;
            let (ih, wt) = (size * ts / 2.0, top + size * ts + sc);
            let pts = [(x - ih, top), (x + ih, top), (x - ih, top + 2.0 * ih), (x + ih, top + 2.0 * ih), (x - tw as f32 / 2.0, wt), (x + tw as f32 / 2.0, wt), (x - tw as f32 / 2.0, wt + th as f32), (x + tw as f32 / 2.0, wt + th as f32)];
            v.push((*b, (*a0, *a1, c0, c1), pts.iter().map(|(px, py)| (px / sc, py / sc)).collect()));
        }
        v
    }

    /// One more use of `b`, counted when the capture closes ("Most used").
    pub fn count_use(&mut self, b: Btn) {
        if use_name(b).is_some() {
            self.uses.push(b);
        }
    }

    /// Whether the round menu takes the toolbar's place now (not while recording, copying text,
    /// or with words read: those keep their small toolbar).
    pub fn ring_mode(&self) -> bool {
        self.ring_kind.is_some() && !self.video && !self.text && self.words.is_none()
    }

    /// The commands of the ring, clockwise from the top: what goes out first, then editing,
    /// text and privacy, capturing more, and Close last.
    pub(super) fn ring_acts(&self, kind: Kind) -> Vec<Btn> {
        let mut v = vec![Btn::Copy, Btn::Save, Btn::Pin, Btn::Pdf, Btn::Print];
        if kind == Kind::Two {
            v.push(MARKUP);
        }
        // (the three in red stand side by side before Close in every ring, and Whole page and
        // Backdrop right before them: the five that open a band of choices are neighbours)
        v.extend([Btn::Undo, Btn::Ocr, Btn::Private, Btn::Scroll, Btn::Backdrop, Btn::Delay, Btn::Record, Btn::Gif, Btn::Close]);
        v.retain(|b| match b {
            Btn::Scroll | Btn::Delay | Btn::Record | Btn::Gif if !self.live_ok() => false,
            Btn::Delay => DELAYS,
            Btn::Backdrop => BACKDROPS,
            Btn::Print => PRINTS,
            Btn::Private => crate::ui::private::FINDS,
            Btn::Ocr | Btn::Pin => EXTRAS,
            _ => true,
        });
        v
    }

    /// Opens the ring around (x, y): moved in from the screen's edges as far as it must be.
    pub fn open_ring(&mut self, x: i32, y: i32) {
        self.open_ring_with(x, y, false);
    }

    /// Opens the ring after a mark was drawn with a drag that ended at (x, y): beside the new
    /// mark, as near the pointer as it can be without lying on it (around the pointer it hid
    /// the end of the arrow just drawn).
    pub fn open_ring_clear(&mut self, x: i32, y: i32) {
        self.open_ring_with(x, y, true);
    }

    fn open_ring_with(&mut self, x: i32, y: i32, clear: bool) {
        let Some(kind) = self.ring_kind else { return };
        if !self.ring_mode() || self.sel.is_none() {
            return;
        }
        let look = self.look;
        // ("Most used first" never moves the five with a band of choices, nor Close)
        let acts = match &self.rank_made_up {
            Some(rank) => ranked_but(self.ring_acts(kind), rank, true),
            None if look.order => ranked_but(self.ring_acts(kind), &ranked(), true),
            None => self.ring_acts(kind),
        };
        // (its screen first: the one it opens on, which its size is fitted to)
        self.ring_at = Some((x, y));
        let sc = self.ui();
        let m = self.ring_monitor();
        // (the bands of choices as thick as their words need, which on a small menu are larger
        // than the menu: `chip_least`)
        let least = self.chip_least(kind, look.grad);
        let mut g = geo(kind, look.grad);
        g.ow = g.ow.max(least);
        // How far it reaches each way: the band of commands, and with two rings the arc of tools
        // beside "Mark up" too.
        let mut ring = Ring {
            kind,
            cx: x,
            cy: y,
            acts,
            hover: None,
            opts: None,
            // (with less motion it still dissolves in, for 130 ms)
            since: self.animate.then(crate::ui::anim::now),
            closing: None,
            leave: false,
            faded: None,
            lingers: None,
            sub: Glide::at(0.0),
            wedge: Glide::at(0.0),
            wedge_on: Glide::at(0.0),
            twedge: Glide::at(0.0),
            twedge_on: Glide::at(0.0),
            focus: Glide::at(0.0),
            ang: 0.0,
            dist: 0.0,
            armed: true,
            origin: (x, y),
            away: false,
            quick: clear,
            kb: false,
            pressed: false,
            sliding: false,
            dwell: None,
            look,
            fav: None,
            rim: Glide::at(-90.0),
            least,
            band: Glide::at(geo(kind, look.grad).ow),
            push: Glide::at(0.0),
            gone: None,
            rested: None,
            anchor: None,
            stepped: false,
            pulse: None,
            rim_on: Glide::at(0.0),
            said: std::cell::RefCell::new((String::new(), None)),
            words: std::cell::RefCell::new(Vec::new()),
            hub_kept: std::cell::RefCell::new(None),
            tiles_kept: Default::default(),
            ext_kept: std::cell::Cell::new(0.0),
            under: std::cell::RefCell::new(None),
            was: std::cell::RefCell::new(std::rc::Rc::new(Vec::new())),
            kept: Default::default(),
            kept_last: Default::default(),
        };
        // ("Favourite under pointer": the most used command is lit, the middle runs it)
        if look.fav {
            let rank = ranked();
            ring.fav = rank.iter().find_map(|n| ring.acts.iter().position(|b| *b != MARKUP && use_name(*b) == Some(n.as_str()))).map(Slot::Act);
        }
        // (one ring: with room for its commands to step out for a tool's options)
        let edge = (g.a1 + 12.0 + if kind == Kind::One { Ring::step(&g, look.grad) + if look.grad { 4.0 } else { 0.0 } } else { 0.0 }) * sc;
        let (mut el, mut et, mut er, mut eb) = (edge, edge, edge, edge);
        if kind == Kind::Two {
            // (the arc of tools, and outside it the options a tool opens, which reach further
            // and a little to either side: kept on the screen too, where there is room, or on a
            // small screen they and the palette above them ran off its edge)
            let (from, span) = (ring.tool_angle(0) - g.tstep / 2.0, ring.tool_span());
            let out = g.b1 + OPT_GAP + g.ow + 10.0;
            for i in 0..=24 {
                let a = (from - 30.0 + (span + 60.0) * i as f32 / 24.0).to_radians();
                let (ex, ey) = (a.cos() * out * sc, a.sin() * out * sc);
                (er, el, eb, et) = (er.max(ex), el.max(-ex), eb.max(ey), et.max(-ey));
            }
            // (and the seconds of the three in red, which open where the arc of tools does,
            // clockwise from their command)
            if let Some(first) = ring.acts.iter().position(|b| trio(*b)).filter(|_| DELAYS) {
                let (from, st) = (ring.act_angle(first), (36.0f32 / ((g.b0 + g.b1) / 2.0)).to_degrees());
                let to = from + 2.0 * 360.0 / ring.acts.len().max(1) as f32 + 3.5 * st;
                let out = g.b1.max(g.b0 + least) + 10.0;
                for i in 0..=12 {
                    let a = (from - st + (to - from + 2.0 * st) * i as f32 / 12.0).to_radians();
                    let (ex, ey) = (a.cos() * out * sc, a.sin() * out * sc);
                    (er, el, eb, et) = (er.max(ex), el.max(-ex), eb.max(ey), et.max(-ey));
                }
            }
        }
        let clampf = |v: f32, lo: f32, hi: f32| if hi < lo { lo } else { v.clamp(lo, hi) };
        let fit = |cx: f32, cy: f32| (clampf(cx, m.l as f32 + el, m.r as f32 - er).round(), clampf(cy, m.t as f32 + et, m.b as f32 - eb).round());
        let (mut cx, mut cy) = fit(x as f32, y as f32);
        // After a drawn mark: where its disc (the band of commands, which is all that shows as
        // it opens) covers the least of the mark, on this screen and no further from the
        // selection than beside it.
        if let (true, Some(mark), Some(s)) = (clear, self.marks.last(), self.sel) {
            let at = (x as f32, y as f32);
            let (pts, start) = mark_points(mark, at);
            let (rad, gap) = ((g.a1 + CLEAR_EDGE) * sc, CLEAR_GAP * sc);
            let near = |c: (f32, f32)| {
                let out = rad + gap + 1.0;
                c.0 >= s.l as f32 - out && c.0 <= s.r as f32 + out && c.1 >= s.t as f32 - out && c.1 <= s.b as f32 + out
            };
            (cx, cy) = clear_spot(&pts, start, at, rad, gap, |c| fit(c.0, c.1), near);
        }
        ring.cx = cx as i32;
        ring.cy = cy as i32;
        if clear {
            let (dx, dy) = ((x - ring.cx) as f32 / sc, (y - ring.cy) as f32 / sc);
            ring.away = !ring.has(dx.hypot(dy), dy.atan2(dx).to_degrees());
        }
        // (moved in: the spot it was opened from may lie on a command; nothing lights until the
        // pointer moves. Beside a mark: not until the pointer is on the ring)
        ring.armed = (ring.cx - x).abs() < 2 && (ring.cy - y).abs() < 2;
        self.menu = None;
        self.ring = Some(ring);
        self.ring_back = false;
        self.ring_pick(crate::ui::anim::now());
    }

    /// Opens the ring at (x, y) with the tool in use (or the selected mark) already lit and its
    /// options open: what right-click does once something is being drawn.
    pub fn reopen_ring(&mut self, x: i32, y: i32) {
        self.open_ring(x, y);
        let anim = self.animate && !crate::ui::anim::reduced();
        let want = self.row_want();
        let Some(r) = self.ring.as_mut() else { return };
        if self.tool != Tool::None {
            let k = self.tool.idx();
            r.hover = Some(Slot::Tool(k));
            r.armed = false;
            r.origin = (x, y);
            if r.kind == Kind::Two {
                r.sub.go(1.0, SUB, anim);
            }
            let a = r.tool_angle(k);
            r.twedge = Glide::at(a);
            r.twedge_on.go(1.0, 0.12, anim);
        } else if want.is_none() {
            return;
        }
        if let Some((tool, style)) = want {
            let parent = (tool != Tool::None).then(|| tool.idx());
            self.open_opts(tool, style, parent);
        }
    }

    /// The capture is leaving (`Overlay::leave`): the ring goes back the way it came, a little
    /// faster than it closes otherwise, what stands open on it folding away with it.
    pub(super) fn ring_leave(&mut self) {
        let Some(r) = self.ring.as_mut() else { return };
        r.hover = None;
        r.dwell = None;
        r.lingers = None;
        r.shut_opts(true);
        r.arcs_settle(true);
        for g in [&mut r.wedge_on, &mut r.twedge_on, &mut r.rim_on, &mut r.focus] {
            g.go(0.0, 0.08, true);
        }
        if r.closing.is_none() {
            r.closing = Some(crate::ui::anim::now());
        }
        r.leave = true;
    }

    /// Closes the ring (it fades out when animated).
    pub fn close_ring(&mut self) {
        // (with less motion it still dissolves out)
        let anim = self.animate;
        if let Some(r) = self.ring.as_mut() {
            if anim {
                if r.closing.is_none() {
                    r.closing = Some(crate::ui::anim::now());
                }
            } else {
                self.ring = None;
            }
        }
        self.palette = false;
    }

    /// For the welcome's pictures: `b` as the favourite of the open ring, lit as "Favourite
    /// under the pointer" lights the most used command (nothing has been used yet there).
    pub(super) fn ring_fav_made_up(&mut self, b: Btn) {
        if let Some(r) = self.ring.as_mut() {
            r.fav = r.acts.iter().position(|a| *a == b).map(Slot::Act);
        }
        self.ring_pick(crate::ui::anim::now());
    }

    /// Whether the ring is open and taking the mouse (not fading out).
    pub fn ring_live(&self) -> bool {
        self.ring.as_ref().map(|r| r.closing.is_none()).unwrap_or(false)
    }

    /// Whether (x, y) lies on the open ring.
    pub fn on_ring(&self, x: i32, y: i32) -> bool {
        let Some(r) = self.ring.as_ref().filter(|r| r.closing.is_none()) else { return false };
        let sc = self.ui();
        let (dx, dy) = ((x - r.cx) as f32 / sc, (y - r.cy) as f32 / sc);
        r.has(dx.hypot(dy), dy.atan2(dx).to_degrees())
    }

    /// Opens the ring of options of `tool` (with `style`, as `Tool::style`), beside the tool
    /// `parent` (or at the top, for the selected mark's colours and size).
    fn open_opts(&mut self, tool: Tool, style: u8, parent: Option<usize>) {
        let anim = self.animate && !crate::ui::anim::reduced();
        let sc = self.ui();
        let Some(r) = self.ring.as_ref() else { return };
        let (c0, c1) = r.radii_of(false);
        let rm = (c0 + c1) / 2.0;
        // (compact ring with graduated sizes: its options are the smallest step)
        let small = if r.look.grad && r.kind == Kind::Two { 26.0 / 30.0 } else { 1.0 };
        let deg = |px: f32| (px * small / rm).to_degrees();
        let mut parts: Vec<(Option<Btn>, f32)> = Vec::new();
        if tool != Tool::None && tool.count() > 1 {
            for v in 0..tool.count() {
                parts.push((Some(Btn::Var(v)), deg(34.0)));
            }
        }
        if style & 1 != 0 {
            if !parts.is_empty() {
                parts.push((None, deg(10.0)));
            }
            for i in 0..COLORS.len() {
                parts.push((Some(Btn::Color(i)), deg(23.0)));
            }
            parts.push((Some(Btn::Palette), deg(23.0)));
        }
        if style & 2 != 0 {
            if !parts.is_empty() {
                parts.push((None, deg(10.0)));
            }
            parts.push((Some(Btn::Slider), deg(112.0)));
        }
        if parts.is_empty() {
            return;
        }
        let span = parts.iter().map(|p| p.1).sum::<f32>() + deg(12.0);
        let from = parent.map(|k| r.tool_angle(k)).unwrap_or(-90.0);
        // Kept on the screen: turned round the ring as little as it takes.
        let m = self.ring_monitor();
        let (cx, cy) = (r.cx as f32, r.cy as f32);
        let fits = |mid: f32| {
            (0..=8).all(|k| {
                let a = (mid - span / 2.0 + span * k as f32 / 8.0).to_radians();
                let (x, y) = (cx + a.cos() * (c1 + 4.0) * sc, cy + a.sin() * (c1 + 4.0) * sc);
                x >= (m.l + 6) as f32 && y >= (m.t + 6) as f32 && x <= (m.r - 6) as f32 && y <= (m.b - 6) as f32
            })
        };
        let mut mid = from;
        for s in (0..=150).step_by(3) {
            if fits(from + s as f32) {
                mid = from + s as f32;
                break;
            }
            if fits(from - s as f32) {
                mid = from - s as f32;
                break;
            }
        }
        let mut a = mid - span / 2.0 + deg(6.0);
        let mut segs = Vec::new();
        for (b, w) in parts {
            if let Some(b) = b {
                segs.push((b, a, a + w));
            }
            a += w;
        }
        // (one ring: the commands step out first, the options follow into the room; less of a
        // wait when the commands are part of the way out already)
        let wait = if r.kind == Kind::One { OPT_WAIT * (1.0 - r.push.val()).clamp(0.0, 1.0) } else { 0.0 };
        let opts = Opts { tool, style, parent, cmd: None, owner: 0, sticky: false, segs, mid, from, span, since: anim.then(|| crate::ui::anim::now() + std::time::Duration::from_secs_f32(wait)), was: None };
        if let Some(r) = self.ring.as_mut() {
            // (options of another tool still open fold away meanwhile)
            r.open_arc(opts, anim);
        }
    }

    /// Opens the seconds of the red command `cmd` (now, 3 s, 5 s, 10 s): on the ring with tools
    /// as a band inside, where a tool's options open, the commands stepping out, with "now" at
    /// the pointer's own angle so that it lands under the pointer; on the compact ring as an
    /// arc outside the commands, as its tools open, from the command clockwise. `sticky`: a
    /// click on Delay capture or its key opened them, and they stay.
    pub(super) fn ring_secs(&mut self, cmd: Btn, sticky: bool) {
        if !chipped(cmd) {
            return;
        }
        let anim = self.animate && !crate::ui::anim::reduced();
        let mouse = self.mouse;
        let shapes = self.ring_kind.and_then(|k| self.chip_shapes(k, self.look.grad));
        let Some(r) = self.ring.as_mut().filter(|r| r.closing.is_none()) else { return };
        let Some(i) = r.acts.iter().position(|b| *b == cmd) else { return };
        if let Some(o) = r.opts.as_mut().filter(|o| o.cmd == Some(cmd)) {
            o.sticky |= sticky;
        } else {
            let (c0, c1) = r.radii_of(true);
            let rm = (c0 + c1) / 2.0;
            // (the two ways to scroll a whole page are words, not numbers: wider chips; a
            // backdrop's grounds are small samples, its margin a word)
            let units = |b: Btn| (chip_units(b) / rm).to_degrees();
            let (own, sec) = (r.act_angle(i), 360.0 / r.acts.len().max(1) as f32);
            let mut base = own;
            if r.kind == Kind::One && r.armed && !r.kb && r.dist > DEAD_OUT {
                // (a pointer that came along the band lies just over the command's edge)
                let d = turn(own, r.ang);
                if d.abs() <= sec / 2.0 + 3.0 {
                    base = own + d.clamp(-sec / 2.0, sec / 2.0);
                }
            }
            let chips = chips(cmd);
            // (the first choice's middle at `base`, the others after it, each as wide as it is;
            // on a small menu, as wide as its word and icon need where it lies, `chip_shapes`:
            // laid out three times, each choice's need looked at where the last left it)
            let mut deg: Vec<f32> = chips.iter().map(|b| units(*b)).collect();
            let lay = |deg: &[f32]| {
                let start = base - deg.first().copied().unwrap_or(0.0) / 2.0;
                let mut at = start;
                // (Record's sound stands a little apart from its seconds, as on the toolbar)
                let apart = (8.0 / rm).to_degrees();
                let segs: Vec<(Btn, f32, f32)> = chips
                    .iter()
                    .zip(deg)
                    .map(|(b, d)| {
                        if *b == Btn::Sound(0) {
                            at += apart;
                        }
                        let a0 = at;
                        at += d;
                        (*b, a0, at)
                    })
                    .collect();
                (start, at, segs)
            };
            if let Some((shapes, _, side)) = &shapes {
                for _ in 0..3 {
                    let (_, _, segs) = lay(&deg);
                    for (k, (b, a0, a1)) in segs.iter().enumerate() {
                        if let Some((_, stacks)) = shapes.iter().find(|(x, _)| x == b) {
                            let half = stacks.iter().map(|pts| chip_reach(pts, (a0 + a1) / 2.0, rm).1).fold(0.0f32, f32::max);
                            deg[k] = deg[k].max(2.0 * half + 2.0 * (side / rm).to_degrees());
                        }
                    }
                }
            }
            let (start, at, segs) = lay(&deg);
            let wait = if r.kind == Kind::One { OPT_WAIT * (1.0 - r.push.val()).clamp(0.0, 1.0) } else { 0.0 };
            let all = at - start;
            let opts = Opts { tool: Tool::None, style: 0, parent: None, cmd: Some(cmd), owner: i, sticky, segs, mid: start + all / 2.0, from: base, span: all + 1.0, since: anim.then(|| crate::ui::anim::now() + std::time::Duration::from_secs_f32(wait)), was: None };
            r.open_arc(opts, anim);
        }
        r.dwell = None;
        if sticky && r.hover != Some(Slot::Act(i)) && !matches!(r.hover, Some(Slot::Opt(_))) {
            // (asked for by its key: the keyboard leads until the pointer moves on)
            r.hover = Some(Slot::Act(i));
            r.kb = true;
            r.origin = mouse;
        }
        r.arcs_settle(anim);
        self.palette = false;
    }

    /// Works out what the pointer means on the ring, and moves what glides after it.
    fn ring_pick(&mut self, now: Instant) {
        let anim = self.animate && !crate::ui::anim::reduced();
        let sc = self.ui();
        let (mx, my) = self.mouse;
        let want_tool = |t: Tool| t.count() > 1 || t.style() != 0;
        let Some(r) = self.ring.as_mut() else { return };
        if r.closing.is_some() {
            return;
        }
        let g = r.g();
        let (dx, dy) = ((mx - r.cx) as f32 / sc, (my - r.cy) as f32 / sc);
        let (d, ang) = (dx.hypot(dy), dy.atan2(dx).to_degrees());
        // (opened beside the pointer: on its way to the ring, or off to draw the next mark, it
        // would light the command that lies in its direction)
        if r.away && r.has(d, ang) {
            r.away = false;
            r.armed = true;
        }
        if !r.armed && !r.away && ((mx - r.origin.0).abs() > 3 || (my - r.origin.1).abs() > 3) {
            r.armed = true;
        }
        if r.kb && ((mx - r.origin.0).abs() > 4 || (my - r.origin.1).abs() > 4) {
            r.kb = false;
        }
        // (the pointer is cutting across a command on its way to a tool: wait, as below)
        let mut cornering = false;
        if r.armed && !r.kb {
            r.ang = ang;
            r.dist = d;
            let n = r.acts.len().max(1);
            let sec = 360.0 / n as f32;
            let before = r.hover;
            let mut hover = before;
            let mut decided = false;
            // Where the pointer is heading since it left what is lit, a tool or a command:
            // `steep`ly out (or `inward`) towards the choices that stand open, across a
            // neighbour (a third as far out as along, or more), or along the band.
            let anchor = r.anchor;
            let steep = |inward: bool| {
                anchor.map_or(true, |(aa, ad)| {
                    let t = turn(aa, ang).abs().to_radians() * d;
                    t <= 2.0 || if inward { ad - d } else { d - ad } >= 0.35 * t
                })
            };
            // A neighbour the pointer lies on while it is where it may only be passing on
            // its way to the open choices (`slot`: 4000 and the tool, 5000 and the command):
            // it takes over once the pointer has been on it for `PASS`, unless the pointer
            // is heading steeply for the choices. (There nothing ever changed: going along
            // the outer half of the tools, a tool took over only once the pointer was past
            // the reach of the open options. With wide options before it and narrow ones
            // after it, Blur only ever took over from the tool after it.)
            let mut pass = |r: &mut Ring, slot: usize| -> bool {
                if steep(false) {
                    return false;
                }
                match r.dwell {
                    Some((dk, at)) if dk == slot && crate::ui::anim::since(at).as_secs_f32() >= PASS => {
                        r.dwell = None;
                        return true;
                    }
                    Some((dk, _)) if dk == slot => {}
                    _ => r.dwell = Some((slot, now)),
                }
                cornering = true;
                false
            };
            // The ring of options first: outside it, within its span.
            if let Some(o) = &r.opts {
                let (c0, c1) = r.opt_radii();
                let within = turn(o.mid, ang).abs() <= o.span / 2.0 + 3.0;
                // (one ring: the options lie between the tools and the commands and unfold as
                // the commands make room, so only what of their arc is drawn now counts, and
                // only a part that shows already)
                let q = r.opt_q().unwrap_or(1.0);
                let arc = r.opt_arc(o, q);
                let (on_arc, below) = match (r.kind, arc) {
                    (Kind::Two, _) => (within, true),
                    (Kind::One, Some((a0, a1, r1))) => (turn((a0 + a1) / 2.0, ang).abs() <= (a1 - a0) / 2.0 + 3.0, d < r1 + 3.0),
                    (Kind::One, None) => (false, false),
                };
                // (still unfolding, and the pointer is where they will lie, short of the
                // commands as they stand now: it waits for them)
                let coming = r.kind == Kind::One && q < 1.0 && within && d > c0 - 3.0 && d < (c1 + 3.0).min(g.a0 - 2.0);
                if d > c0 - 3.0 && on_arc && below {
                    let k = o.segs.iter().position(|(_, a0, a1)| turn(*a0, ang) >= 0.0 && turn(*a1, ang) < 0.0).unwrap_or_else(|| {
                        let mut best = 0;
                        for (i, (_, a0, a1)) in o.segs.iter().enumerate() {
                            if turn((a0 + a1) / 2.0, ang).abs() < turn((o.segs[best].1 + o.segs[best].2) / 2.0, ang).abs() {
                                best = i;
                            }
                        }
                        best
                    });
                    if r.kind == Kind::Two || r.opt_part(k, q, arc.map(|a| a.2).unwrap_or(c1)) >= 0.05 {
                        hover = Some(Slot::Opt(k));
                    }
                    decided = true;
                } else if coming {
                    decided = true;
                } else if o.cmd.is_some() && r.kind == Kind::Two && within && d > g.a1 - 16.0 {
                    // (on the way from a command to one of its choices further along the arc,
                    // a straight line cuts the outer edge of the neighbouring command: nothing
                    // changes there, or the choices would change under the hand; a command
                    // the pointer stays on takes over)
                    let (owner, i) = (o.owner, ((ang + 90.0) / sec).round().rem_euclid(n as f32) as usize % n);
                    let on = before == Some(Slot::Act(owner)) && i != owner && d <= g.a1 && turn(r.act_angle(owner), ang).abs() >= sec / 2.0 + 2.5;
                    decided = !(on && pass(r, 5000 + i));
                } else if o.cmd.is_some() && r.kind == Kind::One && within && before == Some(Slot::Act(o.owner)) && d > (g.b1 + g.a0) / 2.0 - 3.0 && steep(true) {
                    // (the same on the ring with tools, where the choices lie inside the
                    // commands: heading in to one further along, across the neighbour)
                    decided = true;
                } else if within && matches!(before, Some(Slot::Opt(_)) | Some(Slot::Tool(_))) && d > (g.b0 + g.b1) / 2.0 + 2.0 && d < c0 - 3.0 {
                    // (on the way out from the tool to its options, under them: across the
                    // neighbouring tools, or the commands of one ring, nothing changes; a
                    // tool the pointer stays on takes over)
                    let k = (0..Tool::ALL.len()).min_by(|x, y| turn(r.tool_angle(*x), ang).abs().total_cmp(&turn(r.tool_angle(*y), ang).abs())).unwrap_or(0);
                    let on = matches!(before, Some(Slot::Tool(h)) if h != k && turn(r.tool_angle(h), ang).abs() >= g.tstep / 2.0 + 3.0) && turn(r.tool_angle(k), ang).abs() <= g.tstep / 2.0 && d <= g.b1;
                    decided = !(on && pass(r, 4000 + k));
                }
            }
            if !decided {
                let dead = if before.is_some() && before != r.fav { DEAD_OUT } else { DEAD_IN };
                if d < dead {
                    // (the empty middle; with "Favourite under pointer" it holds the favourite)
                    hover = r.fav;
                } else {
                    let mut i = ((ang + 90.0) / sec).round().rem_euclid(n as f32) as usize % n;
                    if let Some(Slot::Act(h)) = before {
                        if turn(r.act_angle(h), ang).abs() < sec / 2.0 + 2.5 {
                            i = h;
                        }
                    }
                    match r.kind {
                        Kind::One => {
                            let bias = match before {
                                Some(Slot::Tool(_)) => 3.0,
                                Some(Slot::Act(_)) => -3.0,
                                _ => 0.0,
                            };
                            if d < (g.b1 + g.a0) / 2.0 + bias {
                                let nt = Tool::ALL.len();
                                let mut k = ((ang + 90.0) / g.tstep).round().rem_euclid(nt as f32) as usize % nt;
                                if let Some(Slot::Tool(h)) = before {
                                    if turn(r.tool_angle(h), ang).abs() < g.tstep / 2.0 + 3.0 {
                                        k = h;
                                    }
                                }
                                hover = Some(Slot::Tool(k));
                            } else {
                                hover = Some(Slot::Act(i));
                            }
                        }
                        Kind::Two => {
                            let mk = r.markup();
                            let mid = mk.map(|m| r.act_angle(m)).unwrap_or(-90.0);
                            let rel = turn(mid, ang);
                            let in_span = rel.abs() <= r.tool_span() / 2.0 + 5.0;
                            // (the arc of tools is the arc: not while chips stand in its place)
                            let up = r.arc() == Arc::Tools && (matches!(before, Some(Slot::Tool(_)) | Some(Slot::Opt(_))) || (before.is_some() && before == mk.map(Slot::Act)));
                            if up && d > g.b0 - 3.0 && in_span {
                                let nt = Tool::ALL.len();
                                let mut k = (((rel + r.tool_span() / 2.0) / g.tstep).floor().max(0.0) as usize).min(nt - 1);
                                if let Some(Slot::Tool(h)) = before {
                                    if (rel - (h as f32 - 3.0) * g.tstep).abs() < g.tstep / 2.0 + 1.5 {
                                        k = h;
                                    }
                                }
                                hover = Some(Slot::Tool(k));
                            } else if up && Some(i) != mk && d > g.a0 + 12.0 && in_span {
                                // On the way from "Mark up" to a tool at the end of the arc the
                                // pointer cuts across a neighbour: it waits a moment before the
                                // neighbour takes over and the arc shuts.
                                match r.dwell {
                                    Some((di, at)) if di == 1000 + i && crate::ui::anim::since(at).as_secs_f32() >= 0.13 => {
                                        hover = Some(Slot::Act(i));
                                        r.dwell = None;
                                    }
                                    Some((di, _)) if di == 1000 + i => cornering = true,
                                    _ => {
                                        r.dwell = Some((1000 + i, now));
                                        cornering = true;
                                    }
                                }
                            } else {
                                hover = Some(Slot::Act(i));
                            }
                        }
                    }
                }
            }
            r.hover = hover;
            // (where it last lay on what is lit itself: `along`)
            let own = match hover {
                Some(Slot::Tool(k)) => Some((r.tool_angle(k), g.tstep)),
                Some(Slot::Act(i)) => Some((r.act_angle(i), sec)),
                _ => None,
            };
            if own.is_none() {
                r.anchor = None;
            } else if hover != before || own.map_or(false, |(a, wide)| turn(a, ang).abs() <= wide / 2.0) {
                r.anchor = Some((ang, d));
            }
        }
        // A tool the pointer rests on opens its options after a moment; one of the three in red
        // its seconds (kept as 2000 and its place).
        if r.rested.is_some() && r.hover != r.rested.map(|k| if k >= 2000 { Slot::Act(k - 2000) } else { Slot::Tool(k) }) {
            r.rested = None;
        }
        match r.hover {
            Some(Slot::Act(i)) if chipped(r.acts[i]) && !r.kb && r.dist > DEAD_OUT && r.rested != Some(2000 + i) && r.opts.as_ref().map(|o| o.cmd != Some(r.acts[i])).unwrap_or(true) => {
                if !matches!(r.dwell, Some((dk, _)) if dk == 2000 + i) {
                    r.dwell = Some((2000 + i, now));
                }
            }
            Some(Slot::Tool(k)) if r.rested != Some(k) && want_tool(Tool::ALL[k]) && r.opts.as_ref().map(|o| o.parent != Some(k)).unwrap_or(true) => {
                if !matches!(r.dwell, Some((dk, _)) if dk == k) {
                    r.dwell = Some((k, now));
                }
            }
            // (nothing to wait for: no tool rested on, no corner being cut)
            _ => {
                if !cornering {
                    r.dwell = None;
                }
            }
        }
        // From a tool whose options are open to another tool: one that has options takes the
        // band over at once (`SWAP`: it stays open, and with the ring with tools the commands
        // stay stepped out); on one that has none the open ones stay a moment (`LINGER`).
        let (mut swap, mut linger) = (None, false);
        match (r.hover, r.opts.as_ref()) {
            (Some(Slot::Tool(k)), Some(o)) if o.cmd.is_none() && o.parent.is_some() && o.parent != Some(k) => {
                if want_tool(Tool::ALL[k]) && r.rested != Some(k) {
                    swap = Some(k);
                } else if anim {
                    match r.lingers {
                        Some((lk, at)) if lk == k => linger = crate::ui::anim::since(at).as_secs_f32() < LINGER,
                        _ => {
                            r.lingers = Some((k, now));
                            linger = true;
                        }
                    }
                }
            }
            // (the ring with tools: out on the commands, a tool's options stay that moment
            // too, then fold away and the commands step back; a band opens there again only
            // for a command that has choices of its own)
            (Some(Slot::Act(_)), Some(o)) if o.cmd.is_none() && r.kind == Kind::One && anim => match r.lingers {
                Some((3000, at)) => linger = crate::ui::anim::since(at).as_secs_f32() < LINGER,
                _ => {
                    r.lingers = Some((3000, now));
                    linger = true;
                }
            },
            _ => r.lingers = None,
        }
        // The same from a command whose choices are open to another that has choices (the
        // three in red, Backdrop, Whole page, which stand side by side): its own take the
        // band over at once, and the band stays open.
        let chip_swap = match (r.hover, r.opts.as_ref()) {
            (Some(Slot::Act(i)), Some(o)) if o.cmd.is_some() && o.owner != i && chipped(r.acts[i]) && !r.kb && r.dist > DEAD_OUT && r.rested != Some(2000 + i) => Some(r.acts[i]),
            _ => None,
        };
        // (one of the seconds pointed at: a glow breathes round it from this moment on)
        r.beat_on(anim, now);
        // Moving off a tool's options (to a tool without any, or to a command) shuts them.
        let keep_opts = match (r.hover, r.opts.as_ref()) {
            (_, None) => true,
            (Some(Slot::Opt(_)), _) => true,
            // (the seconds go when the pointer leaves for the middle, unless a click or the
            // key opened them)
            (None, Some(o)) => o.cmd.is_none() || o.sticky,
            (Some(Slot::Tool(k)), Some(o)) => o.parent == Some(k) || swap.is_some() || linger,
            // (the seconds stay only while their own command is pointed at)
            (Some(Slot::Act(i)), Some(o)) if o.cmd.is_some() => i == o.owner || chip_swap.is_some(),
            // (the band does not carry over from the tools to the commands)
            (Some(Slot::Act(_)), Some(_)) => linger,
        };
        if !keep_opts {
            r.shut_opts(anim);
            self.palette = false;
        }
        // What glides after it: the arc of tools, the highlights, the far side.
        r.arcs_settle(anim);
        let pointed = r.armed && !r.kb && r.dist > DEAD_OUT;
        match r.hover {
            Some(Slot::Act(i)) => {
                // (it leans a little towards the pointer within its command)
                let sec = 360.0 / r.acts.len().max(1) as f32;
                let lean = if pointed { turn(r.act_angle(i), r.ang).clamp(-sec / 2.0, sec / 2.0) * 0.2 } else { 0.0 };
                let target = r.act_angle(i) + lean;
                let cur = r.wedge.val();
                if r.wedge_on.val() < 0.04 {
                    r.wedge = Glide::at(target);
                } else {
                    r.wedge.go(cur + turn(cur, target), 0.14, anim);
                }
                r.wedge_on.go(1.0, HOVER_IN, anim);
            }
            // (a red command stays lit while its seconds are picked from)
            Some(Slot::Opt(_)) if r.opts.as_ref().map(|o| o.cmd.is_some()).unwrap_or(false) => {
                let target = r.opts.as_ref().map(|o| r.act_angle(o.owner)).unwrap_or(r.wedge.val());
                let cur = r.wedge.val();
                r.wedge.go(cur + turn(cur, target), 0.14, anim);
                r.wedge_on.go(1.0, HOVER_IN, anim);
            }
            Some(Slot::Tool(_)) | Some(Slot::Opt(_)) if r.kind == Kind::Two => {
                // ("Mark up" stays half lit while its tools are picked from)
                r.wedge_on.go(0.5, HOVER_IN, anim);
            }
            _ => r.wedge_on.go(0.0, HOVER_OUT, anim),
        }
        // (the tool whose options are open stays lit while they are picked from)
        let parent = r.opts.as_ref().and_then(|o| o.parent).map(Slot::Tool);
        let lit_tool = match r.hover {
            Some(Slot::Opt(_)) | None => parent.or(r.hover),
            h => h,
        };
        match lit_tool {
            Some(Slot::Tool(k)) => {
                let target = r.tool_angle(k);
                let cur = r.twedge.val();
                if r.twedge_on.val() < 0.04 {
                    r.twedge = Glide::at(target);
                } else {
                    r.twedge.go(cur + turn(cur, target), 0.14, anim);
                }
                r.twedge_on.go(1.0, HOVER_IN, anim);
            }
            _ => r.twedge_on.go(0.0, HOVER_OUT, anim),
        }
        let on = r.look.focus != 0 && r.hover.is_some() && (r.kb || r.dist > DEAD_OUT);
        r.focus.go(if on { 1.0 } else { 0.0 }, 0.2, anim);
        // The light on the edge follows the pointer itself.
        if pointed {
            let cur = r.rim.val();
            if r.rim_on.val() < 0.04 {
                r.rim = Glide::at(r.ang);
            } else {
                r.rim.go(cur + turn(cur, r.ang), 0.06, anim);
            }
        }
        r.rim_on.go(if pointed && r.closing.is_none() { 1.0 } else { 0.0 }, 0.14, anim);
        if let Some(k) = swap {
            let t = Tool::ALL[k];
            self.open_opts(t, t.style(), Some(k));
        }
        if let Some(b) = chip_swap {
            self.ring_secs(b, false);
        }
    }

    /// A tool's options open once the pointer has rested on it (`tick` calls this).
    fn ring_dwell(&mut self) {
        let Some(r) = self.ring.as_ref() else { return };
        if r.lingers.map(|(_, at)| crate::ui::anim::since(at).as_secs_f32() >= LINGER).unwrap_or(false) {
            self.ring_pick(crate::ui::anim::now());
        }
        let Some(r) = self.ring.as_ref() else { return };
        let Some((k, at)) = r.dwell else { return };
        if k >= 4000 {
            // (a neighbour the pointer stays on, where it might only have been passing)
            if crate::ui::anim::since(at).as_secs_f32() >= PASS {
                self.ring_pick(crate::ui::anim::now());
            }
            return;
        }
        if k >= 2000 {
            // (one of the three in red: its seconds)
            if crate::ui::anim::since(at).as_secs_f32() >= DWELL || !self.animate {
                if let Some(b) = r.acts.get(k - 2000).copied() {
                    self.ring_secs(b, false);
                }
            }
            return;
        }
        if k >= 1000 {
            if crate::ui::anim::since(at).as_secs_f32() >= 0.13 {
                self.ring_pick(crate::ui::anim::now());
            }
            return;
        }
        if crate::ui::anim::since(at).as_secs_f32() >= DWELL || !self.animate {
            let t = Tool::ALL[k];
            self.open_opts(t, t.style(), Some(k));
        }
    }

    /// The tool `t` is in use from now on: the rings close.
    pub fn ring_use_tool(&mut self, t: Tool) {
        self.count_use(Btn::Tool(t));
        self.tool = t;
        self.palette = false;
        self.selected = None;
        self.close_ring();
    }

    /// Runs what is lit (a click, a let-go, or Enter).
    pub fn ring_activate(&mut self) -> Action {
        let Some(r) = self.ring.as_ref() else { return Action::None };
        if r.closing.is_some() {
            return Action::None;
        }
        let hover = r.hover;
        let opts = r.opts.clone();
        let kb = r.kb;
        match hover {
            // The empty middle: with a tool's options open the tool is taken; otherwise the
            // ring closes.
            None => {
                match opts {
                    Some(o) if o.tool != Tool::None => self.ring_use_tool(o.tool),
                    // (seconds kept open by a click: a click on nothing lets them go)
                    Some(o) if o.cmd.is_some() => {
                        let anim = self.animate && !crate::ui::anim::reduced();
                        if let Some(r) = self.ring.as_mut() {
                            r.shut_opts(anim);
                            r.step_out(anim);
                        }
                    }
                    _ => {
                        // (hidden by the middle for the first time ever: say once how it
                        // comes back)
                        let at = self.ring.as_ref().map(|r| (r.cx, r.cy));
                        self.close_ring();
                        if let (Some(at), false) = (at, crate::config::get().ring_hint_seen) {
                            crate::config::update(|c| c.ring_hint_seen = true);
                            self.ring_hint = Some(at);
                        }
                    }
                }
                Action::None
            }
            Some(Slot::Act(i)) => {
                let b = r.acts[i];
                match b {
                    MARKUP => {
                        if kb {
                            if let Some(r) = self.ring.as_mut() {
                                r.hover = Some(Slot::Tool(0));
                                r.sub.go(1.0, SUB, self.animate && !crate::ui::anim::reduced());
                            }
                        }
                        Action::None
                    }
                    Btn::Close => Action::Close,
                    Btn::Undo => {
                        self.count_use(Btn::Undo);
                        self.undo();
                        Action::None
                    }
                    // (the stopwatch never captures: its seconds open and stay)
                    Btn::Delay => {
                        self.ring_secs(Btn::Delay, true);
                        Action::None
                    }
                    // (Backdrop takes nothing: it goes on or off, the ring stays for what
                    // is done with the picture next, and its choices open and stay)
                    Btn::Backdrop => {
                        self.click(b);
                        if self.backdrop.is_some() {
                            self.ring_secs(Btn::Backdrop, true);
                        }
                        Action::None
                    }
                    _ => {
                        // (scrolling and recording keep no marks: with marks placed the first
                        // click only says so, in the middle, and the ring stays)
                        let warn = matches!(b, Btn::Scroll | Btn::Record | Btn::Gif) && !self.marks.is_empty() && self.warned != Some(b);
                        let a = self.click(b);
                        if !warn {
                            self.close_ring();
                        }
                        a
                    }
                }
            }
            Some(Slot::Tool(k)) => {
                let t = Tool::ALL[k];
                let open_for = opts.as_ref().map(|o| o.parent == Some(k)).unwrap_or(false);
                if (t.count() > 1 || t.style() != 0) && !open_for {
                    self.open_opts(t, t.style(), Some(k));
                } else {
                    self.ring_use_tool(t);
                }
                Action::None
            }
            Some(Slot::Opt(j)) => {
                let Some(o) = opts else { return Action::None };
                let Some((b, _, _)) = o.segs.get(j).copied() else { return Action::None };
                if let Some(cmd) = o.cmd {
                    // A seconds chip: now, or after a countdown. (A recording keeps no marks:
                    // with marks placed the first click only says so, and the ring stays.)
                    let warn = matches!(cmd, Btn::Scroll | Btn::Record | Btn::Gif) && !self.marks.is_empty() && self.warned != Some(cmd);
                    let a = self.click(b);
                    if !warn && matches!(a, Action::Record | Action::Gif | Action::Scroll | Action::ScrollHand) {
                        self.close_ring();
                    }
                    return a;
                }
                match b {
                    Btn::Var(v) => {
                        if o.tool != Tool::None && v < o.tool.count() {
                            self.vars[o.tool.idx()] = v;
                            if crate::config::get().vars != self.vars {
                                let vars = self.vars;
                                crate::config::update(|c| c.vars = vars);
                            }
                            self.ring_use_tool(o.tool);
                        }
                    }
                    Btn::Color(i) => {
                        self.set_color(COLORS[i]);
                        if o.tool != Tool::None {
                            self.ring_use_tool(o.tool);
                        } else {
                            self.close_ring();
                        }
                    }
                    Btn::Palette => self.palette = !self.palette,
                    Btn::Slider => {
                        if kb && o.tool != Tool::None {
                            self.ring_use_tool(o.tool);
                        }
                    }
                    _ => {}
                }
                Action::None
            }
        }
    }

    /// The size from where the pointer is along the size's arc.
    fn ring_slide(&mut self) {
        let Some(r) = self.ring.as_ref() else { return };
        let Some(o) = &r.opts else { return };
        let Some((_, a0, a1)) = o.segs.iter().find(|(b, _, _)| *b == Btn::Slider).copied() else { return };
        let (c0, c1) = r.opt_radii();
        let pad = (10.0 / ((c0 + c1) / 2.0)).to_degrees();
        let a = o.mid + turn(o.mid, r.ang);
        let f = ((a - a0 - pad) / (a1 - a0 - 2.0 * pad).max(1.0)).clamp(0.0, 1.0);
        // (a drag of the size says a size outright, as the toolbar's slider does)
        let was = std::mem::replace(&mut self.drag, Drag::Slider);
        self.set_size(1.0 + f * (SIZE_MAX - 1.0));
        self.drag = was;
    }

    /// The button went down on the ring.
    pub fn ring_down(&mut self, x: i32, y: i32) {
        self.mouse = (x, y);
        self.ring_pick(crate::ui::anim::now());
        let on_slider = {
            let Some(r) = self.ring.as_mut() else { return };
            r.pressed = true;
            r.kb = false;
            r.armed = true;
            matches!((r.hover, &r.opts), (Some(Slot::Opt(j)), Some(o)) if o.segs.get(j).map(|s| s.0 == Btn::Slider).unwrap_or(false))
        };
        if on_slider {
            if self.selected.map(|i| i < self.marks.len()).unwrap_or(false) {
                self.checkpoint();
            }
            if let Some(r) = self.ring.as_mut() {
                r.sliding = true;
            }
            self.ring_slide();
        }
    }

    /// The pointer moved with the ring open.
    pub fn ring_moved(&mut self, x: i32, y: i32) {
        self.mouse = (x, y);
        let sliding = self.ring.as_ref().map(|r| r.sliding).unwrap_or(false);
        if sliding {
            let sc = self.ui();
            if let Some(r) = self.ring.as_mut() {
                let (dx, dy) = ((x - r.cx) as f32 / sc, (y - r.cy) as f32 / sc);
                r.ang = dy.atan2(dx).to_degrees();
            }
            self.ring_slide();
        } else {
            self.ring_pick(crate::ui::anim::now());
        }
    }

    /// The button was let go after it went down on the ring: what is lit runs (not after a
    /// drag along the size's arc).
    pub fn ring_up(&mut self, x: i32, y: i32) -> Action {
        self.mouse = (x, y);
        let Some(r) = self.ring.as_mut() else { return Action::None };
        r.pressed = false;
        if r.sliding {
            r.sliding = false;
            // (a press on the size that changed nothing is not a change)
            if self.history.last() == Some(&self.marks) {
                self.history.pop();
            }
            return Action::None;
        }
        self.ring_pick(crate::ui::anim::now());
        self.ring_activate()
    }

    /// A key with the ring open. None: the ring does not take it.
    pub fn ring_key(&mut self, k: Key) -> Option<Action> {
        let (mx, my) = self.mouse;
        let Some(r) = self.ring.as_mut() else { return None };
        if r.closing.is_some() {
            return None;
        }
        let n = r.acts.len();
        let nt = Tool::ALL.len();
        let mk = r.markup();
        let lead = |r: &mut Ring| {
            r.kb = true;
            r.origin = (mx, my);
        };
        match k {
            Key::Esc => {
                // One ring at a time: the options, then the arc of tools, then the ring.
                if self.palette {
                    self.palette = false;
                } else if let Some(o) = r.shut_opts(self.animate && !crate::ui::anim::reduced()) {
                    // (back to the tool the options belonged to, so the keys go on from it; from
                    // the seconds, to their command)
                    let back = if o.cmd.is_some() { Some(Slot::Act(o.owner)) } else { o.parent.map(Slot::Tool) };
                    if matches!(r.hover, Some(Slot::Opt(_))) || r.hover.is_none() {
                        r.hover = back;
                    }
                    // (the pointer may still lie on that tool: they are not to open again by
                    // themselves a moment later)
                    r.rested = if o.cmd.is_some() { Some(2000 + o.owner) } else { o.parent };
                } else if r.kind == Kind::Two && matches!(r.hover, Some(Slot::Tool(_))) {
                    r.hover = mk.map(Slot::Act);
                } else {
                    self.close_ring();
                }
            }
            Key::Left | Key::Right => {
                let d: isize = if k == Key::Right { 1 } else { -1 };
                lead(r);
                // (the choices of a command stand open and the keys are on that command: Left
                // and Right go into them, not on round the ring and away from them)
                let chips = r.opts.as_ref().filter(|o| o.cmd.is_some()).map(|o| (o.owner, o.segs.len()));
                r.hover = Some(match r.hover {
                    Some(Slot::Act(i)) if chips.map(|c| c.0 == i).unwrap_or(false) => Slot::Opt(if d > 0 { 0 } else { chips.map(|c| c.1).unwrap_or(1) - 1 }),
                    Some(Slot::Opt(j)) => {
                        let len = r.opts.as_ref().map(|o| o.segs.len()).unwrap_or(1) as isize;
                        Slot::Opt((j as isize + d).rem_euclid(len) as usize)
                    }
                    Some(Slot::Tool(t)) if r.kind == Kind::Two => Slot::Tool((t as isize + d).clamp(0, nt as isize - 1) as usize),
                    Some(Slot::Tool(t)) => Slot::Tool((t as isize + d).rem_euclid(nt as isize) as usize),
                    Some(Slot::Act(i)) => Slot::Act((i as isize + d).rem_euclid(n as isize) as usize),
                    None => Slot::Act(if d > 0 { 0 } else { n - 1 }),
                });
                if !matches!(r.hover, Some(Slot::Opt(_))) {
                    r.shut_opts(self.animate && !crate::ui::anim::reduced());
                    self.palette = false;
                }
            }
            Key::Down | Key::Up => {
                // Down goes out to the tools (and to a tool's options), Up comes back.
                let out = k == Key::Down;
                lead(r);
                let tools_at = |r: &Ring, a: f32| (0..nt).min_by(|x, y| turn(r.tool_angle(*x), a).abs().total_cmp(&turn(r.tool_angle(*y), a).abs())).unwrap_or(0);
                let acts_at = |r: &Ring, a: f32| (0..n).min_by(|x, y| turn(r.act_angle(*x), a).abs().total_cmp(&turn(r.act_angle(*y), a).abs())).unwrap_or(0);
                match (out, r.hover) {
                    (true, Some(Slot::Act(i))) if r.opts.as_ref().map(|o| o.cmd.is_some() && o.owner == i).unwrap_or(false) => r.hover = Some(Slot::Opt(0)),
                    (true, Some(Slot::Act(i))) => {
                        r.hover = Some(Slot::Tool(if r.kind == Kind::Two { if Some(i) == mk { 0 } else { usize::MAX } } else { tools_at(r, r.act_angle(i)) }));
                        if r.hover == Some(Slot::Tool(usize::MAX)) {
                            r.hover = mk.map(Slot::Act);
                        }
                    }
                    (true, None) => r.hover = Some(if r.kind == Kind::Two { mk.map(Slot::Act).unwrap_or(Slot::Act(0)) } else { Slot::Tool(0) }),
                    (true, Some(Slot::Tool(t))) => {
                        let tool = Tool::ALL[t];
                        if tool.count() > 1 || tool.style() != 0 {
                            self.open_opts(tool, tool.style(), Some(t));
                            if let Some(r) = self.ring.as_mut() {
                                r.hover = Some(Slot::Opt(0));
                            }
                        }
                    }
                    (false, Some(Slot::Opt(_))) => {
                        let p = r.opts.as_ref().and_then(|o| o.parent);
                        let owner = r.opts.as_ref().filter(|o| o.cmd.is_some()).map(|o| o.owner);
                        r.shut_opts(self.animate && !crate::ui::anim::reduced());
                        self.palette = false;
                        r.hover = owner.map(Slot::Act).or(p.map(Slot::Tool));
                        r.rested = owner.map(|i| 2000 + i).or(p);
                    }
                    (false, Some(Slot::Tool(t))) => r.hover = Some(Slot::Act(if r.kind == Kind::Two { mk.unwrap_or(0) } else { acts_at(r, r.tool_angle(t)) })),
                    // (Down on a command whose choices stand open goes into them; in them it
                    // goes nowhere: they are the outermost)
                    _ => {}
                }
            }
            Key::Enter => {
                if let Some(r) = self.ring.as_mut() {
                    r.kb = true;
                }
                let a = self.ring_activate();
                self.ring_pick_keep();
                self.refresh();
                return Some(a);
            }
            _ => return None,
        }
        self.ring_pick_keep();
        self.refresh();
        Some(Action::None)
    }

    /// Moves what glides after the lit slot, without asking the pointer (the keyboard leads).
    fn ring_pick_keep(&mut self) {
        let kb = self.ring.as_ref().map(|r| r.kb).unwrap_or(false);
        if kb {
            if let Some(r) = self.ring.as_mut() {
                r.armed = false;
            }
        }
        self.ring_pick(crate::ui::anim::now());
        if let Some(r) = self.ring.as_mut() {
            r.armed = !kb && !r.away;
        }
    }

    /// One frame of the ring: its closing ends, a tool's options open after the pointer rested.
    pub fn ring_tick(&mut self) {
        let anim = self.animate && !crate::ui::anim::reduced();
        // (one ring: while the commands and the options move, what lies under a resting
        // pointer changes, so it is asked again every frame)
        let moving = self.ring.as_ref().map(|r| r.kind == Kind::One && r.closing.is_none() && !r.sliding && (r.push.busy() || r.gone.is_some() || r.opt_q().map(|q| q < 1.0).unwrap_or(false))).unwrap_or(false);
        if moving {
            self.ring_pick(crate::ui::anim::now());
        }
        if let Some(r) = self.ring.as_mut() {
            r.arcs_settle(anim);
        }
        let gone = if crate::ui::anim::reduced() { DISSOLVE } else { CLOSE };
        if self.ring.as_ref().and_then(|r| r.closing).map(|c| crate::ui::anim::since(c).as_secs_f32() >= gone).unwrap_or(false) {
            self.ring = None;
            return;
        }
        self.ring_dwell();
    }

    /// What of the open ring takes the mouse, for the palette to keep clear of: the commands
    /// and all inside them as one disc; with two rings also the arc of tools and the arc of
    /// options, which stand outside the commands.
    pub(super) fn ring_keep(&self) -> Vec<Keep> {
        let Some(r) = self.ring.as_ref() else { return Vec::new() };
        let sc = self.ui();
        let g = r.g();
        let (cx, cy) = (r.cx as f32, r.cy as f32);
        let mut v = vec![Keep::Disc(cx, cy, g.a1 * sc)];
        if r.kind == Kind::Two {
            if r.sub.val() > 0.0 || r.opts.is_some() {
                let mid = r.markup().map(|m| r.act_angle(m)).unwrap_or(-90.0);
                let half = r.tool_span() / 2.0 + 3.0;
                v.push(Keep::Arc(cx, cy, g.b0 * sc, g.b1 * sc, mid - half, mid + half));
            }
            if let Some(o) = &r.opts {
                let (c0, c1) = r.opt_radii();
                v.push(Keep::Arc(cx, cy, c0 * sc, c1 * sc, o.mid - o.span / 2.0, o.mid + o.span / 2.0));
            }
        }
        v
    }

    /// Where the palette (`w` by `h`) goes, opened from "More colours" on the ring of options:
    /// beside the ring, as near that dot as it can lie without covering a command, a tool or
    /// an option (`panel_spot`): outwards from the dot first, then across the ring, then to
    /// either side. 12 units clear of the nearest arc, 8 from the screen's edges. The last
    /// says that it hangs above the dot, so that it grows upward.
    pub(super) fn ring_palette_at(&self, w: i32, h: i32) -> Option<(i32, i32, bool)> {
        let r = self.ring.as_ref()?;
        let o = r.opts.as_ref()?;
        let (_, a0, a1) = *o.segs.iter().find(|(b, _, _)| *b == Btn::Palette)?;
        let (c0, c1) = r.opt_radii();
        let a = ((a0 + a1) / 2.0).to_radians();
        {
            let m = self.ring_monitor();
            let rm = (c0 + c1) / 2.0 * self.ui();
            let from = (r.cx as f32 + a.cos() * rm, r.cy as f32 + a.sin() * rm);
            if let Some((x, y)) = panel_spot(w, h, from, (a.cos(), a.sin()), &self.ring_keep(), 12.0 * self.ui(), m, self.ux(8.0), self.ui() * 2.0) {
                return Some((x, y, (y + h / 2) < from.1 as i32));
            }
        }
        // No clear place on any side: a screen too small for the ring with its options and the
        // palette together. Then the place that covers least of what matters: never the dot
        // that opened it, the tool's options (what is being chosen from) as little as can be,
        // the commands next. (It used to go out from the dot, kept on the screen, over whatever
        // lay there, the options too.)
        let m = self.ring_monitor();
        let e = self.ux(8.0);
        let rm = (c0 + c1) / 2.0 * self.ui();
        let dot = (r.cx as f32 + a.cos() * rm, r.cy as f32 + a.sin() * rm);
        let dot_r = (c1 - c0) / 2.0 * self.ui() + self.ux(4.0) as f32;
        let keep = self.ring_keep();
        let opts = Keep::Arc(r.cx as f32, r.cy as f32, c0 * self.ui(), c1 * self.ui(), o.mid - o.span / 2.0, o.mid + o.span / 2.0);
        let (lo_x, hi_x, lo_y, hi_y) = (m.l + e, (m.r - e - w).max(m.l + e), m.t + e, (m.b - e - h).max(m.t + e));
        let step = self.ux(12.0).max(4);
        let mut best: Option<(f32, f32, (i32, i32))> = None;
        let mut y = lo_y;
        while y <= hi_y {
            let mut x = lo_x;
            while x <= hi_x {
                let covers_dot = dot.0 + dot_r > x as f32 && dot.0 - dot_r < (x + w) as f32 && dot.1 + dot_r > y as f32 && dot.1 - dot_r < (y + h) as f32;
                if !covers_dot {
                    // (what it covers, by points over it: an option counts four times a command)
                    let mut cost = 0.0;
                    for i in 0..8 {
                        for j in 0..6 {
                            let (px, py) = (x as f32 + (i as f32 + 0.5) * w as f32 / 8.0, y as f32 + (j as f32 + 0.5) * h as f32 / 6.0);
                            if opts.meets(px, py, px + 1.0, py + 1.0) {
                                cost += 4.0;
                            } else if keep.iter().any(|k| k.meets(px, py, px + 1.0, py + 1.0)) {
                                cost += 1.0;
                            }
                        }
                    }
                    let near = ((x + w / 2) as f32 - dot.0).hypot((y + h / 2) as f32 - dot.1);
                    if best.map(|(c, n, _)| cost < c || (cost == c && near < n)).unwrap_or(true) {
                        best = Some((cost, near, (x, y)));
                    }
                }
                x += step;
            }
            y += step;
        }
        let (x, y) = best.map(|b| b.2).unwrap_or((lo_x, lo_y));
        Some((x, y, (y + h / 2) < dot.1 as i32))
    }

    /// How far the open ring reaches from its middle now, in units: the commands (stepped out
    /// or not) or what stands open outside them.
    #[cfg(test)]
    pub fn ring_reach(&self) -> Option<f32> {
        self.ring.as_ref().map(|r| r.reach())
    }

    /// What the ring covers, for repainting.
    pub fn ring_extent(&self) -> Option<R> {
        let r = self.ring.as_ref()?;
        let g = r.g();
        // (it grows with what opens on the ring and does not shrink again while this ring is
        // open: a smaller box when the options had folded away meant the blurred picture under
        // the ring, and with it every band, worked out anew in that one frame, the slowest of
        // a fold; and the glass changed a trace with it)
        let reach = (r.reach().max(if r.kind == Kind::Two { g.b1 } else { g.a1 }) + 44.0).max(r.ext_kept.get());
        r.ext_kept.set(reach);
        let m = (reach * self.ui()).ceil() as i32;
        Some(R { l: r.cx - m, t: r.cy - m, r: r.cx + m, b: r.cy + m })
    }

    /// What the hub says now: a name and a line under it.
    fn hub_words(&self, r: &Ring) -> (String, String) {
        match r.hover {
            Some(Slot::Act(i)) => {
                let b = r.acts[i];
                if self.warned == Some(b) {
                    return (HUB_WARN.0.into(), HUB_WARN.1.into());
                }
                if b == Btn::Undo && !self.can_undo() {
                    return ("Undo".into(), HUB_NO_UNDO.into());
                }
                let (n, s) = act_words(b, self.private_hidden());
                // (the shortcut instead, with "Show shortcuts"; "most used" for the favourite
                // that waits in the middle)
                if r.fav == r.hover && r.dist <= DEAD_OUT && !r.kb {
                    return (n.into(), HUB_FAV.into());
                }
                if r.look.keys {
                    if let Some(k) = shortcut(b) {
                        return (n.into(), crate::ui::keys(k));
                    }
                }
                (n.into(), s.into())
            }
            Some(Slot::Tool(k)) => {
                let tool = Tool::ALL[k];
                let (n, s) = tool_words(tool);
                if r.look.keys {
                    if let Some(key) = tool.shortcut(self.vars[tool.idx()]) {
                        return (n.into(), key.into());
                    }
                }
                (n.into(), s.into())
            }
            Some(Slot::Opt(j)) => {
                let Some(o) = &r.opts else { return (String::new(), String::new()) };
                if let Some(cmd) = o.cmd {
                    if self.warned == Some(cmd) {
                        return (HUB_WARN.0.into(), HUB_WARN.1.into());
                    }
                    if o.segs.get(j).map(|s| s.0) == Some(Btn::BackPad) {
                        return ("Margin".into(), self.back_pad_word().into());
                    }
                    return o.segs.get(j).map(|s| secs_words(cmd, s.0)).unwrap_or_default();
                }
                match o.segs.get(j) {
                    Some(seg) => {
                        let (n, mut s) = opt_words(o.tool, o.style, seg.0, self.width);
                        if r.look.keys {
                            if let Btn::Var(v) = seg.0 {
                                if let Some(key) = o.tool.shortcut(v) {
                                    s = key.into();
                                }
                            }
                        }
                        (n, s)
                    }
                    None => (String::new(), String::new()),
                }
            }
            None => {
                let s = self.sel.map(|s| self.out_size().unwrap_or((s.w(), s.h()))).map(|(w, h)| format!("{w} × {h}")).unwrap_or_default();
                let sub = match &r.opts {
                    Some(o) if o.tool != Tool::None => HUB_DRAW,
                    _ => HUB_CLOSE,
                };
                (s, sub.into())
            }
        }
    }

    /// Draws the ring (with its hub's words added to `labels`).
    pub fn draw_ring(&self, pm: &mut PixmapMut, labels: &mut Vec<(String, i32, i32, Font, u32)>) {
        let Some(r) = self.ring.as_ref() else { return };
        let Some(ext) = self.ring_extent() else { return };
        let sc = self.ui();
        let g = r.g();
        let look = r.look;
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        let (cx, cy) = (r.cx as f32, r.cy as f32);
        let reduced = crate::ui::anim::reduced();
        // Opening runs forward; closing runs it backwards, faster (with less motion: a fade).
        // The ring that came back after a mark stands whole from its first frame and only
        // fades in; it closes as any other.
        let quick = r.quick && !reduced;
        let p = match (reduced, r.closing) {
            (true, _) => OPEN + 1.0,
            // (leaving with the capture: all the way back a moment before the window is gone)
            (false, Some(c)) => (if quick { OPEN } else { r.opened().min(OPEN) } - crate::ui::anim::since(c).as_secs_f32() * if r.leave { OPEN / (super::LEAVE * 0.9) } else { 1.8 }).max(0.0),
            (false, None) if quick => OPEN + 1.0,
            (false, None) => r.opened(),
        };
        // (with less motion: no drawing in or out, a 130 ms dissolve instead)
        let global = match (reduced, r.closing) {
            (true, Some(c)) => 1.0 - (crate::ui::anim::since(c).as_secs_f32() / DISSOLVE).clamp(0.0, 1.0),
            (true, None) => (r.opened() / DISSOLVE).clamp(0.0, 1.0),
            (false, None) if quick => ease_out(r.opened() / RETURN),
            _ => 1.0,
        };
        // (and its icons come the last few units of their way meanwhile)
        let arrive = if quick && r.closing.is_none() { RETURN_TRAVEL * (1.0 - ease_out(r.opened() / RETURN)) } else { 0.0 };
        let sw = ease_out(p / SWEEP);
        let sw_b = ease_out((p - 0.05) / SWEEP);
        let box_ = R { l: ext.l.clamp(0, w), t: ext.t.clamp(0, h), r: ext.r.clamp(0, w), b: ext.b.clamp(0, h) };
        if box_.w() <= 0 || box_.h() <= 0 || p <= 0.0 {
            return;
        }
                // What was there before: the far side is mixed back towards it.
        // (while it is what was there at the frame before, that copy serves again: at the
        // larger sizes a new one and its comparison were a millisecond of every frame)
        let row = (box_.w() * 4) as usize;
        let mut same = glass::rows_same(pm.data_mut(), w, [box_.l, box_.t, box_.r, box_.b], &r.was.borrow());
        let old: std::rc::Rc<Vec<u8>> = if same { r.was.borrow().clone() } else { std::rc::Rc::new(snapshot(pm, box_)) };
        let old_rc = old;
        let old: &[u8] = &old_rc;
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            (box_.l, box_.t, box_.r, box_.b, self.marks_key(), self.sel.map(|s| (s.l, s.t, s.r, s.b)), theme(), (sc * 100.0) as i32, self.privates.len()).hash(&mut hs);
            hs.finish()
        };
        let bd = {
            let mut under = r.under.borrow_mut();
            match under.as_ref() {
                Some((k, bd)) if *k == key => bd.clone(),
                _ => {
                    let bd = glass::backdrop(pm.as_ref().data(), w as usize, h as usize, box_.l, box_.t, box_.w(), box_.h()).map(|b| {
                        let st = glass::stats(&b);
                        std::rc::Rc::new((b, st))
                    });
                    *under = Some((key, bd.clone()));
                    bd
                }
            }
        };
        let (bx, by) = (box_.l as f32, box_.t as f32);
        let bdl = bd.as_deref().map(|(b, st)| (b, *st));
        // (the ring's glass is thin bands and arcs: as a small panel, it keeps what is behind it
        // and needs no calming of a large surface)
        let thin = 60.0 * sc;
        let id = tiny_skia::Transform::identity();
        let fill = |pm: &mut PixmapMut, path: &tiny_skia::Path, rgb: u32, a: u8| pm.fill_path(path, &paint(rgb, a), tiny_skia::FillRule::Winding, id, None);
        let stroke = |pm: &mut PixmapMut, path: &tiny_skia::Path, rgb: u32, a: u8, wd: f32| pm.stroke_path(path, &paint(rgb, a), &tiny_skia::Stroke { width: wd, line_cap: tiny_skia::LineCap::Round, ..Default::default() }, id, None);
        let line_path = |pts: &[(f32, f32)]| {
            let mut pb = tiny_skia::PathBuilder::new();
            pb.move_to(pts[0].0, pts[0].1);
            for q in &pts[1..] {
                pb.line_to(q.0, q.1);
            }
            pb.finish()
        };
        // A sheen across the top of the glass, as light falls on it (`glass::fill_lit`).
        let sheen_a: u8 = if theme() == 1 { 70 } else { 12 };
        let glass_band = |pm: &mut PixmapMut, r0: f32, r1: f32, a0: f32, a1: f32| {
            if let Some(path) = band_path(cx, cy, r0 * sc, r1 * sc, a0, a1) {
                glass::fill_lit_with(pm, bdl, &path, bx, by, thin, thin, sc, 168, Some((cy - r1 * sc, 2.0 * r1 * sc, sheen_a)));
            }
        };
        let arc_line = |pm: &mut PixmapMut, rad: f32, a0: f32, a1: f32, rgb: u32, alpha: u8, wd: f32| {
            if a1 - a0 >= 359.9 {
                stroke_circle(pm, cx, cy, rad * sc, wd, rgb, alpha);
            } else if a1 > a0 {
                if let Some(path) = line_path(&arc_pts(cx, cy, rad * sc, a0, a1)) {
                    stroke(pm, &path, rgb, alpha, wd);
                }
            }
        };
        let hair = la(38);
        // A deep, soft shadow under the ring (the hole shows the selection again).
        // Everything the glass and the shadow below are drawn from: the same, and with the same
        // picture under them, they are put back as last drawn (at 150 % on a 4K screen they were
        // most of a frame's time, drawn again for every move of the pointer).
        let sigs: [u64; 3] = {
            use std::hash::{Hash, Hasher};
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            let q = |v: f32| (v * 100.0).round() as i64;
            (key, q(cx), q(cy), q(sw), q(sw_b), look.halo, r.kind == Kind::One, q(g.a0), q(g.a1), q(g.b0), q(g.b1)).hash(&mut hs);
            let bands = hs.finish();
            // (whether the arc of tools is drawn at all, and finely how far: rounded to a
            // hundredth, an arc all but folded away, still drawn as a small empty tile, was
            // kept and then put back for ever once it was gone)
            let sv = r.sub.val();
            (sv > 0.001, (sv * 10_000.0).round() as i64).hash(&mut hs);
            r.markup().map(|m| q(r.act_angle(m))).hash(&mut hs);
            let arc = hs.finish();
            // (and how far each has come, finely, besides where it lies: rounded, a ring of
            // options all but open was kept as if open and put back for ever, a hair off)
            if let Some((o, k)) = r.gone_q() {
                (k >= 1.0, (k * 10_000.0).round() as i64).hash(&mut hs);
                r.opt_arc(o, k).map(|(a, b, c)| (q(a), q(b), q(c))).hash(&mut hs);
            }
            if let (Some(o), Some(k)) = (&r.opts, r.opt_q()) {
                (k >= 1.0, (k * 10_000.0).round() as i64).hash(&mut hs);
                r.opt_arc(o, k).map(|(a, b, c)| (q(a), q(b), q(c))).hash(&mut hs);
            }
            q(r.opt_radii().0).hash(&mut hs);
            [bands, arc, hs.finish()]
        };
        let glint = r.closing.is_none() && p < SWEEP + 0.06 && !look.halo;
        // (kept with what lies under the ring now: anything kept over another picture goes.
        // All three are held: the bands stay kept while the arc of tools and the options are,
        // so that when those fold away the bands are put back, not drawn again: that first
        // frame of a fold was the slowest of all.)
        let keep = |pm: &mut PixmapMut, same: &mut bool, level: usize| {
            if r.kept_last[level].replace(sigs[level]) != sigs[level] {
                return;
            }
            if !*same {
                r.was.replace(old_rc.clone());
                r.kept.iter().for_each(|k| *k.borrow_mut() = None);
                *same = true;
            }
            let mut pic = snapshot(pm, box_);
            let part = changed_part(&mut pic, old, box_);
            *r.kept[level].borrow_mut() = Some((sigs[level], pic, part));
        };
        // How much of it is there already: the deepest picture kept that still holds.
        let have = if glint || !same { 0 } else { (0..3).rev().find(|l| matches!(r.kept[*l].borrow().as_ref(), Some((s, _, _)) if *s == sigs[*l])).map(|l| l + 1).unwrap_or(0) };
        if have > 0 {
            if let Some((_, kept, part)) = r.kept[have - 1].borrow().as_ref() {
                // (only where it differs from what lies under it: elsewhere the box holds that
                // already, `same` says so)
                let (c0, c1) = (((part.l - box_.l) * 4) as usize, ((part.r - box_.l) * 4) as usize);
                if c1 > c0 {
                    glass::rows_par(pm.data_mut(), w, [part.l, part.t, part.r, part.b], |i, line| {
                        let k = (part.t - box_.t) as usize + i;
                        line.copy_from_slice(&kept[k * row + c0..k * row + c1]);
                    });
                }
            }
        }
        let laid = have >= 1;
        let shade = sw * sw;
        if shade > 0.01 && !laid {
            // (one soft gradient: deep under the band, gone 38 units beyond it; worked out for
            // each pixel here, on all cores: as a gradient fill it was 5 ms of every frame of
            // the opening at the larger sizes. The hole in the middle is left as it was.)
            let (sy, r_out) = (cy + 14.0 * sc, (g.a1 + 30.0) * sc);
            let edge = ((g.a1 - 8.0) * sc / r_out).clamp(0.0, 0.99);
            let mid = edge + (1.0 - edge) * 0.45;
            let (deep, soft) = ((110.0 * shade) as u8 as f32, (34.0 * shade) as u8 as f32);
            let inner = if r.kind == Kind::One { g.b0 } else { g.a0 } * sc - 1.0;
            glass::rows_par(pm.data_mut(), w, [box_.l, box_.t, box_.r, box_.b], |i, line| {
                let y = box_.t + i as i32;
                let dy = y as f32 + 0.5 - sy;
                let half = (r_out * r_out - dy * dy).max(0.0).sqrt();
                let (x0, x1) = (((cx - half).floor() as i32).max(box_.l), ((cx + half).ceil() as i32).min(box_.r));
                // (the part of this row inside the hole)
                let hy = y as f32 + 0.5 - cy;
                let hh = (inner * inner - hy * hy).max(0.0).sqrt();
                let (h0, h1) = if hh > 0.0 { ((cx - hh).ceil() as i32, (cx + hh).floor() as i32) } else { (0, 0) };
                for x in x0..x1 {
                    if x >= h0 && x < h1 {
                        continue;
                    }
                    let dx = x as f32 + 0.5 - cx;
                    let t = (dx * dx + dy * dy).sqrt() / r_out;
                    let a = if t <= edge {
                        deep
                    } else if t <= mid {
                        deep + (soft - deep) * (t - edge) / (mid - edge)
                    } else if t < 1.0 {
                        soft * (1.0 - (t - mid) / (1.0 - mid))
                    } else {
                        continue;
                    };
                    let k = 255 - (a + 0.5) as u32;
                    let px = &mut line[(x - box_.l) as usize * 4..][..4];
                    for c in px.iter_mut().take(3) {
                        let v = *c as u32 * k + 128;
                        *c = ((v + (v >> 8)) >> 8) as u8;
                    }
                }
            });
        }
        // The band of commands draws itself clockwise from the top, its edges with it; the
        // inner band of tools (one ring) a moment after.
        let a_end = (-90.0 + 374.0 * sw).min(270.0);
        if !laid {
            glass_band(pm, g.a0, g.a1, -90.0, a_end);
            arc_line(pm, g.a1 - 0.4, -90.0, a_end, layer(), hair, 1.0);
            arc_line(pm, g.a0 + 0.4, -90.0, a_end, layer(), hair, 1.0);
        }
        let b_end = (-90.0 + 374.0 * sw_b).min(270.0);
        if r.kind == Kind::One && b_end > -90.0 && !laid {
            glass_band(pm, g.b0, g.b1, -90.0, b_end);
            arc_line(pm, g.b1 - 0.4, -90.0, b_end, layer(), hair, 1.0);
            arc_line(pm, g.b0 + 0.4, -90.0, b_end, layer(), hair, 1.0);
        }
        let n = r.acts.len().max(1);
        let sec = 360.0 / n as f32;
        // Small ticks between the commands, each as the sweep passes it (glass).
        if !look.halo && !laid {
            for i in 0..n {
                let a = r.act_angle(i) + sec / 2.0;
                let k = ((sw * 360.0 - (sec / 2.0 + i as f32 * sec)) / 24.0).clamp(0.0, 1.0);
                if k > 0.02 {
                    let ar = a.to_radians();
                    let pts = [(cx + ar.cos() * (g.a1 - 5.0) * sc, cy + ar.sin() * (g.a1 - 5.0) * sc), (cx + ar.cos() * (g.a1 - 2.0) * sc, cy + ar.sin() * (g.a1 - 2.0) * sc)];
                    if let Some(path) = line_path(&pts) {
                        stroke(pm, &path, layer(), (hair as f32 * k) as u8, 1.0);
                    }
                }
            }
        }
        // (kept once it has stayed the same for two frames: not every frame of an opening)
        if !laid && !glint {
            keep(pm, &mut same, 0);
        }
        // While it draws itself, a glint runs ahead along its edge.
        if r.closing.is_none() && p < SWEEP + 0.06 && !look.halo {
            let o = (std::f32::consts::PI * (p / (SWEEP + 0.06)).clamp(0.0, 1.0)).sin().powf(0.7);
            let head = -90.0 + 360.0 * sw;
            for (wd, a) in [(7.0, 0.18), (4.0, 0.3), (1.5, 1.0)] {
                arc_line(pm, g.a1 - 0.4, head - 16.0, head, if wd > 2.0 { ACCENT } else { 0xcfe2ff }, (255.0 * a * o) as u8, wd * sc.max(1.0));
            }
        }
        // Two rings: the arc of tools beside "Mark up", widening from it, with its own shadow.
        let sub = r.sub.val();
        let tool_arc = if r.kind == Kind::Two && sub > 0.001 {
            let mid = r.markup().map(|m| r.act_angle(m)).unwrap_or(-90.0);
            let full = r.tool_span() + 6.0;
            let span = 16.0 + (full - 16.0) * pop(sub).min(1.04);
            let r1 = g.b1 - 14.0 * (1.0 - ease_out(sub / 0.67));
            Some((mid - span / 2.0, mid + span / 2.0, r1))
        } else {
            None
        };
        // The options: those folding away first, then those open (each with how far it has
        // unfolded, its arc as drawn now, and whether the pointer can mean it).
        let opt_q = r.opt_q();
        let mut opt_sets: Vec<(&Opts, f32, (f32, f32, f32), bool)> = Vec::new();
        if let Some((o, q)) = r.gone_q() {
            if let Some(arc) = r.opt_arc(o, q) {
                opt_sets.push((o, q, arc, false));
            }
        }
        // (an arc that waits for another to fold out of its way is not there yet)
        if let (Some(o), Some(q)) = (&r.opts, opt_q.filter(|q| *q > 0.0 || r.opts.as_ref().map(|o| o.since.is_none()).unwrap_or(true))) {
            if let Some(arc) = r.opt_arc(o, q) {
                opt_sets.push((o, q, arc, true));
            }
        }
        // The arcs of glass to draw now, each with its shadow: the tools' arc first, then the
        // options. All their shapes are worked out at once (`glass::covers`) and then laid
        // down one arc after the other, shadow and glass in one pass (`glass::shade_lit`).
        let mut arcs: Vec<(f32, f32, f32, f32, f32)> = Vec::new();
        let arc_first = tool_arc.filter(|_| !look.halo && have < 2);
        if let Some((a0, a1, r1)) = arc_first {
            arcs.push((g.b0, r1, a0, a1, (sub / 0.3).clamp(0.0, 1.0)));
        }
        if have < 3 {
            for (o, _, (a0, a1, r1), _) in &opt_sets {
                arcs.push((r.radii_of(o.cmd.is_some()).0, *r1, *a0, *a1, 1.0));
            }
        }
        let shapes: Vec<(Vec<tiny_skia::Path>, Option<tiny_skia::Path>)> = arcs.iter().map(|(r0, r1, a0, a1, _)| arc_shapes(cx, cy, sc, *r0, *r1, *a0, *a1)).collect();
        let covers = match bdl {
            Some(_) if shapes.iter().all(|s| s.1.is_some()) => glass::covers(w, h, &shapes.iter().filter_map(|(l, p)| Some((l.as_slice(), p.as_ref()?))).collect::<Vec<_>>()),
            _ => Vec::new(),
        };
        let arc_glass = |pm: &mut PixmapMut, n: usize| {
            let ((layers, path), (_, r1, _, _, o)) = (&shapes[n], arcs[n]);
            match (path, bdl, covers.get(n)) {
                (Some(path), Some(bd), Some(cover)) => {
                    glass::shade_lit(pm, cover, (6.0 * o) as u8, bd, bx, by, thin, thin, sc, 168, Some((cy - r1 * sc, 2.0 * r1 * sc, sheen_a)));
                    stroke(pm, path, layer(), hair, 1.0);
                }
                _ => {
                    glass::shade(pm, layers, (6.0 * o) as u8);
                    if let Some(path) = path {
                        glass::fill_lit_with(pm, bdl, path, bx, by, thin, thin, sc, 168, Some((cy - r1 * sc, 2.0 * r1 * sc, sheen_a)));
                        stroke(pm, path, layer(), hair, 1.0);
                    }
                }
            }
        };
        if arc_first.is_some() {
            arc_glass(pm, 0);
            // (kept too, as the bands are: once it has stayed for two frames, and only once
            // it is all the way open; a picture of it on the way is never put back)
            if !glint && sub >= 1.0 {
                keep(pm, &mut same, 1);
            }
        }
        if have < 3 && !opt_sets.is_empty() {
            for n in arc_first.iter().count()..arcs.len() {
                arc_glass(pm, n);
            }
            // (only once nothing in them moves any more: none folding away, the open ones all
            // the way open)
            if !glint && r.gone.is_none() && r.swap_q() >= 1.0 && r.opt_q().map(|q| q >= 1.0).unwrap_or(true) {
                keep(pm, &mut same, 2);
            }
        }
        // The lit command: on glass a tile with a glow that glides from one to the next; with
        // the halo look every command has its own outline, and the lit one fills and glows.
        let tile_draw = |pm: &mut PixmapMut, path: &tiny_skia::Path, r0: f32, r1: f32, on: f32, danger: bool, gradient: bool| {
            let (hl, edge, kk) = lit_colors(danger);
            for (wd, a) in [(12.0, 5.0), (8.0, 9.0), (5.0, 14.0), (3.0, 22.0)] {
                stroke(pm, path, hl, (a * on) as u8, wd * sc);
            }
            if gradient {
                let stops = vec![tiny_skia::GradientStop::new(r0 / r1, col(hl, (0.12 * 255.0 * on * kk) as u8)), tiny_skia::GradientStop::new(1.0, col(hl, (0.42 * 255.0 * on * kk) as u8))];
                if let Some(sh) = tiny_skia::RadialGradient::new(tiny_skia::Point::from_xy(cx, cy), tiny_skia::Point::from_xy(cx, cy), r1 * sc, stops, tiny_skia::SpreadMode::Pad, id) {
                    let mut pt = tiny_skia::Paint::default();
                    pt.anti_alias = true;
                    pt.shader = sh;
                    pm.fill_path(path, &pt, tiny_skia::FillRule::Winding, id, None);
                }
            } else {
                fill(pm, path, hl, (0.3 * 255.0 * on * kk) as u8);
            }
            stroke(pm, path, edge, (0.65 * 255.0 * on) as u8, 1.0);
        };
        // (`slot`: which of the kept tiles it is, `tiles_kept`; none for the halo look's)
        let tile_lit = |pm: &mut PixmapMut, r0: f32, r1: f32, a0: f32, a1: f32, on: f32, danger: bool, gradient: bool, slot: Option<usize>| {
            if on <= 0.01 {
                return;
            }
            let Some(path) = tile_path(cx, cy, (r0 + 3.0) * sc, (r1 - 3.0) * sc, a0, a1, 3.0 * sc, 8.0 * sc) else { return };
            let Some(slot) = slot else { return tile_draw(pm, &path, r0, r1, on, danger, gradient) };
            // (all it can touch: its glow is 6 units wide on each side of its outline)
            let (b, e) = (path.bounds(), 6.0 * sc + 3.0);
            let tb = R { l: ((b.left() - e).floor() as i32).clamp(0, w), t: ((b.top() - e).floor() as i32).clamp(0, h), r: ((b.right() + e).ceil() as i32).clamp(0, w), b: ((b.bottom() + e).ceil() as i32).clamp(0, h) };
            let tkey = {
                use std::hash::{Hash, Hasher};
                let mut hs = std::collections::hash_map::DefaultHasher::new();
                ([r0, r1, a0, a1, on, cx, cy, sc].map(f32::to_bits), danger, gradient, theme(), lit_colors(danger).0).hash(&mut hs);
                hs.finish()
            };
            let under = snapshot(pm, tb);
            let mut kept = r.tiles_kept[slot].borrow_mut();
            match kept.as_ref() {
                Some((k, kb, was, pic)) if *k == tkey && *kb == tb && *was == under => {
                    let trow = (tb.w() * 4) as usize;
                    let data = pm.data_mut();
                    for (i, y) in (tb.t..tb.b).enumerate() {
                        let a = ((y * w + tb.l) * 4) as usize;
                        data[a..a + trow].copy_from_slice(&pic[i * trow..(i + 1) * trow]);
                    }
                }
                _ => {
                    tile_draw(pm, &path, r0, r1, on, danger, gradient);
                    *kept = Some((tkey, tb, under, snapshot(pm, tb)));
                }
            }
        };
        let vis = (p / 0.16).clamp(0.0, 1.0);
        // (the seconds of a red command are red as it is, and it stays lit while they are
        // picked from)
        let secs_of = r.opts.as_ref().filter(|o| o.cmd.is_some() && matches!(r.hover, Some(Slot::Opt(_)))).map(|o| o.owner);
        // (but the two ways to scroll a whole page are not: Whole page is none of the three)
        let danger = matches!(r.hover, Some(Slot::Act(i)) if red(r.acts[i])) || secs_of.map(|i| red(r.acts[i])).unwrap_or(false);
        // (the compact ring's tools, or one of a tool's options, are what is pointed at)
        let tools_lit = r.kind == Kind::Two && r.arc() == Arc::Tools && matches!(r.hover, Some(Slot::Tool(_)) | Some(Slot::Opt(_)));
        if look.halo {
            // every command's outline, drawing itself as the sweep passes
            for i in 0..n {
                let a = r.act_angle(i);
                let k = ((sw * 360.0 - i as f32 * sec) / (sec * 1.5)).clamp(0.0, 1.0);
                if k <= 0.02 {
                    continue;
                }
                // ("Mark up" while its tools are picked from, a command while its chips are:
                // by the one arc that is open, `Ring::arc`)
                let lit = r.hover == Some(Slot::Act(i)) || secs_of == Some(i) || (Some(i) == r.markup() && tools_lit);
                if let Some(path) = tile_path(cx, cy, (g.a0 + 3.0) * sc, (g.a1 - 3.0) * sc, a - sec / 2.0, a + sec / 2.0, 3.0 * sc, 7.0 * sc) {
                    stroke(pm, &path, layer(), (la(46) as f32 * k) as u8, 1.0);
                }
                if lit {
                    tile_lit(pm, g.a0, g.a1, a - sec / 2.0, a + sec / 2.0, vis, red(r.acts[i]), false, None);
                }
            }
            if r.kind == Kind::One || tool_arc.is_some() {
                let tk = if r.kind == Kind::Two { (sub / 0.4).clamp(0.0, 1.0) } else { ((sw_b * 360.0) / 360.0).clamp(0.0, 1.0) };
                for k in 0..Tool::ALL.len() {
                    let a = r.tool_angle(k);
                    let span = g.tstep * if r.kind == Kind::Two { pop(sub).min(1.0) } else { 1.0 };
                    if let Some(path) = tile_path(cx, cy, (g.b0 + 3.0) * sc, (g.b1 - 3.0) * sc, a - span / 2.0, a + span / 2.0, 3.0 * sc, 7.0 * sc) {
                        if r.kind == Kind::Two {
                            glass::fill_lit_with(pm, bdl, &path, bx, by, thin, thin, sc, 168, None);
                        }
                        stroke(pm, &path, layer(), (la(46) as f32 * tk) as u8, 1.0);
                    }
                    let lit = r.hover == Some(Slot::Tool(k)) || r.opts.as_ref().map(|o| o.parent == Some(k)).unwrap_or(false);
                    if lit {
                        tile_lit(pm, g.b0, g.b1, a - g.tstep / 2.0, a + g.tstep / 2.0, vis * tk, false, false, None);
                    }
                }
            }
        } else {
            tile_lit(pm, g.a0, g.a1, r.wedge.val() - sec / 2.0, r.wedge.val() + sec / 2.0, r.wedge_on.val() * vis, danger, true, Some(0));
            let tw_on = r.twedge_on.val() * vis * if r.kind == Kind::Two { (sub / 0.4).clamp(0.0, 1.0) } else { 1.0 };
            tile_lit(pm, g.b0, g.b1, r.twedge.val() - g.tstep / 2.0, r.twedge.val() + g.tstep / 2.0, tw_on, false, true, Some(1));
        }
        if let (Some((o, q, _, true)), Some(Slot::Opt(j))) = (opt_sets.last(), r.hover) {
            if let Some((b, a0, a1)) = o.segs.get(j) {
                if *b != Btn::Slider && *q > 0.6 {
                    let (c0, c1) = r.radii_of(o.cmd.is_some());
                    // (red under the three in red, but blue under Record's sound: it starts nothing)
                    tile_lit(pm, c0, c1, *a0, *a1, 1.0, o.cmd.map(red).unwrap_or(false) && !matches!(b, Btn::Sound(_)), !look.halo, Some(2));
                }
            }
        }
        // The light on the outer edge, where the pointer is.
        let rim_on = r.rim_on.val() * vis;
        if rim_on > 0.01 && !look.halo {
            let hl = if danger { RED } else { ACCENT };
            let at = r.rim.val();
            for s in 0..16 {
                let (a0, a1) = (at - 24.0 + s as f32 * 3.0, at - 24.0 + (s + 1) as f32 * 3.0);
                let k = 1.0 - ((s as f32 + 0.5) - 8.0).abs() / 8.0;
                arc_line(pm, g.a1 - 1.0, a0, a1, hl, (230.0 * k * rim_on) as u8, 1.5 * sc.max(1.0));
                arc_line(pm, g.a1 - 3.0, a0, a1, hl, (60.0 * k * rim_on) as u8, 4.0 * sc.max(1.0));
            }
        }
        // The icons: each pops in, sliding out from the middle, a moment after the ring has
        // passed it; the others are quieter while one is lit; with the lens look far ones are
        // smaller.
        let hot = lit_ink(false);
        let any = r.hover.is_some() && (r.kb || r.dist > DEAD_OUT || r.hover == r.fav);
        let centre_ang = self.focus_centre(r);
        let lens = |a: f32| if look.focus == 3 { 1.0 - r.focus.val() * 0.2 * (1.0 - focus_alpha(turn(centre_ang, a), 30.0, 120.0, 0.0, 1.0)) } else { 1.0 };
        let icon_r = |r0: f32, r1: f32| if look.labels { r0 + (r1 - r0 - 12.0) / 2.0 } else { (r0 + r1) / 2.0 };
        let item_l = |i: usize| ((p - 0.04 - i as f32 * 0.16 / (n as f32 - 1.0).max(1.0)) / 0.2).clamp(0.0, 1.0);
        let place = |a: f32, rad: f32, l: f32, lit: bool| {
            let ar = a.to_radians();
            let out = rad + if lit { 2.0 } else { 0.0 } - TRAVEL * (1.0 - ease_out(l)) - arrive;
            (cx + ar.cos() * out * sc, cy + ar.sin() * out * sc)
        };
        // How the far side falls off round the ring (`focus_alpha`): the plate down to `far`.
        let (hold, fall, far) = match look.focus {
            2 => (1.5 * sec, 0.45 * sec, look.far),
            3 => (30.0, 120.0, look.far + (1.0 - look.far) * 0.33),
            _ => (30.0, 120.0, look.far),
        };
        // The icons are laid over the plate after it has gone see-through, so they do not go
        // with it: the others are a little quieter while one is lit, and on the far side they
        // never show less than `GLYPH_FAR`. "Near only" is the stronger choice: there the
        // icons are drawn first and fade with the plate, as they always did.
        let over = look.focus != 2;
        let quiet = |a: f32, lit: bool| {
            if lit || !any {
                1.0
            } else if !over {
                0.58
            } else if look.focus == 0 {
                GLYPH_FAR
            } else {
                focus_alpha(turn(centre_ang, a), hold, fall, GLYPH_FAR.max(far), r.focus.val())
            }
        };
        enum Glyph {
            Act(Btn, f32, f32, f32, f32, bool),
            Tool(Icon, f32, f32, f32, u32, f32, f32),
        }
        let mut glyphs: Vec<Glyph> = Vec::new();
        let mut names: Vec<(String, f32, f32, f32)> = Vec::new();
        for (i, b) in r.acts.iter().enumerate() {
            let a = r.act_angle(i);
            let l = item_l(i);
            if l < 0.05 {
                continue;
            }
            let lit = r.hover == Some(Slot::Act(i)) || secs_of == Some(i) || (*b == MARKUP && tools_lit);
            let (x, y) = place(a, icon_r(g.a0, g.a1), l, lit);
            let s = (0.35 + 0.65 * pop(l)) * if lit { 1.2 } else { 1.0 } * lens(a) * g.sa;
            let alpha = (l * 3.2).min(1.0) * quiet(a, lit);
            glyphs.push(Glyph::Act(*b, x, y, s, alpha, lit));
            if look.labels {
                if let Some(nm) = short_name(*b) {
                    // (a name shows as much as its icon, and a command that cannot be used now
                    // is as faint in its name as in its icon: Undo with nothing to undo)
                    let off = *b == Btn::Undo && !self.can_undo();
                    names.push((nm.to_string(), a, g.a1 - NAME_IN, if off { alpha.min(GLYPH_OFF) } else { alpha }));
                }
            }
        }
        let tools_shown = r.kind == Kind::One || sub > 0.02;
        if tools_shown {
            for (k, t) in Tool::ALL.iter().enumerate() {
                let a = r.tool_angle(k);
                let l = match r.kind {
                    Kind::One => ((p - 0.09 - k as f32 * 0.02) / 0.19).clamp(0.0, 1.0),
                    Kind::Two => ((sub * SUB - 0.05 - (k as f32 - 3.0).abs() * 0.022) / 0.18).clamp(0.0, 1.0),
                };
                if l < 0.05 {
                    continue;
                }
                let lit = r.hover == Some(Slot::Tool(k)) || r.opts.as_ref().map(|o| o.parent == Some(k)).unwrap_or(false);
                let (x, y) = place(a, icon_r(g.b0, g.b1), l, lit);
                let s = (0.4 + 0.6 * pop(l)) * if lit { 1.18 } else { 1.0 } * lens(a) * g.sb;
                // (the tool in use: the blue tile of what is in use, as on the toolbar)
                if *t == self.tool && !lit && l > 0.5 {
                    if let Some(path) = tile_path(cx, cy, (g.b0 + 3.0) * sc, (g.b1 - 3.0) * sc, a - g.tstep / 2.0, a + g.tstep / 2.0, 3.0 * sc, 8.0 * sc) {
                        let (hl, edge, kk) = lit_colors(false);
                        fill(pm, &path, hl, (64.0 * kk) as u8);
                        stroke(pm, &path, edge, 90, 1.0);
                    }
                }
                let fg = if lit { hot } else if *t == self.tool { tool_ink() } else { ink() };
                let alpha = (l * 3.2).min(1.0) * quiet(a, lit);
                glyphs.push(Glyph::Tool(t.var(self.vars[t.idx()]).0, x, y, 19.0 * sc * s, fg, alpha, a));
                if look.labels && (r.kind == Kind::One || sub > 0.92) {
                    names.push((tool_name(*t).to_string(), a, g.b1 - NAME_IN, alpha));
                }
            }
        }
        // The options: the variants, the colours as dots, the size as an arc with a knob.
        // (after a `SWAP` the new choices fade in and the old ones out, both riding the arc as
        // it moves over: each lies as far along the arc as drawn now as it does along its
        // own, so none of them is ever off the glass; `ride` is the arc's middle now and how
        // much longer or shorter than their own arc it is)
        let swap_q = r.swap_q();
        let rides = |o: &Opts, arc: &(f32, f32, f32)| Some(((arc.0 + arc.1) / 2.0, (arc.1 - arc.0) / o.span.max(1.0)));
        // (from one red command to the next the chips are the same: none fades, nor travels,
        // nor pops; each rides the arc once, from where the old one lay to its own place, so
        // nothing trembles. `calm`: the old ones, where they ride, and how far it has come)
        let calm = match (r.faded.as_ref().filter(|_| swap_q < 1.0), opt_sets.last()) {
            // (how far, read off the arc as drawn: the chips keep to their glass exactly)
            (Some((old, _)), Some((o, q, arc, true))) if same_chips(old, o) => o.was.map(|(w0, w1, _)| {
                let wm = (w0 + w1) / 2.0;
                let t = if *q >= 1.0 && (o.mid - wm).abs() > 0.01 { ((arc.0 + arc.1) / 2.0 - wm) / (o.mid - wm) } else { crate::ui::anim::ease_in_out(swap_q) };
                (old, (wm, (w1 - w0) / old.span.max(1.0)), t.clamp(0.0, 1.0))
            }),
            _ => None,
        };
        #[cfg(test)]
        if let Some((_, _, arc, true)) = opt_sets.last() {
            ARC_DRAWN.with(|d| d.set((arc.0 + arc.1) / 2.0));
        }
        let mut shown: Vec<(&Opts, f32, f32, bool, f32, Option<(f32, f32)>)> = Vec::new();
        if let (Some((old, _)), Some((_, q, arc, true)), None) = (r.faded.as_ref().filter(|_| swap_q < 1.0), opt_sets.last(), calm) {
            shown.push((old, *q, arc.2, false, 1.0 - swap_q, rides(old, arc)));
        }
        for (o, q, arc, live) in &opt_sets {
            let own = *live && o.was.is_some();
            shown.push((*o, *q, arc.2, *live, if own && calm.is_none() { swap_q } else { 1.0 }, if own { rides(o, arc) } else { None }));
        }
        for (o, q, r1, live, part, ride) in &shown {
            let (c0, c1) = r.radii_of(o.cmd.is_some());
            let rm = (c0 + c1) / 2.0;
            // (with graduated sizes: a tool's options on the compact ring are the smallest
            // step, its seconds a step under the commands)
            let os = if o.cmd.is_some() { g.sd } else { g.so };
            for (j, seg) in o.segs.iter().enumerate() {
                let (b, a0, a1) = (&seg.0, &seg.1, &seg.2);
                let l = r.opt_part(j, *q, *r1) * part;
                if l < 0.05 {
                    continue;
                }
                let along = |a: f32| ride.map(|(mid, k)| mid + (a - o.mid) * k).unwrap_or(a);
                let (mut a0, mut a1) = (along(*a0), along(*a1));
                // (calm: each goes from where its old one lay to its own place, as the arc does)
                if let Some((was, (wm, kw), t)) = calm.filter(|_| *live) {
                    if let Some((_, b0, b1)) = was.segs.get(j) {
                        let from = |b: f32| wm + (b - was.mid) * kw;
                        a0 = from(*b0) + (seg.1 - from(*b0)) * t;
                        a1 = from(*b1) + (seg.2 - from(*b1)) * t;
                    }
                }
                let (a0, a1) = (&a0, &a1);
                let lit = *live && r.hover == Some(Slot::Opt(j));
                let (x, y) = place((a0 + a1) / 2.0, rm, l, false);
                let s = (0.4 + 0.6 * pop(l)) * os;
                match b {
                    Btn::Now | Btn::Secs(_) | Btn::Auto | Btn::ByHand => {
                        // A chip: the command's own icon over "now" (a camera under Delay
                        // capture), or the stopwatch over its seconds, in red as the three
                        // are. Under Whole page: each way's icon over its word, in the
                        // ring's own ink.
                        // ("Now" and Auto: the command's own icon alone; the middle names it)
                        let (icon, word, size) = chip_face(*b, o.cmd);
                        let red = matches!(b, Btn::Now | Btn::Secs(_));
                        let al = (l * 3.2).min(1.0);
                        let rgb = if lit { lit_ink(red) } else if red { VIDEO } else { ink() };
                        if *b == Btn::Now {
                            // "Now" is one mark under all three in red, the same wherever
                            // round the ring it lies: a solid red dot, a little bolder than a
                            // recording's. Pointed at, a soft glow breathes round it about
                            // once a second (not with less motion asked for: `pulse`).
                            let rad = NOW_DOT * sc * s * if lit { 1.12 } else { 1.0 };
                            if let Some((_, at)) = r.pulse.filter(|p| lit && p.0 == j) {
                                beat_glow(pm, x, y, rad, rad, true, at, sc, al);
                            }
                            fill_circle(pm, x, y, rad, RED, (255.0 * al) as u8);
                            #[cfg(test)]
                            CHIPS_DRAWN.with(|d| d.borrow_mut().push((*b, x, y, rad, al, *live)));
                            continue;
                        }
                        if word.is_empty() {
                            icon_alpha(pm, icon, x, y, size * sc * s * if lit { 1.12 } else { 1.0 }, rgb, al, -90.0);
                            continue;
                        }
                        // (the words and the icon keep a least size of their own: `CHIP_LEAST`)
                        let ts = (sc * os).max(CHIP_LEAST * self.scale);
                        let (tw, th) = text::measure(&word, Font::Small, ts);
                        let isz = size * ts * (s / os) * if lit { 1.12 } else { 1.0 };
                        let top = y - (size * ts + 1.0 * sc + th as f32) / 2.0;
                        // (the word lies on whole pixels, and its icon goes with it: moving
                        // round the ring, the two never wobble apart)
                        let (wx, wy) = (x - tw as f32 / 2.0, top + size * ts + 1.0 * sc);
                        let (dx, dy) = (wx.round() - wx, wy.round() - wy);
                        // (pointed at, the seconds' glow breathes round it as "now"'s does, round
                        // where it truly is)
                        if let Some((_, at)) = r.pulse.filter(|p| red && lit && p.0 == j) {
                            beat_glow(pm, x, y, (size * ts).max(tw as f32) / 2.0 + sc, (y - top) + sc, false, at, sc, al);
                        }
                        icon_alpha(pm, icon, x + dx, top + size * ts / 2.0 + dy, isz, rgb, al, -90.0);
                        #[cfg(test)]
                        CHIPS_DRAWN.with(|d| d.borrow_mut().push((*b, x, y, isz, al, *live)));
                        #[cfg(test)]
                        WORDS_DRAWN.with(|d| d.borrow_mut().push((*b, x + dx, top + size * ts / 2.0 + dy, wx.round(), wy.round())));
                        if al > 0.3 {
                            // (lit, the word is in the ink of its tile, red under the three in red)
                            text::draw(pm.data_mut(), w, h, wx.round() as i32, wy.round() as i32, &word, Font::Small, if lit { lit_ink(red) } else { ink() }, (al * 255.0) as u8, ts);
                        }
                    }
                    Btn::Back(k) => {
                        // A ground: a small sample of it; the one in use on the blue tile of
                        // what is in use.
                        if self.backdrop.map(|c| c.kind) == Some(*k) && !lit {
                            if let Some(path) = tile_path(cx, cy, (c0 + 3.0) * sc, (c1 - 3.0) * sc, *a0, *a1, 3.0 * sc, 8.0 * sc) {
                                let (hl, edge, kk) = lit_colors(false);
                                fill(pm, &path, hl, (64.0 * kk) as u8);
                                stroke(pm, &path, edge, 90, 1.0);
                            }
                        }
                        backdrop::swatch(pm, x, y, 14.0 * sc * s * if lit { 1.15 } else { 1.0 }, *k, (l * 3.2).min(1.0));
                    }
                    Btn::Sound(i) => {
                        // The sound of the recording: on, on the blue tile of what is in use (as a
                        // backdrop's ground); off, struck through and quieter.
                        let on = sound_on(*i);
                        if on && !lit {
                            if let Some(path) = tile_path(cx, cy, (c0 + 3.0) * sc, (c1 - 3.0) * sc, *a0, *a1, 3.0 * sc, 8.0 * sc) {
                                let (hl, edge, kk) = lit_colors(false);
                                fill(pm, &path, hl, (64.0 * kk) as u8);
                                stroke(pm, &path, edge, 90, 1.0);
                            }
                        }
                        let (icon, _, size) = chip_face(*b, o.cmd);
                        let al = (l * 3.2).min(1.0);
                        let rgb = if lit { lit_ink(false) } else if on { ink() } else { muted() };
                        icon_alpha(pm, icon, x, y, size * sc * s * if lit { 1.12 } else { 1.0 }, rgb, al, -90.0);
                    }
                    Btn::BackPad => {
                        // The margin: its sign over the word of the one in use.
                        let (icon, _, size) = chip_face(*b, o.cmd);
                        let word = self.back_pad_word().to_string();
                        let al = (l * 3.2).min(1.0);
                        let rgb = if lit { lit_ink(false) } else { ink() };
                        let ts = (sc * os).max(CHIP_LEAST * self.scale);
                        let (tw, th) = text::measure(&word, Font::Small, ts);
                        let isz = size * ts * (s / os) * if lit { 1.12 } else { 1.0 };
                        let top = y - (size * ts + 1.0 * sc + th as f32) / 2.0;
                        icon_alpha(pm, icon, x, top + size * ts / 2.0, isz, rgb, al, -90.0);
                        if al > 0.3 {
                            text::draw(pm.data_mut(), w, h, (x - tw as f32 / 2.0).round() as i32, (top + size * ts + 1.0 * sc).round() as i32, &word, Font::Small, rgb, (al * 255.0) as u8, ts);
                        }
                    }
                    Btn::Var(v) => {
                        let cur = self.vars[o.tool.idx()] == *v;
                        // (the variant in use: the blue tile of what is in use, as on the toolbar)
                        if cur && !lit {
                            if let Some(path) = tile_path(cx, cy, (c0 + 3.0) * sc, (c1 - 3.0) * sc, *a0, *a1, 3.0 * sc, 8.0 * sc) {
                                let (hl, edge, kk) = lit_colors(false);
                                fill(pm, &path, hl, (64.0 * kk) as u8);
                                stroke(pm, &path, edge, 90, 1.0);
                            }
                        }
                        icon_alpha(pm, o.tool.var(*v).0, x, y, 18.0 * sc * s * if lit { 1.15 } else { 1.0 }, if lit { hot } else if cur { tool_ink() } else { ink() }, (l * 3.2).min(1.0), (a0 + a1) / 2.0);
                    }
                    Btn::Color(i) => {
                        let c = COLORS[*i];
                        let rad = 6.5 * sc * s * if lit { 1.25 } else { 1.0 };
                        fill_circle(pm, x, y, rad, c, 255);
                        stroke_circle(pm, x, y, rad, 1.0, layer(), la(70));
                        if c == self.color && l > 0.9 {
                            chosen_ring(pm, x, y, rad, sc, lit);
                        }
                    }
                    Btn::Palette => {
                        // (its palette is open: the blue tile of what is in use)
                        if self.palette && !lit {
                            if let Some(path) = tile_path(cx, cy, (c0 + 3.0) * sc, (c1 - 3.0) * sc, *a0, *a1, 3.0 * sc, 8.0 * sc) {
                                let (hl, edge, kk) = lit_colors(false);
                                fill(pm, &path, hl, (64.0 * kk) as u8);
                                stroke(pm, &path, edge, 90, 1.0);
                            }
                        }
                        // (a dot of every hue, the size of the colour dots beside it; with a
                        // colour in use that is none of theirs, that colour in its middle and
                        // the outline of what is chosen round it)
                        let rad = 6.5 * sc * s * if lit { 1.25 } else { 1.0 };
                        if COLORS.contains(&self.color) {
                            draw_spectrum_dot(pm, x, y, rad);
                        } else {
                            draw_spectrum_dot_of(pm, x, y, rad, self.color, 2.0 * sc * s);
                            if l > 0.9 {
                                chosen_ring(pm, x, y, rad, sc, lit);
                            }
                        }
                    }
                    Btn::Slider => {
                        let pad = (10.0 / rm).to_degrees();
                        let (s0, s1) = (a0 + pad, a1 - pad);
                        let f = (self.width - 1.0) / (SIZE_MAX - 1.0);
                        let at = s0 + (s1 - s0) * f;
                        arc_line(pm, rm, s0, s1, layer(), la(46), 4.0 * sc);
                        arc_line(pm, rm, s0, at.max(s0 + 0.5), ACCENT, 255, 4.0 * sc);
                        let ar = at.to_radians();
                        let (kx, ky) = (cx + ar.cos() * rm * sc, cy + ar.sin() * rm * sc);
                        let kr = (5.5 + 3.0 * f) * sc * if lit || r.sliding { 1.15 } else { 1.0 };
                        fill_circle(pm, kx, ky, kr + 1.0, 0x000000, 70);
                        fill_circle(pm, kx, ky, kr, 0xffffff, 255);
                    }
                    _ => {}
                }
            }
        }
        // The icons, and the names: small capitals just inside the outer edge of each command,
        // the whole word turned to lie along the edge (reading clockwise over the top and down
        // the right, the other way along the bottom, so it is never upside down). A name shows
        // as much as its icon.
        let names = if p < 0.2 { Vec::new() } else { names };
        let draw_glyphs = |pm: &mut PixmapMut, labels: &mut Vec<(String, i32, i32, Font, u32)>| {
            for gl in &glyphs {
                match *gl {
                    Glyph::Act(b, x, y, s, alpha, lit) => self.ring_icon(pm, labels, b, x, y, s, alpha, lit, hot),
                    Glyph::Tool(icon, x, y, size, fg, alpha, a) => icon_alpha(pm, icon, x, y, size, fg, alpha, a),
                }
            }
            for (nm, a, rad, alpha) in &names {
                let Some(word) = r.word(&nm.to_uppercase(), NAME_PX * sc) else { continue };
                arc_word(pm, &word, cx, cy, rad * sc, *a, *alpha);
            }
        };
        if !over {
            draw_glyphs(pm, labels);
        }
        // The far side goes see-through: the band away from the pointer is mixed back towards
        // what was under it, smoothly round the ring.
        let focus = if r.closing.is_some() { 0.0 } else { r.focus.val() };
        let hub_r = g.hub * sc;
        if focus > 0.004 {
            let mut lut = [0u16; 360];
            for (k, v) in lut.iter_mut().enumerate() {
                let a = focus_alpha(turn(centre_ang, k as f32 - 180.0), hold, fall, far, focus);
                *v = (a.clamp(0.0, 1.0) * 256.0) as u16;
            }
            let g256 = 256u32;
            let _ = row;
            // (nothing is drawn further out than `ink`: the pixels beyond it are as they were,
            // and are not looked at)
            let ink = (r.reach() + 24.0).max(g.a1 + 46.0) * sc + 3.0;
            rows_par(pm.data_mut(), w, box_, old, |y, line, was| {
                let fy = y as f32 + 0.5 - cy;
                if fy.abs() > ink {
                    return;
                }
                let half = (ink * ink - fy * fy).max(0.0).sqrt();
                let x0 = ((cx - half).floor() as i32 - box_.l).clamp(0, box_.w()) as usize;
                let x1 = ((cx + half).ceil() as i32 + 1 - box_.l).clamp(0, box_.w()) as usize;
                // (eight pixels at a time are passed over where they are as they were: most of
                // them are, and one comparison of the eight is quicker than eight)
                for (bk, (dd, ss)) in line[x0 * 4..x1 * 4].chunks_mut(32).zip(was[x0 * 4..x1 * 4].chunks(32)).enumerate() {
                    if dd == ss {
                        continue;
                    }
                    for (x, (d, s)) in dd.chunks_exact_mut(4).zip(ss.chunks_exact(4)).enumerate() {
                        let x = x + x0 + bk * 8;
                        if *d == *s {
                            continue;
                        }
                        let fx = (box_.l + x as i32) as f32 + 0.5 - cx;
                        let k = if fx * fx + fy * fy <= hub_r * hub_r { g256 } else { lut[((fast_angle(fy, fx) + 180.0) as usize).min(359)] as u32 };
                        if k >= 256 {
                            continue;
                        }
                        for c in 0..4 {
                            d[c] = ((d[c] as u32 * k + s[c] as u32 * (256 - k)) >> 8) as u8;
                        }
                    }
                }
            });
        }
        if over {
            draw_glyphs(pm, labels);
        }
        // The hub: a disc of glass that pops in, with what is lit written in it (a new word
        // slides up into place).
        let k = 0.55 + 0.45 * pop(p / 0.24);
        let hr = hub_r * k;
        // (the same glass over the same pixels is put back as it was drawn: the hub is a disc
        // of glass the size of a toolbar's panel, and was drawn anew for every frame)
        let hub_box = {
            let e = (hr + 3.0).ceil() as i32;
            R { l: (cx as i32 - e).clamp(0, w), t: (cy as i32 - e).clamp(0, h), r: (cx as i32 + e + 1).clamp(0, w), b: (cy as i32 + e + 1).clamp(0, h) }
        };
        let hub_key = {
            use std::hash::{Hash, Hasher};
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            (key, bd.as_ref().map(|b| std::rc::Rc::as_ptr(b) as usize), cx.to_bits(), cy.to_bits(), hr.to_bits(), sc.to_bits(), bx.to_bits(), by.to_bits(), theme(), glass_rgb(), layer(), hair).hash(&mut hs);
            hs.finish()
        };
        let under_hub = snapshot(pm, hub_box);
        let hub_back = match r.hub_kept.borrow().as_ref() {
            Some((k, b, under, pic)) if *k == hub_key && *b == hub_box && *under == under_hub => Some(pic.clone()),
            _ => None,
        };
        match hub_back {
            Some(pic) => {
                let hrow = (hub_box.w() * 4) as usize;
                let data = pm.data_mut();
                for (i, y) in (hub_box.t..hub_box.b).enumerate() {
                    let a = ((y * w + hub_box.l) * 4) as usize;
                    data[a..a + hrow].copy_from_slice(&pic[i * hrow..(i + 1) * hrow]);
                }
            }
            None => {
                let mut pb = tiny_skia::PathBuilder::new();
                pb.push_circle(cx, cy, hr);
                if let Some(path) = pb.finish() {
                    glass::fill_lit_with(pm, bdl, &path, bx, by, thin, thin, sc, 175, Some((cy - hr, 2.0 * hr, sheen_a)));
                }
                stroke_circle(pm, cx, cy, hr, 1.0, layer(), hair);
                *r.hub_kept.borrow_mut() = Some((hub_key, hub_box, under_hub, snapshot(pm, hub_box)));
            }
        }
        // (the words show once it has opened a little, and fade with it as it closes)
        let words_a = (((p - 0.11) / 0.1).clamp(0.0, 1.0) * if r.closing.is_some() && !reduced { (p / OPEN).clamp(0.0, 1.0) } else { 1.0 }).clamp(0.0, 1.0);
        if words_a >= 0.02 {
            self.draw_hub_words(pm, r, words_a, hub_r);
        }
        // All of it dissolves in or out together (with less motion asked for, and the ring that
        // came back after a mark): mixed back towards what was there, the hub and the icons too.
        if global < 0.996 {
            mix_back(pm, old, box_, |_, _| global);
        }
    }

    /// What the hub says, written in its middle; `words_a` of it shows.
    fn draw_hub_words(&self, pm: &mut PixmapMut, r: &Ring, words_a: f32, hub_r: f32) {
        let sc = self.ui();
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        let (cx, cy) = (r.cx as f32, r.cy as f32);
        let reduced = crate::ui::anim::reduced();
        let _ = hub_r;
        let (name, sub_line) = self.hub_words(r);
        let swap = {
            let mut said = r.said.borrow_mut();
            if said.0 != name {
                *said = (name.clone(), (!reduced && self.animate).then(crate::ui::anim::now));
            }
            said.1.map(|s| ease_out(crate::ui::anim::since(s).as_secs_f32() / 0.17)).unwrap_or(1.0)
        };
        let lift = ((1.0 - swap) * 4.0 * sc).round() as i32;
        // (kept inside the middle: `hub_fit`)
        let room = (hub_room(r.kind) * sc) as i32;
        let (name, font, sub_line) = hub_fit(&name, &sub_line, room, sc);
        let (nw, nh) = text::measure(&name, font, sc);
        let (sw_, sh) = text::measure(&sub_line, Font::Small, sc);
        let total = nh + if sub_line.is_empty() { 0 } else { sh + self.ux(1.0) };
        let top = (cy - total as f32 / 2.0).round() as i32 + lift;
        let lit_red = matches!(r.hover, Some(Slot::Act(i)) if r.acts[i] == Btn::Close);
        let idle = r.hover.is_none();
        let alpha = (words_a * 255.0) as u8;
        text::draw(pm.data_mut(), w, h, (cx - nw as f32 / 2.0).round() as i32, top, &name, font, if lit_red { RED } else if idle { muted() } else { ink() }, alpha, sc);
        if !sub_line.is_empty() {
            text::draw(pm.data_mut(), w, h, (cx - sw_ as f32 / 2.0).round() as i32, top + nh + self.ux(1.0), &sub_line, Font::Small, faint(), alpha, sc);
        }
    }

    /// Where the far side is measured from: the pointer, or what the keyboard has lit.
    fn focus_centre(&self, r: &Ring) -> f32 {
        let near = r.look.focus == 2;
        match (r.kb || near || (r.hover.is_some() && r.hover == r.fav && r.dist <= DEAD_OUT), r.hover) {
            (true, Some(Slot::Act(i))) => if near { r.wedge.val() } else { r.act_angle(i) },
            (true, Some(Slot::Tool(k))) => r.tool_angle(k),
            (true, Some(Slot::Opt(j))) => r.opts.as_ref().and_then(|o| o.segs.get(j)).map(|s| (s.1 + s.2) / 2.0).unwrap_or(r.ang),
            _ => r.ang,
        }
    }

    /// One command's icon on the ring, `s` times its size, `alpha` of it showing.
    fn ring_icon(&self, pm: &mut PixmapMut, labels: &mut Vec<(String, i32, i32, Font, u32)>, b: Btn, x: f32, y: f32, s: f32, alpha: f32, lit: bool, hot: u32) {
        let sc = self.ui();
        let icon = match b {
            MARKUP => Some(Icon::Pen),
            Btn::Copy => Some(Icon::Copy),
            Btn::Save => Some(Icon::Save),
            Btn::Pin => Some(Icon::Pin),
            Btn::Pdf => Some(Icon::Pdf),
            Btn::Print => Some(Icon::Print),
            Btn::Ocr => Some(Icon::Ocr),
            Btn::Scroll => Some(Icon::Scroll),
            Btn::Close => Some(Icon::Close),
            Btn::Undo => Some(Icon::Undo),
            Btn::Private => Some(if self.private_hidden() { Icon::Eye } else { Icon::Private }),
            Btn::Record => Some(Icon::Video),
            Btn::Delay => Some(Icon::Stopwatch),
            Btn::Backdrop => Some(Icon::Backdrop),
            _ => None,
        };
        let fg = match b {
            Btn::Close if lit => lit_ink(true),
            Btn::Close => muted(),
            Btn::Record | Btn::Gif | Btn::Delay if lit => lit_ink(true),
            Btn::Record | Btn::Delay => VIDEO,
            // (what cannot be used: the ink at `GLYPH_OFF`, lit or not, near or far)
            Btn::Undo if !self.can_undo() => ink(),
            _ if lit => hot,
            // (a backdrop is on: in the ink of what is in use)
            Btn::Backdrop if self.backdrop.is_some() => tool_ink(),
            _ => ink(),
        };
        let alpha = if b == Btn::Undo && !self.can_undo() { alpha.min(GLYPH_OFF) } else { alpha };
        match icon {
            // (the commands have no icon with a direction to turn)
            Some(i) => icon_alpha(pm, i, x, y, 20.0 * sc * s, fg, alpha, -90.0),
            None => {
                let half = (18.0 * sc * s).round() as i32;
                let br = R { l: x.round() as i32 - half, t: y.round() as i32 - half, r: x.round() as i32 + half, b: y.round() as i32 + half };
                let _ = &labels;
                // (its words, GIF, are written into the picture with it, so they fade with it)
                ghost(pm, R { l: br.l - 4, t: br.t - 4, r: br.r + 4, b: br.b + 4 }, alpha, |pm| {
                    self.draw_item(pm, b, br, s.min(1.2), false, None, lit);
                });
            }
        }
    }
}

/// The fixed key of a command, as Settings > Shortcuts lists them.
pub fn shortcut(b: Btn) -> Option<&'static str> {
    Some(match b {
        Btn::Copy => "Ctrl+C",
        Btn::Save => "Ctrl+S",
        Btn::Print if PRINTS => "Ctrl+P",
        Btn::Pdf => if PRINTS { "Ctrl+Shift+P" } else { "Ctrl+P" },
        Btn::Private => "Ctrl+H",
        Btn::Ocr => "Ctrl+T",
        Btn::Pin => "Ctrl+F",
        Btn::Scroll => "Ctrl+L",
        Btn::Delay if DELAYS => "Ctrl+D",
        Btn::Backdrop if BACKDROPS => "Ctrl+B",
        Btn::Record => "Ctrl+R",
        Btn::Gif => "Ctrl+G",
        Btn::Undo => "Ctrl+Z",
        Btn::Close => "Esc",
        _ => return None,
    })
}

/// How far a choice's icon and word (`pts`, its corners in units from its middle, laid
/// upright) reach when its middle lies `rm` units out at `ang` degrees round the ring: in or
/// out from that radius, and to either side of that angle (degrees).
fn chip_reach(pts: &[(f32, f32)], ang: f32, rm: f32) -> (f32, f32) {
    let a = ang.to_radians();
    let (cx, cy) = (a.cos() * rm, a.sin() * rm);
    let (mut across, mut along) = (0.0f32, 0.0f32);
    for (x, y) in pts {
        let (px, py) = (cx + x, cy + y);
        across = across.max((px.hypot(py) - rm).abs());
        along = along.max(turn(ang, py.atan2(px).to_degrees()).abs());
    }
    (across, along)
}

/// The part of the box `r` where `pic` and `old` (two pictures of it, row after row) differ:
/// the rows and the columns of the first and the last pixel that do. Empty where none does.
fn changed_part(pic: &mut [u8], old: &[u8], r: R) -> R {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let (w, h) = (r.w().max(0) as usize, r.h().max(0) as usize);
    let row = w * 4;
    if pic.len() != row * h || old.len() != row * h || row == 0 {
        return R { l: r.l, t: r.t, r: r.l, b: r.t };
    }
    // (row by row on all cores; `pic` is only read)
    let (l, t, rr, b) = (AtomicUsize::new(w), AtomicUsize::new(h), AtomicUsize::new(0), AtomicUsize::new(0));
    glass::rows_par(pic, w as i32, [0, 0, w as i32, h as i32], |y, p| {
        let o = &old[y * row..(y + 1) * row];
        if p == o {
            return;
        }
        let first = p.chunks_exact(4).zip(o.chunks_exact(4)).position(|(a, b)| a != b).unwrap_or(0);
        let last = w - 1 - p.chunks_exact(4).rev().zip(o.chunks_exact(4).rev()).position(|(a, b)| a != b).unwrap_or(0);
        l.fetch_min(first, Relaxed);
        rr.fetch_max(last + 1, Relaxed);
        t.fetch_min(y, Relaxed);
        b.fetch_max(y + 1, Relaxed);
    });
    let (l, t, rr, b) = (l.into_inner(), t.into_inner(), rr.into_inner(), b.into_inner());
    if rr <= l {
        return R { l: r.l, t: r.t, r: r.l, b: r.t };
    }
    R { l: r.l + l as i32, t: r.t + t as i32, r: r.l + rr as i32, b: r.t + b as i32 }
}

/// A copy of the pixels in `r` (kept on the picture), to mix back towards later.
pub fn snapshot(pm: &mut PixmapMut, r: R) -> Vec<u8> {
    let w = pm.width() as i32;
    let row = (r.w().max(0) * 4) as usize;
    let n = row * r.h().max(0) as usize;
    // (a large one row by row on all cores: the ring's box at 200 % is millions of pixels)
    if n >= 600_000 {
        let mut old = vec![0u8; n];
        let data = pm.data_mut();
        glass::rows_par(&mut old, r.w(), [0, 0, r.w(), r.h()], |i, line| {
            let a = (((r.t + i as i32) * w + r.l) * 4) as usize;
            line.copy_from_slice(&data[a..a + row]);
        });
        return old;
    }
    let mut old = Vec::with_capacity(n);
    for y in r.t..r.b {
        let a = ((y * w + r.l) * 4) as usize;
        old.extend_from_slice(&pm.data_mut()[a..a + row]);
    }
    old
}

/// Mixes each pixel of `r` back towards `old` (its `snapshot`): `f(x, y)` says how much of the
/// new one stays (1: all of it).
pub fn mix_back(pm: &mut PixmapMut, old: &[u8], r: R, f: impl Fn(f32, f32) -> f32 + Sync) {
    let w = pm.width() as i32;
    rows_par(pm.data_mut(), w, r, old, |y, line, was| {
        for (x, (d, s)) in line.chunks_exact_mut(4).zip(was.chunks_exact(4)).enumerate() {
            if *d == *s {
                continue;
            }
            let k = (f((r.l + x as i32) as f32 + 0.5, y as f32 + 0.5).clamp(0.0, 1.0) * 256.0) as u32;
            if k >= 256 {
                continue;
            }
            for c in 0..4 {
                d[c] = ((d[c] as u32 * k + s[c] as u32 * (256 - k)) >> 8) as u8;
            }
        }
    });
}

/// `glass::rows_par` with the same row of `old` (its `snapshot`) beside each: `f(y, row, old_row)`.
fn rows_par(data: &mut [u8], w: i32, r: R, old: &[u8], f: impl Fn(i32, &mut [u8], &[u8]) + Sync) {
    let row = (r.w().max(0) * 4) as usize;
    glass::rows_par(data, w, [r.l, r.t, r.r, r.b], |i, line| f(r.t + i as i32, line, &old[i * row..(i + 1) * row]));
}

/// Lays the word picture along the circle of radius `rr` round (cx, cy), centred at `a`
/// degrees, `alpha` of it showing: each letter follows the curve. Over the top (and down the sides) it reads
/// clockwise with its letters' tops outwards; along the bottom it reads the other way with its
/// tops inwards, so it is never upside down.
fn arc_word(pm: &mut PixmapMut, word: &tiny_skia::Pixmap, cx: f32, cy: f32, rr: f32, a: f32, alpha: f32) {
    let (ww, wh) = (word.width() as f32, word.height() as f32);
    if rr <= wh {
        return;
    }
    let half = (ww / 2.0 / rr).to_degrees();
    let bottom = a.to_radians().sin() > 0.05;
    let (r_in, r_out) = (rr - wh / 2.0 - 1.0, rr + wh / 2.0 + 1.0);
    // (the box the curved word lies in)
    let (mut l, mut t, mut rt, mut bt) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for k in 0..=12 {
        let ang = (a - half - 1.0 + (2.0 * half + 2.0) * k as f32 / 12.0).to_radians();
        for rad in [r_in, r_out] {
            let (x, y) = (cx + ang.cos() * rad, cy + ang.sin() * rad);
            (l, t, rt, bt) = (l.min(x), t.min(y), rt.max(x), bt.max(y));
        }
    }
    let (fw, fh) = (pm.width() as i32, pm.height() as i32);
    let (x0, y0, x1, y1) = ((l.floor() as i32).max(0), (t.floor() as i32).max(0), (rt.ceil() as i32 + 1).min(fw), (bt.ceil() as i32 + 1).min(fh));
    let (sw, sh) = (word.width() as i32, word.height() as i32);
    let src = word.data();
    let at = |x: i32, y: i32| -> [f32; 4] {
        if x < 0 || y < 0 || x >= sw || y >= sh {
            return [0.0; 4];
        }
        let i = ((y * sw + x) * 4) as usize;
        [src[i] as f32, src[i + 1] as f32, src[i + 2] as f32, src[i + 3] as f32]
    };
    let data = pm.data_mut();
    for y in y0..y1 {
        for x in x0..x1 {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let d = dx.hypot(dy);
            if d < r_in || d > r_out {
                continue;
            }
            let th = turn(a, fast_angle(dy, dx));
            if th.abs() > half + 0.5 {
                continue;
            }
            // where in the word this pixel falls: along it by the arc, across it by the radius
            let u = if bottom { (half - th).to_radians() * rr } else { (th + half).to_radians() * rr };
            let v = if bottom { d - (rr - wh / 2.0) } else { (rr + wh / 2.0) - d };
            let (fu, fv) = (u - 0.5, v - 0.5);
            let (iu, iv) = (fu.floor() as i32, fv.floor() as i32);
            let (ku, kv) = (fu - iu as f32, fv - iv as f32);
            let (p00, p10, p01, p11) = (at(iu, iv), at(iu + 1, iv), at(iu, iv + 1), at(iu + 1, iv + 1));
            let s: Vec<f32> = (0..4).map(|c| ((p00[c] * (1.0 - ku) + p10[c] * ku) * (1.0 - kv) + (p01[c] * (1.0 - ku) + p11[c] * ku) * kv) * alpha).collect();
            if s[3] < 0.5 {
                continue;
            }
            let i = ((y * fw + x) * 4) as usize;
            let k = 1.0 - s[3] / 255.0;
            for c in 0..4 {
                data[i + c] = (s[c] + data[i + c] as f32 * k).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// A word in `rgb` on nothing, to be laid anywhere and turned (the names on the ring).
fn word_pixmap(s: &str, px: f32, rgb: u32) -> Option<tiny_skia::Pixmap> {
    let (tw, th) = text::measure_px(s, px);
    let (w, h) = (tw + 4, th + 4);
    // (drawn white on black: how bright a pixel is, is how much of the letter covers it)
    let mut buf: Vec<u8> = [0u8, 0, 0, 255].repeat((w * h) as usize);
    text::draw_px(&mut buf, w, h, 2, 2, s, px, 0xffffff);
    let (r, g, b) = ((rgb >> 16) & 255, (rgb >> 8) & 255, rgb & 255);
    let mut out = Vec::with_capacity(buf.len());
    for q in buf.chunks_exact(4) {
        let cov = q[0].max(q[1]).max(q[2]) as u32;
        // (premultiplied: the colour scaled by how much shows)
        // (in the frame's order, blue first, as `draw::col` gives colours)
        out.extend_from_slice(&[(b * cov / 255) as u8, (g * cov / 255) as u8, (r * cov / 255) as u8, cov as u8]);
    }
    tiny_skia::Pixmap::from_vec(out, tiny_skia::IntSize::from_wh(w as u32, h as u32)?)
}

/// How far an icon at `ang` degrees round the ring (-90 is the top) is turned: an icon with a
/// direction (the arrow, the two-way arrow, the line) lies along the ring, pointing as a
/// clock's hands go (straight, it looked askew on the curve); the others stand upright.
/// Worked out from where the icon is now, wherever use has moved it.
pub fn icon_turn(icon: Icon, ang: f32) -> f32 {
    match icon {
        // (drawn pointing up and right, at -45 degrees; turned to lie along the ring and point
        // the way a clock's hands go: right at the top, down on the right, left at the bottom,
        // up on the left)
        Icon::Arrow | Icon::Double | Icon::Line => (ang + 135.0 + 180.0).rem_euclid(360.0) - 180.0,
        _ => 0.0,
    }
}

/// An icon with only `alpha` of it showing, at `ang` degrees round the ring (see `icon_turn`).
fn icon_alpha(pm: &mut PixmapMut, icon: Icon, x: f32, y: f32, size: f32, rgb: u32, alpha: f32, ang: f32) {
    let deg = icon_turn(icon, ang);
    if alpha >= 0.99 {
        draw_icon_turned(pm, icon, x, y, size, rgb, deg);
        return;
    }
    let m = (size * 0.8).ceil() as i32 + 2;
    let r = R { l: x as i32 - m, t: y as i32 - m, r: x as i32 + m, b: y as i32 + m };
    ghost(pm, r, alpha, |pm| draw_icon_turned(pm, icon, x, y, size, rgb, deg));
}

/// The names on the ring ("Labels on the ring"): how high their letters are, and how far
/// inside the band's outer edge the middle of a name lies, which leaves its capitals 2 units
/// clear of the rim. (They were 8 units high, too small to read at 100 %.)
const NAME_PX: f32 = 10.0;
const NAME_IN: f32 = 6.5;

/// A tool's name on the ring. The text tool is "Type": "Text" was also what "Copy text" was
/// called there, two different things under one word.
fn tool_name(t: Tool) -> &'static str {
    match t {
        Tool::Arrow => "Arrow",
        Tool::Shape => names::SHAPES,
        Tool::Pen => "Pen",
        Tool::Text => "Type",
        Tool::Step => names::STEP,
        Tool::Hide => "Blur",
        Tool::Focus => "Spot",
        Tool::None => "",
    }
}

/// Every name the ring can wear, for the test that they are all different.
#[cfg(test)]
pub fn ring_names() -> Vec<&'static str> {
    let acts = [Btn::Copy, Btn::Save, Btn::Pin, Btn::Pdf, Btn::Print, Btn::Backdrop, MARKUP, Btn::Undo, Btn::Ocr, Btn::Private, Btn::Scroll, Btn::Delay, Btn::Record, Btn::Gif, Btn::Close];
    acts.into_iter().filter_map(short_name).chain(Tool::ALL.into_iter().map(tool_name)).collect()
}

/// A command's name on the ring (with "Labels on the ring").
fn short_name(b: Btn) -> Option<&'static str> {
    Some(match b {
        Btn::Copy => "Copy",
        Btn::Save => "Save",
        Btn::Pin => "Pin",
        Btn::Pdf => "PDF",
        Btn::Print => "Print",
        MARKUP => "Mark up",
        Btn::Undo => "Undo",
        Btn::Ocr => "OCR",
        Btn::Private => "Hide",
        Btn::Scroll => "Page",
        Btn::Delay => "Delay",
        Btn::Backdrop => "Backdrop",
        Btn::Record => "Video",
        Btn::Gif => "GIF",
        Btn::Close => "Close",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A command has one name wherever it is named: the toolbar's tip begins with it, the ring's
    /// middle, the list under "More" and the menu, the keys listed in Settings, the tray panel
    /// (and with it Settings > Shortcuts and the welcome) say it as it is.
    #[test]
    fn one_name_for_each_command() {
        let menu = |m: Mi| MENU.iter().find(|(x, _, _)| *x == m).map(|(_, name, _)| *name);
        let keys: Vec<&str> = capture_keys().into_iter().map(|(n, _)| n).collect();
        for (b, m, name) in [(Btn::Ocr, Mi::Ocr, "Copy text"), (Btn::Scroll, Mi::Scroll, "Whole page"), (Btn::Pin, Mi::Pin, "Pin"), (Btn::Record, Mi::Record, "Record video"), (Btn::Gif, Mi::Gif, "Record GIF")] {
            assert_eq!(b.name(), name);
            assert!(b.tip().starts_with(name), "the tip: {}", b.tip());
            assert_eq!(act_words(b, false).0, name, "the ring's middle");
            assert_eq!(menu(m), Some(name), "the menu and the list under More");
            assert!(keys.contains(&name), "Settings > Shortcuts lists {name}");
        }
        for (b, m) in [(Btn::Copy, Mi::Copy), (Btn::Save, Mi::Save), (Btn::Print, Mi::Print)] {
            assert!(b.tip().starts_with(b.name()) && act_words(b, false).0 == b.name() && menu(m) == Some(b.name()) && keys.contains(&b.name()));
        }
        for b in [Btn::Undo, Btn::Close, Btn::Private] {
            assert!(b.tip().starts_with(b.name()) && act_words(b, false).0 == b.name(), "{b:?}");
        }
        // the panel's actions that a capture has too
        let panel: Vec<&str> = crate::ui::panel::ACTS.iter().map(|a| a.0).collect();
        for name in ["Record video", "Copy text", "Full screen"] {
            assert!(panel.contains(&name) && keys.contains(&name), "{name}");
        }
        // the tools: Shapes and Step, on the ring's edge, in its middle and in the tip
        assert_eq!((tool_words(Tool::Shape).0, tool_name(Tool::Shape)), ("Shapes", "Shapes"));
        assert_eq!((tool_words(Tool::Step).0, tool_name(Tool::Step), var_name(Tool::Step, 0)), ("Step", "Step", "Step"));
        assert!(Tool::Step.var(0).1.starts_with("Step"));
        // and none of the old names is left on any of them
        let all: Vec<String> = MENU.iter().map(|m| m.1.to_string()).chain(keys.iter().map(|k| k.to_string())).chain([Btn::Ocr, Btn::Scroll, Btn::Pin, Btn::Gif].iter().map(|b| b.tip().to_string())).collect();
        for old in ["Select text to copy", "Scrolling capture", "Pin it", "Pin above", "Record a GIF", "Print Screen", "Numbered"] {
            assert!(all.iter().all(|t| !t.contains(old)) && !Tool::Step.var(0).1.contains(old), "{old}");
        }
    }

    /// The middle says that a click there hides the ring (Close and Esc end the capture).
    #[test]
    fn the_middle_says_hide() {
        assert_eq!(HUB_CLOSE, "Click to hide");
        assert!(hub_says().iter().any(|(_, sub)| sub == HUB_CLOSE));
    }

    #[test]
    fn the_fast_angle_is_close_to_the_true_one() {
        for i in 0..720 {
            let a = (i as f32 * 0.5 - 180.0).to_radians();
            let (x, y) = (a.cos() * 37.0, a.sin() * 37.0);
            let d = turn(fast_angle(y, x), y.atan2(x).to_degrees()).abs();
            assert!(d < 0.05, "at {} degrees it is off by {d}", i as f32 * 0.5 - 180.0);
        }
    }

    #[test]
    fn turning_takes_the_short_way_round() {
        assert_eq!(turn(170.0, -170.0), 20.0);
        assert_eq!(turn(-170.0, 170.0), -20.0);
        assert_eq!(turn(0.0, 90.0), 90.0);
    }

    /// Two arcs worked out together and each laid down in one pass, shadow and glass
    /// (`glass::covers`, `glass::shade_lit`), are the shadow and then the glass laid down one
    /// after the other, as they were drawn before: over 600 frames of a fold (the arc of
    /// tools narrowing and drawing in, a ring of options outside it folding back, both
    /// turning), at two sizes, not one value of one pixel differs.
    #[test]
    fn arcs_laid_down_in_one_pass_are_the_arcs_as_they_were_drawn() {
        // (the theme is everyone's: no test changes it meanwhile)
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (w, h) = (1500u32, 1200u32);
        let mut page = tiny_skia::Pixmap::new(w, h).unwrap();
        for (i, q) in page.data_mut().chunks_exact_mut(4).enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            q.copy_from_slice(&[(x * 3 % 251) as u8, (y * 5 % 241) as u8, ((x + y) * 2 % 239) as u8, 255]);
        }
        let bd = glass::backdrop(page.data(), w as usize, h as usize, 60, 40, 1380, 1120).unwrap();
        let st = glass::stats(&bd);
        let (mut worst, mut differ, mut frames) = (0i32, 0usize, 0);
        for (sc, cx, cy) in [(3.0f32, 760.3f32, 640.6f32), (1.25, 700.0, 600.0)] {
            for k in 0..300 {
                let q = 1.0 - k as f32 / 299.0;
                // (the arc of tools, then the options outside it: both as `draw_ring` shapes them)
                let span = 16.0 + (125.0 - 16.0) * pop(q).min(1.04);
                let mid = -90.0 + k as f32 * 1.2;
                let shapes = [(138.0, 182.0 - 14.0 * (1.0 - ease_out(q / 0.67)), mid - span / 2.0, mid + span / 2.0, (q / 0.3).clamp(0.0, 1.0)), (188.0, 228.0 - 12.0 * (1.0 - ease_out(q / 0.67)), mid - 7.0 - 60.0 * q, mid + 7.0 + 75.0 * q, 1.0)];
                // (some tests go through the themes without holding the lock, and the glass
                // takes its colour from the theme: a frame that differs is drawn once more,
                // and a real difference is there again)
                let draw = || {
                    let (mut a, mut b) = (page.clone(), page.clone());
                    let made: Vec<_> = shapes.iter().map(|(r0, r1, a0, a1, _)| arc_shapes(cx, cy, sc, *r0, *r1, *a0, *a1)).collect();
                    let covers = glass::covers(w as i32, h as i32, &made.iter().map(|(l, p)| (l.as_slice(), p.as_ref().unwrap())).collect::<Vec<_>>());
                    for (n, (_, r1, _, _, o)) in shapes.iter().enumerate() {
                        let (layers, path) = (&made[n].0, made[n].1.as_ref().unwrap());
                        let sheen = Some((cy - r1 * sc, 2.0 * r1 * sc, 12));
                        glass::shade_lit(&mut a.as_mut(), &covers[n], (6.0 * o) as u8, (&bd, st), 60.0, 40.0, 60.0 * sc, 60.0 * sc, sc, 168, sheen);
                        glass::shade(&mut b.as_mut(), layers, (6.0 * o) as u8);
                        glass::fill_lit_with(&mut b.as_mut(), Some((&bd, st)), path, 60.0, 40.0, 60.0 * sc, 60.0 * sc, sc, 168, sheen);
                    }
                    (a, b)
                };
                let (mut a, mut b) = draw();
                for _ in 0..3 {
                    if a.data() == b.data() {
                        break;
                    }
                    (a, b) = draw();
                }
                assert!(a.data() != page.data(), "something was drawn");
                frames += 1;
                for (p, q) in a.data().iter().zip(b.data()) {
                    let d = (*p as i32 - *q as i32).abs();
                    if d > 0 {
                        differ += 1;
                        worst = worst.max(d);
                    }
                }
            }
        }
        assert_eq!((frames, differ, worst), (600, 0, 0), "frames, values that differ, by how much at the most");
    }
}
