//! Whole page "By hand" on a Mac: the user scrolls the page (the wheel, two fingers, the
//! scroll bar, the keys), the chosen area is photographed again and again, and what passes is
//! joined into one picture (the joining, the session and the control are the shared
//! ui/hand.rs; this is what they need of macOS, as src/win/scroll.rs is on Windows).
//!
//! Narrowed permissions (Issue #4): manual scroll requires **Screen Recording only** (zero
//! Accessibility, zero `CGEventTapCreate`, zero global input monitoring). A non-activating glass
//! capsule beside the area renders clickable `Done` and `×` (`Cancel`) buttons without stealing
//! focus from the page being scrolled, paired with a temporary permission-free Carbon `Esc`
//! hotkey while active.

use super::capture::{self, Lens};
use super::scroll::{ACTIVE, CUT, MAX_BYTES, MAX_HEIGHT, PART};
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT, NONACTIVATING};
use crate::output::{self, Image};
use crate::ui::hand::{self, End, Need, Outcome, PillHover, Says, Spot};
use objc2::msg_send;
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How it is to end: 0 while it runs, 1 done, 2 cancelled (Esc / ×).
static HAND_END: AtomicU8 = AtomicU8::new(0);
/// How tall the joined picture is so far, for the control.
static HAND_ROWS: AtomicUsize = AtomicUsize::new(0);
/// What the control is to say: 0 the height, 1 not lined up, 2 at the height limit, 3 the
/// first picture of the page is not taken yet.
static HAND_STATE: AtomicU8 = AtomicU8::new(0);
/// When the control last drew (`ms_now`): as long as it does, the user can end the capture.
static HAND_BEAT: AtomicU64 = AtomicU64::new(0);
/// The capture ends by itself when the control has not drawn for this long (ms): whatever
/// could end it is gone.
const OWNER_MS: u64 = 3000;
/// For how long after the overlay was closed the screen is taken to be without it (ms): the
/// window server shows the change with its next frame or two.
const CLEAR_MS: u64 = 250;

/// Live preview snapshot shared from the background capture thread to the main thread.
struct PreviewSnap {
    w: usize,
    h: usize,
    px: Vec<u8>,
    total_rows: usize,
}

struct PreviewShare {
    ver: AtomicU64,
    snap: Mutex<Option<PreviewSnap>>,
    target_w: usize,
    max_h: usize,
}

/// The interactive control beside the area, plus the persistent capture frame and live side
/// preview window on the main thread.
struct Hand {
    pane: Surface,
    frame: Option<Surface>,
    preview: Option<Surface>,
    pv_pos: (f64, f64),
    pv_rect: [f64; 4],
    pv_share: Arc<PreviewShare>,
    pv_ver: u64,
    /// Where the control stands (points, from the top-left of the main screen) and its size.
    pos: (f64, f64),
    size: (f64, f64),
    spot: Spot,
    scale: f64,
    reduced: bool,
    since: Instant,
    hover: PillHover,
    drawn: Option<(Says, PillHover)>,
    /// How it shows now, on its way in: how strong, and how far below its place (points).
    shown: (u8, f64),
    lost_since: Option<Instant>,
}

thread_local! {
    static HAND: RefCell<Option<Hand>> = const { RefCell::new(None) };
}

/// The time in ms, from the first time it is asked for.
fn ms_now() -> u64 {
    static BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    BASE.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Getting it going: what it needs is got piece by piece (`hand::set_up`), and only with all
/// of it there is the capture launched.
trait Start: hand::Setup {
    fn launch(&mut self);
}

/// Begins scrolling by hand, if nothing else is being captured.
fn start_with(s: &mut impl Start) -> Option<Result<(), Need>> {
    if ACTIVE.swap(true, Ordering::SeqCst) {
        return None;
    }
    super::scroll::reset();
    HAND_END.store(0, Ordering::SeqCst);
    HAND_STATE.store(3, Ordering::SeqCst);
    let got = hand::set_up(s);
    match got {
        Ok(()) => s.launch(),
        Err(_) => ACTIVE.store(false, Ordering::SeqCst),
    }
    Some(got)
}

/// What scrolling by hand needs on a Mac while it is being set up.
struct Parts {
    area: (f64, f64, f64, f64),
    scale: f64,
    pane: Option<Surface>,
    frame: Option<Surface>,
    preview: Option<Surface>,
    pv_pos: (f64, f64),
    pv_size: (f64, f64),
    pv_rect: [f64; 4],
    pv_share: Option<Arc<PreviewShare>>,
    pos: (f64, f64),
    size: (f64, f64),
    spot: Spot,
    since: Instant,
}

impl hand::Setup for Parts {
    fn get(&mut self, need: Need) -> bool {
        match need {
            Need::Window => {
                let (x, y, w, h) = self.area;
                let Some(screen) = capture::screen_at(x + w / 2.0, y + h / 2.0) else { return false };
                self.scale = screen.scale;
                let (ww, wh) = hand::size_interactive(1.0);
                let (ww, wh) = (ww as f64, wh as f64);
                let Some(pane) = Surface::new_styled(Kind::Hand, x, y + h, ww, wh, self.scale, LEVEL_FLOAT, false, false, NONACTIVATING) else { return false };
                // Non-activating capsule stays interactive for Done / Cancel clicks without
                // click_through() or global event taps.
                pane.hide_from_capture();
                let n = pane.number() as u32;
                capture::keep_out(n, true);
                let left_out = capture::kept_out_of_captures(n);
                let m = (screen.x, screen.y, screen.x + screen.w, screen.y + screen.h);
                let r = |v: f64| v.round() as i32;
                let (px, py, spot) = hand::place((r(x), r(y), r(x + w), r(y + h)), (r(m.0), r(m.1), r(m.2), r(m.3)), ww as i32, wh as i32, left_out);
                (self.pos, self.size, self.spot) = ((px as f64, py as f64), (ww, wh), spot);

                // Persistent border around the capture area (stays locked while user scrolls).
                let pad = 4.0;
                let frame = Surface::new_styled(Kind::HandFrame, x - pad, y - pad, w + 2.0 * pad, h + 2.0 * pad, self.scale, LEVEL_FLOAT, false, false, NONACTIVATING).inspect(|f| {
                    f.click_through();
                    f.hide_from_capture();
                    capture::keep_out(f.number() as u32, true);
                });

                // Live stitched preview window positioned cleanly beside the capture rectangle.
                let (vx, vy, vw, vh) = screen.visible;
                let pv_w = (hand::PREVIEW_W + 2.0 * hand::PREVIEW_M) as f64;
                let pv_h = (h + 2.0 * (hand::PREVIEW_M + hand::PREVIEW_PAD) as f64).clamp(220.0, (vh - 40.0).max(220.0));
                let (pvx, pvy) = hand::place_preview((r(x), r(y), r(x + w), r(y + h)), (r(vx), r(vy), r(vx + vw), r(vy + vh)), pv_w as i32, pv_h as i32);
                let preview = Surface::new_styled(Kind::HandPreview, pvx as f64, pvy as f64, pv_w, pv_h, self.scale, LEVEL_FLOAT, false, false, NONACTIVATING).inspect(|p| {
                    p.click_through();
                    p.hide_from_capture();
                    capture::keep_out(p.number() as u32, true);
                });
                self.pv_pos = (pvx as f64, pvy as f64);
                self.pv_size = (pv_w, pv_h);
                self.pv_rect = [x, y, w, h];
                let target_w = ((hand::PREVIEW_W - 2.0 * hand::PREVIEW_PAD) as f64 * self.scale).round().max(16.0) as usize;
                let max_h = ((pv_h - 2.0 * (hand::PREVIEW_M + hand::PREVIEW_PAD) as f64) * self.scale).round().max(16.0) as usize;
                self.pv_share = Some(Arc::new(PreviewShare { ver: AtomicU64::new(0), snap: Mutex::new(None), target_w, max_h }));

                self.pane = Some(pane);
                self.frame = frame;
                self.preview = preview;
                true
            }
            Need::Surface => {
                let s = self.scale;
                let (alpha, dy) = hand::arrive(0.0, s as f32, super::settings::reduce_motion());
                let Some(pane) = self.pane.as_mut() else { return false };
                pane.resize(self.pos.0, self.pos.1 + dy as f64 / s, self.size.0, self.size.1);
                let (lw, lh) = (pane.w, pane.h);
                hand::render_interactive(&mut pane.buf, lw, lh, s as f32, Says::Preparing, PillHover::None);
                pane.set_alpha(alpha);
                pane.show(false);
                pane.invalidate(None);

                if let Some(frame) = self.frame.as_mut() {
                    let (_, _, w, h) = self.area;
                    let (flw, flh) = (frame.w, frame.h);
                    hand::render_frame(&mut frame.buf, flw, flh, (4.0 * s).round() as i32, (w * s).round() as i32, (h * s).round() as i32, s as f32);
                    frame.set_alpha(alpha);
                    frame.show(false);
                    frame.invalidate(None);
                }
                if let Some(preview) = self.preview.as_mut() {
                    let (plw, plh) = (preview.w, preview.h);
                    let ph = (self.area.3 * s).round() as usize;
                    let drawn = hand::render_preview_panel(&mut preview.buf, plw, plh, s as f32, None, ph);
                    self.pv_rect = [self.pv_pos.0 + drawn[0] as f64, self.pv_pos.1 + drawn[1] as f64, drawn[2] as f64, drawn[3] as f64];
                    preview.set_alpha(alpha);
                    preview.show(false);
                    preview.invalidate(None);
                }

                self.since = Instant::now();
                true
            }
            Need::Timer => {
                super::start_timer(super::Timer::Hand, 1.0 / 60.0);
                super::timer_on(super::Timer::Hand)
            }
            // Control capsule buttons and temporary permission-free Carbon Esc hotkey require no
            // global event taps; ready as soon as the interactive window and surface exist.
            Need::Mouse | Need::Keys => self.pane.is_some(),
        }
    }

    fn free(&mut self, need: Need) {
        match need {
            Need::Window => {
                for s in [self.pane.take(), self.frame.take(), self.preview.take()].into_iter().flatten() {
                    s.close();
                }
            }
            Need::Timer => super::stop_timer(super::Timer::Hand),
            Need::Surface | Need::Mouse | Need::Keys => {}
        }
    }
}

impl Start for Parts {
    fn launch(&mut self) {
        let Some(pane) = self.pane.take() else { return };
        let frame = self.frame.take();
        let preview = self.preview.take();
        let pv_share = self.pv_share.take().unwrap_or_else(|| Arc::new(PreviewShare { ver: AtomicU64::new(0), snap: Mutex::new(None), target_w: 180, max_h: 400 }));
        let (x, y, w, h) = self.area;
        let scale = self.scale;
        let (pw, ph) = ((w * scale).round() as usize, (h * scale).round() as usize);
        HAND_ROWS.store(ph, Ordering::SeqCst);
        HAND_BEAT.store(ms_now(), Ordering::SeqCst);
        super::register_scroll_esc();
        let reduced = super::settings::reduce_motion();
        let hand = Hand {
            pane,
            frame,
            preview,
            pv_pos: self.pv_pos,
            pv_rect: self.pv_rect,
            pv_share: pv_share.clone(),
            pv_ver: 0,
            pos: self.pos,
            size: self.size,
            spot: self.spot,
            scale,
            reduced,
            since: self.since,
            hover: PillHover::None,
            drawn: Some((Says::Preparing, PillHover::None)),
            shown: (0, -1.0),
            lost_since: None,
        };
        HAND.with(|c| *c.borrow_mut() = Some(hand));
        super::log(&format!("scroll by hand: begun on {pw} x {ph} px; the control stands {}", spot_name(self.spot)));
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let max_rows = ((MAX_HEIGHT * scale) as usize).min(MAX_BYTES / (pw * 4).max(1));
            let mut rig = Live { lens: Lens::new(x, y, w, h), began: Instant::now(), pv: pv_share };
            let done = match hand::session(&mut rig, pw, ph, scale as f32, max_rows) {
                Outcome::Page { px, rows, part, cut } => {
                    CUT.store(cut, Ordering::SeqCst);
                    PART.store(part, Ordering::SeqCst);
                    let img = Image { w: pw as u32, h: rows as u32, px };
                    super::log(&format!("scroll by hand: {} x {} px in {:.1} s{}", img.w, img.h, t0.elapsed().as_secs_f64(), if part { " (a part)" } else { "" }));
                    super::scroll::pack(img, scale)
                }
                Outcome::Cancelled => {
                    super::log("scroll by hand: cancelled");
                    None
                }
                Outcome::Failed => {
                    super::log("scroll by hand: no first picture of the page");
                    None
                }
            };
            super::scroll_done(done.map(|d| Box::into_raw(Box::new(d)) as usize).unwrap_or(0));
        });
    }
}

/// Where the control stands, in words, for the log.
pub fn spot_name(spot: Spot) -> &'static str {
    match spot {
        Spot::Below => "below the area",
        Spot::Above => "above the area",
        Spot::Inside => "inside the area, at its bottom edge",
        Spot::Beside => "beside the area",
        Spot::Aside => "over the area, taken away for every look",
    }
}

/// Starts a whole page scrolled by the user, of the rectangle (points on the screen).
/// Requires Screen Recording permission only.
pub fn start(x: f64, y: f64, w: f64, h: f64, scale: f64) {
    if w < 60.0 || h < 120.0 {
        crate::notify("Skyshot", "Select a taller area of the page to scroll through.");
        return;
    }
    if !super::ensure_allowed() {
        return;
    }
    let scale = capture::screen_at(x + w / 2.0, y + h / 2.0).map(|s| s.scale).unwrap_or(scale);
    output::PNG_SCALE.store((scale * 100.0).round() as u32, Ordering::Relaxed);
    let mut parts = Parts {
        area: (x, y, w, h),
        scale,
        pane: None,
        frame: None,
        preview: None,
        pv_pos: (0.0, 0.0),
        pv_size: (0.0, 0.0),
        pv_rect: [x, y, w, h],
        pv_share: None,
        pos: (0.0, 0.0),
        size: (0.0, 0.0),
        spot: Spot::Below,
        since: Instant::now(),
    };
    if let Some(Err(need)) = start_with(&mut parts) {
        super::log(&format!("scroll by hand: not begun, {} could not be had", ["the window", "its picture", "the clock", "the mouse control", "the key control"][need as usize]));
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Couldn't start By hand", "Nothing was captured. Please try again.");
    }
}

/// Cancels an active manual scroll capture from the temporary Carbon `Esc` hotkey.
pub fn cancel_from_key() {
    if HAND.with(|c| c.try_borrow().map(|g| g.is_some()).unwrap_or(false)) {
        let _ = hand_end(End::Cancel);
    }
}

/// The screen and the user, for `hand::session`, on the capture's own thread.
struct Live {
    lens: Lens,
    began: Instant,
    pv: Arc<PreviewShare>,
}

impl hand::Rig for Live {
    fn now(&mut self) -> u64 {
        ms_now()
    }

    fn wait(&mut self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    fn clear(&mut self) -> bool {
        self.began.elapsed() >= Duration::from_millis(CLEAR_MS)
    }

    fn grab(&mut self) -> Option<Vec<u8>> {
        let untried = self.lens.depth() == capture::Depth::Untried;
        let got = self.lens.shoot().map(|(_, _, px)| px);
        if untried && got.is_some() {
            super::log(&format!("scroll by hand: the area is looked at {}", self.lens.depth().words()));
        }
        got
    }

    fn end(&mut self) -> Option<End> {
        match HAND_END.load(Ordering::SeqCst) {
            0 => None,
            1 => Some(End::Done),
            _ => Some(End::Cancel),
        }
    }

    fn owned(&mut self) -> bool {
        ms_now().saturating_sub(HAND_BEAT.load(Ordering::SeqCst)) < OWNER_MS
    }

    fn tell(&mut self, says: Says) {
        HAND_STATE.store(
            match says {
                Says::Height(rows) => {
                    HAND_ROWS.store(rows, Ordering::SeqCst);
                    0
                }
                Says::Lost => 1,
                Says::Full => 2,
                _ => 3,
            },
            Ordering::SeqCst,
        );
    }

    fn preview(&mut self, join: &hand::Joiner) {
        if let Some((w, h, px)) = join.render_preview(self.pv.target_w, self.pv.max_h) {
            if let Ok(mut g) = self.pv.snap.lock() {
                *g = Some(PreviewSnap { w, h, px, total_rows: join.height() });
                self.pv.ver.fetch_add(1, Ordering::Release);
            }
        }
    }
}

/// Ends scrolling by hand (once); whether this ended it.
fn hand_end(end: End) -> bool {
    HAND_END.compare_exchange(0, if end == End::Done { 1 } else { 2 }, Ordering::SeqCst, Ordering::SeqCst).is_ok()
}

fn current_says(hd: &mut Hand, end: u8) -> Says {
    let state = HAND_STATE.load(Ordering::SeqCst);
    if state != 1 {
        hd.lost_since = None;
    } else if hd.lost_since.is_none() {
        hd.lost_since = Some(Instant::now());
    }
    if end == 1 {
        Says::Saving
    } else if state == 3 {
        Says::Preparing
    } else if state == 2 {
        Says::Full
    } else if hd.lost_since.map(|s| s.elapsed().as_secs_f32() > 0.7).unwrap_or(false) {
        Says::Lost
    } else {
        Says::Height(HAND_ROWS.load(Ordering::SeqCst))
    }
}

/// One frame of the control (`Timer::Hand`): what it says now, hover state, arrival motion,
/// and live stitched side preview updates when new rows are joined.
pub fn frame() {
    HAND.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return };
        let Some(hd) = g.as_mut() else { return };
        HAND_BEAT.store(ms_now(), Ordering::SeqCst);
        let end = HAND_END.load(Ordering::SeqCst);
        if end == 2 {
            hd.pane.set_alpha(0);
            if let Some(f) = &hd.frame {
                f.set_alpha(0);
            }
            if let Some(p) = &hd.preview {
                p.set_alpha(0);
            }
            return;
        }
        let ver = hd.pv_share.ver.load(Ordering::Acquire);
        if ver != hd.pv_ver {
            let snap = hd.pv_share.snap.lock().ok().and_then(|mut g| g.take());
            hd.pv_ver = ver;
            if let (Some(sn), Some(preview)) = (snap, hd.preview.as_mut()) {
                let (plw, plh) = (preview.w, preview.h);
                let drawn = hand::render_preview_panel(&mut preview.buf, plw, plh, hd.scale as f32, Some((sn.w, sn.h, &sn.px)), sn.total_rows);
                preview.invalidate(None);
                hd.pv_rect = [hd.pv_pos.0 + drawn[0] as f64, hd.pv_pos.1 + drawn[1] as f64, drawn[2] as f64, drawn[3] as f64];
            }
        }
        let says = current_says(hd, end);
        let hover = if end == 0 { hd.hover } else { PillHover::None };
        let s = hd.scale;
        if hd.drawn != Some((says, hover)) {
            hd.drawn = Some((says, hover));
            let (lw, lh) = (hd.pane.w, hd.pane.h);
            hand::render_interactive(&mut hd.pane.buf, lw, lh, s as f32, says, hover);
            hd.pane.invalidate(None);
        }
        let (alpha, dy) = hand::arrive(hd.since.elapsed().as_secs_f32(), s as f32, hd.reduced);
        let dy = dy as f64 / s;
        if (alpha, dy) != hd.shown {
            hd.shown = (alpha, dy);
            let ((x, y), (w, h)) = (hd.pos, hd.size);
            hd.pane.resize(x, y + dy, w, h);
            hd.pane.set_alpha(alpha);
            if let Some(f) = &hd.frame {
                f.set_alpha(alpha);
            }
            if let Some(p) = &hd.preview {
                p.set_alpha(alpha);
            }
        }
    });
}

/// Events on the interactive `By hand` capsule (`Done` and `Cancel` buttons), border frame,
/// or live stitched preview window.
pub fn event(kind: Kind, ev: Ev) {
    HAND.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return };
        let Some(hd) = g.as_mut() else { return };
        match kind {
            Kind::HandFrame => {
                if let Ev::Draw(dirty) = ev {
                    if let Some(f) = &hd.frame {
                        f.blit(dirty);
                    }
                }
            }
            Kind::HandPreview => {
                if let Ev::Draw(dirty) = ev {
                    if let Some(p) = &hd.preview {
                        p.blit(dirty);
                    }
                }
            }
            _ => match ev {
                Ev::Draw(dirty) => hd.pane.blit(dirty),
                Ev::MouseMove(x, y) => {
                    let next = if HAND_END.load(Ordering::SeqCst) == 0 {
                        hand::hit_interactive(x, y, hd.scale as f32)
                    } else {
                        PillHover::None
                    };
                    if next != hd.hover {
                        hd.hover = next;
                        let says = current_says(hd, HAND_END.load(Ordering::SeqCst));
                        hd.drawn = Some((says, next));
                        let (lw, lh) = (hd.pane.w, hd.pane.h);
                        hand::render_interactive(&mut hd.pane.buf, lw, lh, hd.scale as f32, says, next);
                        hd.pane.invalidate(None);
                    }
                }
                Ev::Exited => {
                    if hd.hover != PillHover::None {
                        hd.hover = PillHover::None;
                        let says = current_says(hd, HAND_END.load(Ordering::SeqCst));
                        hd.drawn = Some((says, PillHover::None));
                        let (lw, lh) = (hd.pane.w, hd.pane.h);
                        hand::render_interactive(&mut hd.pane.buf, lw, lh, hd.scale as f32, says, PillHover::None);
                        hd.pane.invalidate(None);
                    }
                }
                Ev::MouseUp(x, y) if HAND_END.load(Ordering::SeqCst) == 0 => match hand::hit_interactive(x, y, hd.scale as f32) {
                    PillHover::Done => {
                        let _ = hand_end(End::Done);
                    }
                    PillHover::Cancel => {
                        let _ = hand_end(End::Cancel);
                    }
                    PillHover::None => {}
                },
                _ => {}
            },
        }
    });
}

/// Scrolling by hand is over: the control, capture border, side preview, and Esc hotkey go.
/// Returns `(cancelled, preview_rect_in_points)`.
///
/// The control of a page that was put together (Done, not Esc) fades out over `hand::LEAVE`
/// as the card comes in, as on Windows: its last picture, "Saving…", only fading, and ended
/// before any capture (fade.rs). At once after Esc, with less motion, or when it was not
/// showing.
pub fn close() -> (bool, Option<[f64; 4]>) {
    let Some(hd) = HAND.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) else {
        return (false, None);
    };
    super::unregister_scroll_esc();
    super::stop_timer(super::Timer::Hand);
    let done = HAND_END.load(Ordering::SeqCst) == 1;
    let shown = hd.shown.0 > 0;
    let pv_rect = hd.preview.as_ref().map(|_| hd.pv_rect);
    let Hand { pane, frame, preview, .. } = hd;
    if done && shown && hand::leave(0.0, crate::ui::anim::reduced()).is_some() {
        let win = objc2::rc::Retained::as_ptr(&pane.win) as *const objc2::runtime::AnyObject;
        super::fade::fade_window_over(win, hand::LEAVE, move || pane.close());
    } else {
        pane.close();
    }
    if let Some(f) = frame {
        f.close();
    }
    if let Some(p) = preview {
        p.close();
    }
    (HAND_END.load(Ordering::SeqCst) == 2, pv_rect)
}

/// For the test (wholetest.rs): what the control is, while it runs: its window's sharing type
/// (0: none, left out of every capture), whether Skyshot's own captures leave it out by its
/// number, where it stands against the area, and what it says.
pub fn test_state() -> Option<(usize, bool, Spot, Option<Says>)> {
    HAND.with(|c| {
        let g = c.try_borrow().ok()?;
        let hd = g.as_ref()?;
        let sharing: usize = unsafe { msg_send![&*hd.pane.win, sharingType] };
        Some((sharing, capture::kept_out_of_captures(hd.pane.number() as u32), hd.spot, hd.drawn.map(|d| d.0)))
    })
}

/// For the test: ends it as a click on Done (`Done`), or Esc / × (`Cancel`).
pub fn test_end(end: End) -> bool {
    hand_end(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Shop {
        fails: Option<Need>,
        held: Vec<Need>,
        launched: bool,
    }

    impl hand::Setup for Shop {
        fn get(&mut self, need: Need) -> bool {
            let ok = self.fails != Some(need);
            if ok {
                self.held.push(need);
            }
            ok
        }
        fn free(&mut self, need: Need) {
            self.held.retain(|n| *n != need);
        }
    }

    impl Start for Shop {
        fn launch(&mut self) {
            self.launched = true;
        }
    }

    #[test]
    fn by_hand_on_a_mac_does_not_begin_without_a_way_to_end_it() {
        assert!(!super::super::scroll::active());
        for need in hand::NEEDS {
            let mut shop = Shop { fails: Some(need), held: vec![], launched: false };
            assert_eq!(start_with(&mut shop), Some(Err(need)));
            assert!(!shop.launched, "without {need:?} no capture is launched");
            assert!(shop.held.is_empty(), "without {need:?} no window, clock or control is left behind");
            assert!(!super::super::scroll::active(), "and the next capture can begin");
        }
        let mut shop = Shop { fails: None, held: vec![], launched: false };
        assert_eq!(start_with(&mut shop), Some(Ok(())));
        assert!(shop.launched && shop.held == hand::NEEDS && super::super::scroll::active());
        assert_eq!(HAND_STATE.load(Ordering::SeqCst), 3, "it says Preparing until the first picture is taken");
        let mut again = Shop { fails: None, held: vec![], launched: false };
        assert_eq!(start_with(&mut again), None);
        assert!(!again.launched && again.held.is_empty(), "nothing is got while another capture runs");
        ACTIVE.store(false, Ordering::SeqCst);
    }
}
