//! The overlay's windows on a Mac: one window per connected display backed by one unified
//! virtual canvas, showing the picture the shared overlay draws (ui/overlay.rs) and passing
//! it the mouse and the keyboard across all monitors.

use super::capture::{self, Screen};
use super::ffi::*;
use super::surface::{Ev, KeyEv, Kind, Surface, LEVEL_OVERLAY};
use crate::output::{self, Shot};
use crate::ui::overlay::{cross_pixmap, Action, Cursor, Key, Overlay, R};
use crate::config;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSPoint, NSRect};
use std::cell::RefCell;

struct OverlayPane {
    screen: Screen,
    /// This display's rectangle in the unified virtual canvas (pixels).
    rect: R,
    surface: Surface,
}

struct VirtualLayout {
    /// Top-left corner of the virtual bounding box in macOS screen points `(min_x, min_y)`.
    origin: (f64, f64),
    /// Canvas pixel scale (`max` scale across all displays).
    scale: f64,
    vw: i32,
    vh: i32,
    rects: Vec<R>,
}

struct Host {
    panes: Vec<OverlayPane>,
    /// Unified composited canvas (BGRX, `vw * vh * 4`) matching `ov.shot` dimensions.
    frame: Vec<u8>,
    origin: (f64, f64),
    scale: f64,
    vw: i32,
    active_idx: usize,
    frame_dirty: bool,
    ov: Overlay,
    /// What the wheel has moved since the last step of the size.
    wheel: f64,
    /// The app that was in front, to hand the keyboard back to.
    before: Option<Retained<AnyObject>>,
    cross: Option<Retained<AnyObject>>,
    /// The eyedropper of "Pick from screen" (made when first needed).
    dropper: Option<Retained<AnyObject>>,
    /// The frame timer runs (the toolbar glides).
    ticking: bool,
    /// A button went down in the overlay and has not been let go: a drag may be going on.
    held: bool,
    /// The windows of a countdown while it runs (ui/count.rs).
    count: Option<CountWin>,
    /// The capture was cancelled and its window fades away (`Host::leave`): nothing is open
    /// any more as far as anyone else can tell (`is_open`).
    leaving: bool,
}

/// A countdown's windows: the one with its shape, which alone takes a click, then the four
/// thin ones along the area's edges; whether the overlay's own window is off the screen
/// meanwhile.
struct CountWin {
    panes: Vec<super::count::Pane>,
    hidden: bool,
}

/// Where a recording that a countdown started came from: its area (the overlay's pixels on
/// that screen), the screen, the menu, and whether the overlay was opened for video. Once the
/// recording is saved the overlay comes back over it (`open_again`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Again {
    pub area: R,
    pub screen: u32,
    pub kind: Option<crate::ui::overlay::radial::Kind>,
    pub video: bool,
}

thread_local! {
    static OV: RefCell<Option<Host>> = const { RefCell::new(None) };
    /// A recording that a countdown started: handed from `count_frame` to `perform`, and on
    /// to the recording.
    static AGAIN: std::cell::Cell<Option<Again>> = const { std::cell::Cell::new(None) };
    /// The countdown's small shape at zero, with its middle in points on the screen: the
    /// recording's control flows out of it (as on Windows, `count_handoff`).
    static HANDOFF: std::cell::Cell<Option<(crate::ui::overlay::count::Handoff, (f64, f64))>> = const { std::cell::Cell::new(None) };
}

/// For the live test: how many times an area was taken again (by a countdown or "now").
static RETAKES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Whether the overlay is open. Not while it leaves (`Host::leave`): it is on its way out, and
/// a new capture closes it at once.
pub fn is_open() -> bool {
    OV.with(|o| o.try_borrow().map(|g| g.as_ref().is_some_and(|h| !h.leaving)).unwrap_or(true))
}

/// Computes the unified virtual canvas geometry for `screens` in pixels at the maximum
/// display scale across all monitors so coordinates stay uniform across mixed-DPI layouts.
fn virtual_layout(screens: &[Screen]) -> Option<VirtualLayout> {
    if screens.is_empty() {
        return None;
    }
    let min_x = screens.iter().map(|s| s.x).fold(f64::INFINITY, f64::min);
    let min_y = screens.iter().map(|s| s.y).fold(f64::INFINITY, f64::min);
    let scale = screens.iter().map(|s| s.scale).fold(1.0_f64, f64::max).max(1.0);
    let mut rects = Vec::with_capacity(screens.len());
    let (mut vw, mut vh) = (0i32, 0i32);
    for s in screens {
        let l = ((s.x - min_x) * scale).round() as i32;
        let t = ((s.y - min_y) * scale).round() as i32;
        // Match `Surface::new`'s exact pixel buffer dimensions `(s.w * scale).round() as i32`.
        let sw = (s.w * scale).round() as i32;
        let sh = (s.h * scale).round() as i32;
        let r = R { l, t, r: l + sw.max(1), b: t + sh.max(1) };
        vw = vw.max(r.r);
        vh = vh.max(r.b);
        rects.push(r);
    }
    Some(VirtualLayout { origin: (min_x, min_y), scale, vw, vh, rects })
}

/// Writes one captured screen buffer (`src_w` x `src_h` BGRA) into `dst` inside the unified
/// canvas (`vw` pixels wide), scaling cleanly if `src` is a lower-DPI monitor.
fn blit_screen_into_canvas(canvas: &mut [u8], vw: i32, dst: R, src_w: i32, src_h: i32, src: &[u8]) {
    let (dw, dh) = (dst.w(), dst.h());
    if dw <= 0 || dh <= 0 || src_w <= 0 || src_h <= 0 || vw <= 0 {
        return;
    }
    if src_w == dw && src_h == dh {
        let row_bytes = dw as usize * 4;
        let c_stride = vw as usize * 4;
        let s_stride = src_w as usize * 4;
        for y in 0..dh as usize {
            let src_off = y * s_stride;
            let dst_off = (dst.t as usize + y) * c_stride + dst.l as usize * 4;
            if src_off + row_bytes <= src.len() && dst_off + row_bytes <= canvas.len() {
                canvas[dst_off..dst_off + row_bytes].copy_from_slice(&src[src_off..src_off + row_bytes]);
            }
        }
        return;
    }
    for y in 0..dh {
        let sy = ((y as i64 * src_h as i64) / dh as i64).clamp(0, src_h as i64 - 1) as usize;
        let dst_row = ((dst.t + y) as usize * vw as usize + dst.l as usize) * 4;
        let src_row = sy * src_w as usize * 4;
        for x in 0..dw {
            let sx = ((x as i64 * src_w as i64) / dw as i64).clamp(0, src_w as i64 - 1) as usize;
            let s_off = src_row + sx * 4;
            let d_off = dst_row + x as usize * 4;
            if s_off + 4 <= src.len() && d_off + 4 <= canvas.len() {
                canvas[d_off..d_off + 4].copy_from_slice(&src[s_off..s_off + 4]);
            }
        }
    }
}

/// Copies the intersection of `dirty_canvas` (in virtual canvas pixels) and `pane_rect`
/// from `canvas` into `pane_buf` (`pw` x `ph`).
fn copy_canvas_rect_to_pane(canvas: &[u8], vw: i32, pane_rect: R, dirty_canvas: R, pane_buf: &mut [u8], pw: i32, ph: i32) {
    if vw <= 0 || pw <= 0 || ph <= 0 {
        return;
    }
    let cl = dirty_canvas.l.max(pane_rect.l);
    let ct = dirty_canvas.t.max(pane_rect.t);
    let cr = dirty_canvas.r.min(pane_rect.r).min(pane_rect.l + pw);
    let cb = dirty_canvas.b.min(pane_rect.b).min(pane_rect.t + ph);
    if cr <= cl || cb <= ct {
        return;
    }
    let row_bytes = (cr - cl) as usize * 4;
    let c_stride = vw as usize * 4;
    let p_stride = pw as usize * 4;
    for y in ct..cb {
        let src_off = y as usize * c_stride + cl as usize * 4;
        let dst_off = (y - pane_rect.t) as usize * p_stride + (cl - pane_rect.l) as usize * 4;
        if src_off + row_bytes <= canvas.len() && dst_off + row_bytes <= pane_buf.len() {
            pane_buf[dst_off..dst_off + row_bytes].copy_from_slice(&canvas[src_off..src_off + row_bytes]);
        }
    }
}

/// Captures every connected screen into one unified virtual canvas `Shot`.
fn grab_all_screens() -> Option<(Shot, VirtualLayout, Vec<Screen>)> {
    let raw = capture::screens();
    if raw.is_empty() {
        return None;
    }
    let mut grabbed = Vec::with_capacity(raw.len());
    let mut screens = Vec::with_capacity(raw.len());
    for sc in raw {
        let (w, h, px) = shoot_screen(&sc)?;
        let scaled = Screen { scale: w as f64 / sc.w, ..sc };
        screens.push(scaled);
        grabbed.push((w, h, px));
    }
    let layout = virtual_layout(&screens)?;
    let mut px = vec![0u8; layout.vw as usize * layout.vh as usize * 4];
    for ((w, h, spx), rect) in grabbed.iter().zip(layout.rects.iter().copied()) {
        blit_screen_into_canvas(&mut px, layout.vw, rect, *w, *h, spx);
    }
    Some((Shot { x: 0, y: 0, w: layout.vw, h: layout.vh, px }, layout, screens))
}

/// The whole screen the mouse is on, as a shot in pixels, with that screen.
pub fn grab_screen() -> Option<(Shot, Screen)> {
    let (mx, my) = capture::mouse();
    grab_screen_of(capture::screen_at(mx, my)?)
}

/// A whole screen as a shot in pixels, with that screen.
fn grab_screen_of(screen: Screen) -> Option<(Shot, Screen)> {
    let (w, h, px) = shoot_screen(&screen)?;
    Some((Shot { x: 0, y: 0, w, h, px }, Screen { scale: w as f64 / screen.w, ..screen }))
}

/// A picture of a whole screen. With "Capture the cursor in screenshots" on, it is taken
/// through a filter that draws the pointer; otherwise as a plain rectangle, which never has it
/// (and is quicker).
fn shoot_screen(screen: &Screen) -> Option<(i32, i32, Vec<u8>)> {
    let got = if config::get().capture_cursor { capture::capture_screen(screen, true) } else { None };
    match got {
        Some(g) => Some(g),
        None => capture::capture_points(screen.x, screen.y, screen.w, screen.h),
    }
}

/// Opens the overlay for a freeform area: every new area is drawn by hand around what is
/// wanted.
pub fn open_free() {
    crate::ui::overlay::FREE_NEXT.store(true, std::sync::atomic::Ordering::SeqCst);
    open(false);
    crate::ui::overlay::FREE_NEXT.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// Opens the overlay to copy text: an area is chosen and the text in it is copied.
pub fn open_text() {
    crate::ui::overlay::TEXT_NEXT.store(true, std::sync::atomic::Ordering::SeqCst);
    open(false);
    crate::ui::overlay::TEXT_NEXT.store(false, std::sync::atomic::Ordering::SeqCst);
}

pub fn open(video: bool) {
    open_with(video, None);
}

/// The overlay comes back after a recording that a countdown started was saved: over a fresh
/// picture of the same screen, the same area selected, the same menu opening on it as it
/// always opens. Nothing happens, and nothing is said, when the screen cannot be taken.
pub fn open_again(a: Again) {
    open_with(a.video, Some(a));
}

fn open_with(video: bool, again: Option<Again>) {
    super::settings::sync_motion();
    if is_open() || super::rec::active() || super::scroll::active() {
        return;
    }
    // (a cancelled capture still fading away goes at once: a new one is asked for)
    end_leave();
    if !super::ensure_allowed() {
        return;
    }
    let cfg = config::get();
    crate::ui::anim::set_reduced(super::settings::reduce_motion());
    let t0 = std::time::Instant::now();
    let Some((shot, layout, screens)) = grab_all_screens() else {
        if again.is_none() {
            crate::sound::play(crate::sound::Sound::Error);
            crate::notify("Skyshot", "The screen could not be captured.");
        }
        return;
    };
    let t_capture = t0.elapsed();
    let scale = layout.scale as f32;
    output::PNG_SCALE.store((layout.scale * 100.0).round() as u32, std::sync::atomic::Ordering::Relaxed);

    let bounds = R { l: 0, t: 0, r: shot.w, b: shot.h };
    let mut sel = None;
    if cfg.keep_selection && again.is_none() {
        if let Some([l, t, r, b]) = cfg.last_rect {
            let rc = R { l, t, r, b };
            if rc.l >= 0 && rc.t >= 0 && rc.r <= shot.w && rc.b <= shot.h && rc.w() > 2 && rc.h() > 2 {
                sel = Some(rc);
            }
        }
    }
    let mut panes = Vec::with_capacity(screens.len());
    for (i, (sc, rect)) in screens.iter().zip(layout.rects.iter().copied()).enumerate() {
        let Some(surface) = Surface::new(Kind::Overlay(i), sc.x, sc.y, sc.w, sc.h, layout.scale, LEVEL_OVERLAY, true, true) else {
            panes.iter().for_each(|p: &OverlayPane| p.surface.close());
            return;
        };
        panes.push(OverlayPane { screen: *sc, rect, surface });
    }
    let pane_rects: Vec<R> = panes.iter().map(|p| p.rect).collect();
    let own_numbers: Vec<isize> = panes.iter().map(|p| p.surface.number()).collect();
    let found = windows_on_screens(layout.origin, layout.scale, &pane_rects, &own_numbers, bounds);
    let wins = found.iter().map(|w| w.0).collect();
    WIN_NUMBERS.with(|n| *n.borrow_mut() = found.into_iter().filter_map(|(r, n)| Some((r, n?))).collect());
    let mut ov = Overlay::new(shot, scale, video, sel, wins, pane_rects, cfg.arrow_color, cfg.arrow_width.clamp(1.0, crate::ui::overlay::SIZE_MAX));
    // (this window gives frames while the toolbar glides: see `frame`)
    ov.animate = true;
    // (back after a recording: the same area, and the same menu opening on it)
    if let Some(a) = again {
        let rc = a.area;
        if rc.l >= 0 && rc.t >= 0 && rc.r <= ov.shot.w && rc.b <= ov.shot.h && rc.w() > 2 && rc.h() > 2 {
            (ov.ring_kind, ov.sel) = (a.kind, Some(rc));
            ov.open_ring((rc.l + rc.r) / 2, (rc.t + rc.b) / 2);
        }
    }
    let mut frame = vec![0u8; layout.vw as usize * layout.vh as usize * 4];
    ov.compose(&mut frame, bounds);
    ov.prev_ext = ov.extent();
    for p in &mut panes {
        copy_canvas_rect_to_pane(&frame, layout.vw, p.rect, p.rect, &mut p.surface.buf, p.surface.w, p.surface.h);
    }
    let t_compose = t0.elapsed();

    let (mx, my) = capture::mouse();
    let cursor_id = capture::screen_at(mx, my).map(|s| s.id);
    let target_id = again.map(|a| a.screen).or(cursor_id);
    let active_idx = target_id.and_then(|id| panes.iter().position(|p| p.screen.id == id)).unwrap_or(0);

    let before: Option<Retained<AnyObject>> = unsafe {
        let ws: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        msg_send![&*ws, frontmostApplication]
    };
    let cross = cross_cursor(scale);
    OV.with(|o| {
        *o.borrow_mut() = Some(Host {
            panes,
            frame,
            origin: layout.origin,
            scale: layout.scale,
            vw: layout.vw,
            active_idx,
            frame_dirty: false,
            ov,
            wheel: 0.0,
            before,
            cross,
            dropper: None,
            ticking: false,
            held: false,
            count: None,
            leaving: false,
        });
    });
    OV.with(|o| {
        if let Some(h) = o.borrow_mut().as_mut() {
            h.show_all(true);
            h.set_cursor();
            // (opened with an area already chosen, the round menu opens at once: its frames
            // start now, not at the first movement of the mouse)
            if h.ov.animating() && !h.ticking {
                super::start_timer(super::Timer::OverlayFrame, 0.015);
                h.ticking = true;
            }
        }
    });
    // `SKYSHOT_BENCH=file` appends how long each step of opening took.
    if let Some(f) = std::env::var_os("SKYSHOT_BENCH") {
        use std::io::Write;
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
        if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = writeln!(out, "capture {:.1}  first frame {:.1}  shown {:.1}  (ms, running total)", ms(t_capture), ms(t_compose), ms(t0.elapsed()));
        }
    }
}

/// Opens the overlay on a picture captured earlier, to mark it up again (ui/laid.rs): it lies
/// over the screen, in the middle of the visible part of the screen the pointer is on (without
/// the menu bar and the Dock), selected, with the menu open on it. False when it did not open;
/// nothing is said then (`try_open_picture` says why, for the one who asked to say it).
pub fn open_picture(img: output::Image) -> bool {
    try_open_picture(img).is_ok()
}

/// Whether the overlay can open now: not while it is open, nor while a recording or a page is
/// being taken, nor without leave to see the screen. Asked before whatever opens it steps
/// aside, so that a refusal changes nothing on the screen (src/mac/markup.rs).
pub fn can_open() -> Result<(), super::markup::Refused> {
    use super::markup::Refused;
    if is_open() || super::rec::active() || super::scroll::active() {
        return Err(Refused::Busy);
    }
    // (no question of its own here, unlike a capture: the one who asked says it, once)
    if !capture::allowed() {
        return Err(Refused::NotAllowed);
    }
    Ok(())
}

/// The same as `open_picture`, and when it did not open: why, and the picture back, untouched,
/// for whatever it came from to keep (the history, a card, a pin: each stays for another try).
/// Says nothing itself. The place it is laid in is not an area the user chose: it is never kept
/// as the last area nor as the last capture (`close`, `remember_shot`).
pub fn try_open_picture(img: output::Image) -> Result<(), (super::markup::Refused, output::Image)> {
    use super::markup::Refused;
    if img.w == 0 || img.h == 0 {
        return Err((Refused::Empty, img));
    }
    if let Err(why) = can_open() {
        return Err((why, img));
    }
    // (a cancelled capture still fading away goes at once)
    end_leave();
    crate::ui::anim::set_reduced(super::settings::reduce_motion());
    let cfg = config::get();
    // The screen the pointer is on, as it is (never with the pointer drawn in it: it was on the
    // window the picture came from, not on what is to be marked up).
    let (mx, my) = capture::mouse();
    let Some(screen) = capture::screen_at(mx, my) else { return Err((Refused::Screen, img)) };
    let Some((w, h, px)) = capture::capture_points(screen.x, screen.y, screen.w, screen.h) else { return Err((Refused::Screen, img)) };
    let shot = Shot { x: 0, y: 0, w, h, px };
    let screen = Screen { scale: w as f64 / screen.w, ..screen };
    let k = screen.scale;
    output::PNG_SCALE.store((k * 100.0).round() as u32, std::sync::atomic::Ordering::Relaxed);
    let bounds = R { l: 0, t: 0, r: shot.w, b: shot.h };
    // (the visible part of that screen, in the shot's pixels: the picture lies in its middle)
    let (vx, vy, vw, vh) = screen.visible;
    let px_of = |v: f64| (v * k).round() as i32;
    let area = R { l: px_of(vx - screen.x), t: px_of(vy - screen.y), r: px_of(vx + vw - screen.x), b: px_of(vy + vh - screen.y) };
    let Some(mut surface) = Surface::new(Kind::Overlay(0), screen.x, screen.y, screen.w, screen.h, k, LEVEL_OVERLAY, true, true) else { return Err((Refused::Window, img)) };
    let pane_rect = R { l: 0, t: 0, r: surface.w, b: surface.h };
    let found = windows_on_screens((screen.x, screen.y), k, &[pane_rect], &[surface.number()], bounds);
    let wins = found.iter().map(|w| w.0).collect();
    WIN_NUMBERS.with(|n| *n.borrow_mut() = found.into_iter().filter_map(|(r, n)| Some((r, n?))).collect());
    let scale = k as f32;
    let mut ov = Overlay::with_picture(shot, img, area, scale, wins, vec![bounds], cfg.arrow_color, cfg.arrow_width.clamp(1.0, crate::ui::overlay::SIZE_MAX));
    ov.animate = true;
    let mut frame = vec![0u8; bounds.w() as usize * bounds.h() as usize * 4];
    ov.compose(&mut frame, bounds);
    ov.prev_ext = ov.extent();
    copy_canvas_rect_to_pane(&frame, bounds.w(), pane_rect, pane_rect, &mut surface.buf, surface.w, surface.h);
    let before: Option<Retained<AnyObject>> = unsafe {
        let ws: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        msg_send![&*ws, frontmostApplication]
    };
    let cross = cross_cursor(scale);
    let panes = vec![OverlayPane { screen, rect: pane_rect, surface }];
    OV.with(|o| {
        *o.borrow_mut() = Some(Host {
            panes,
            frame,
            origin: (screen.x, screen.y),
            scale: k,
            vw: bounds.w(),
            active_idx: 0,
            frame_dirty: false,
            ov,
            wheel: 0.0,
            before,
            cross,
            dropper: None,
            ticking: false,
            held: false,
            count: None,
            leaving: false,
        });
    });
    OV.with(|o| {
        if let Some(h) = o.borrow_mut().as_mut() {
            h.show_all(true);
            h.set_cursor();
            // (the menu opens on the picture at once: its frames start now)
            if h.ov.animating() && !h.ticking {
                super::start_timer(super::Timer::OverlayFrame, 0.015);
                h.ticking = true;
            }
        }
    });
    super::log(&format!("overlay: opened on a picture to mark it up, laid at {:?}", OV.with(|o| o.borrow().as_ref().and_then(|h| h.ov.sel))));
    Ok(())
}

/// The app the keyboard goes back to when the overlay closes, when that is not the one that
/// was in front as it opened: the history's own window had the keyboard then, and it is gone.
pub fn give_keys_back_to(app: Option<Retained<AnyObject>>) {
    OV.with(|o| {
        if let Ok(mut g) = o.try_borrow_mut() {
            if let (Some(h), Some(app)) = (g.as_mut(), app) {
                h.before = Some(app);
            }
        }
    });
}

/// The selection cursor (see `cross_pixmap`) as the system's cursor.
fn cross_cursor(scale: f32) -> Option<Retained<AnyObject>> {
    let pix = cross_pixmap(scale)?;
    let n = pix.width() as usize;
    let img = super::surface::image(pix.data(), n, n, scale as f64)?;
    let mid = n as f64 / scale as f64 / 2.0;
    unsafe {
        let cur: Allocated<AnyObject> = msg_send![class!(NSCursor), alloc];
        let cur: Retained<AnyObject> = msg_send![cur, initWithImage: &*img, hotSpot: NSPoint::new(mid, mid)];
        Some(cur)
    }
}

/// The eyedropper of "Pick from screen" (see `overlay::colors::dropper_pixmap`) as the system's cursor,
/// its hot spot at the tip.
fn dropper_cursor(scale: f32) -> Option<Retained<AnyObject>> {
    let (pix, hx, hy) = crate::ui::overlay::colors::dropper_pixmap(scale)?;
    let (w, h) = (pix.width() as usize, pix.height() as usize);
    let img = super::surface::image(pix.data(), w, h, scale as f64)?;
    unsafe {
        let cur: Allocated<AnyObject> = msg_send![class!(NSCursor), alloc];
        let cur: Retained<AnyObject> = msg_send![cur, initWithImage: &*img, hotSpot: NSPoint::new(hx as f64 / scale as f64, hy as f64 / scale as f64)];
        Some(cur)
    }
}

thread_local! {
    /// The windows under the overlay whose corners are all on its screen, with their numbers:
    /// a window picked by a click is asked how round its corners are when it goes out with its
    /// shadow (`round_picked`). A window cut by the screen's edge goes out square.
    static WIN_NUMBERS: RefCell<Vec<(R, u32)>> = const { RefCell::new(Vec::new()) };
}

/// The ordinary windows across the captured screens, front to back, as rectangles in the
/// virtual overlay's pixels, each with its window number when whole on the desktop.
fn windows_on_screens(origin: (f64, f64), scale: f64, pane_rects: &[R], own_numbers: &[isize], bounds: R) -> Vec<(R, Option<u32>)> {
    let mut out = Vec::new();
    unsafe {
        // On screen only, without the desktop's own elements.
        let list = CGWindowListCopyWindowInfo(1 | 16, 0);
        if list.is_null() {
            return out;
        }
        let num = |d: Ref, key: Ref| -> Option<f64> {
            let n = CFDictionaryGetValue(d, key);
            let mut v = 0f64;
            (!n.is_null() && CFNumberGetValue(n, 13 /* double */, &mut v as *mut f64 as *mut _)).then_some(v)
        };
        for i in 0..CFArrayGetCount(list) {
            let d = CFArrayGetValueAtIndex(list, i);
            let win_num = num(d, kCGWindowNumber);
            // Layer 0 holds the apps' windows; the menu bar, the Dock and the like are above.
            if num(d, kCGWindowLayer) != Some(0.0)
                || num(d, kCGWindowAlpha).unwrap_or(1.0) < 0.05
                || win_num.is_some_and(|n| own_numbers.iter().any(|&own| n == own as f64))
            {
                continue;
            }
            let mut rc = NSRect::ZERO;
            let b = CFDictionaryGetValue(d, kCGWindowBounds);
            if b.is_null() || !CGRectMakeWithDictionaryRepresentation(b, &mut rc) {
                continue;
            }
            let whole = R {
                l: ((rc.origin.x - origin.0) * scale).round() as i32,
                t: ((rc.origin.y - origin.1) * scale).round() as i32,
                r: ((rc.origin.x + rc.size.width - origin.0) * scale).round() as i32,
                b: ((rc.origin.y + rc.size.height - origin.1) * scale).round() as i32,
            };
            let hits: Vec<&R> = pane_rects.iter().filter(|pr| whole.l < pr.r && whole.r > pr.l && whole.t < pr.b && whole.b > pr.t).collect();
            let Some(clip) = (if hits.len() == 1 { hits.first().copied().copied() } else if hits.len() > 1 { Some(bounds) } else { None }) else {
                continue;
            };
            let r = R { l: whole.l.clamp(clip.l, clip.r), t: whole.t.clamp(clip.t, clip.b), r: whole.r.clamp(clip.l, clip.r), b: whole.b.clamp(clip.t, clip.b) };
            if r.w() as f64 >= 40.0 * scale && r.h() as f64 >= 40.0 * scale {
                // (a window that fills its screen, in a full screen space, has square corners)
                let number = win_num.filter(|_| r == whole && !pane_rects.contains(&r)).map(|n| n as u32);
                out.push((r, number));
            }
        }
        CFRelease(list);
    }
    out
}

impl Host {
    fn active_pane(&self) -> Option<&OverlayPane> {
        self.panes.get(self.active_idx).or_else(|| self.panes.first())
    }

    fn pane_idx_at(&self, cx: i32, cy: i32) -> Option<usize> {
        self.panes.iter().position(|p| p.rect.has(cx, cy))
    }

    fn pane_at_canvas(&self, cx: i32, cy: i32) -> Option<&OverlayPane> {
        self.pane_idx_at(cx, cy).and_then(|i| self.panes.get(i)).or_else(|| self.active_pane())
    }

    fn canvas_to_points(&self, x: i32, y: i32) -> (f64, f64) {
        (self.origin.0 + x as f64 / self.scale, self.origin.1 + y as f64 / self.scale)
    }

    fn points_to_canvas(&self, x: f64, y: f64) -> (i32, i32) {
        (((x - self.origin.0) * self.scale).round() as i32, ((y - self.origin.1) * self.scale).round() as i32)
    }

    fn sync_panes_rect(&mut self, dirty_canvas: R) {
        for p in &mut self.panes {
            copy_canvas_rect_to_pane(&self.frame, self.vw, p.rect, dirty_canvas, &mut p.surface.buf, p.surface.w, p.surface.h);
        }
    }

    fn invalidate_all(&self) {
        for p in &self.panes {
            p.surface.invalidate(None);
        }
    }

    fn allow_keys(&self, on: bool) {
        for p in &self.panes {
            p.surface.allow_keys(on);
        }
    }

    fn show_all(&self, key: bool) {
        let active = if self.active_idx < self.panes.len() { self.active_idx } else { 0 };
        for (i, p) in self.panes.iter().enumerate() {
            if i != active {
                p.surface.show(false);
            }
        }
        if let Some(p) = self.panes.get(active) {
            p.surface.show(key);
        }
    }

    fn any_key_window(&self) -> bool {
        self.panes.iter().any(|p| unsafe { msg_send![&*p.surface.win, isKeyWindow] })
    }

    /// Tells the system which part needs painting after the overlay changed.
    fn invalidate(&mut self) {
        if let Some(d) = self.ov.take_inval() {
            self.frame_dirty = true;
            for p in &self.panes {
                let cl = d.l.max(p.rect.l);
                let ct = d.t.max(p.rect.t);
                let cr = d.r.min(p.rect.r);
                let cb = d.b.min(p.rect.b);
                if cr > cl && cb > ct {
                    p.surface.invalidate(Some((cl - p.rect.l, ct - p.rect.t, cr - p.rect.l, cb - p.rect.t)));
                }
            }
        }
    }

    fn set_cursor(&mut self) {
        let c = self.ov.cursor();
        if c == Cursor::Dropper && self.dropper.is_none() {
            self.dropper = dropper_cursor(self.ov.scale);
        }
        unsafe {
            let cur: Retained<AnyObject> = match c {
                // (the eyedropper of "Pick from screen"; the cross stands in if it cannot be made)
                Cursor::Dropper if self.dropper.is_some() => self.dropper.clone().unwrap(),
                Cursor::Cross | Cursor::Dropper => match &self.cross {
                    Some(c) => c.clone(),
                    None => msg_send![class!(NSCursor), crosshairCursor],
                },
                Cursor::Arrow => msg_send![class!(NSCursor), arrowCursor],
                Cursor::Hand => msg_send![class!(NSCursor), pointingHandCursor],
                Cursor::Move => msg_send![class!(NSCursor), openHandCursor],
                Cursor::IBeam => msg_send![class!(NSCursor), IBeamCursor],
                Cursor::SizeWE => msg_send![class!(NSCursor), resizeLeftRightCursor],
                Cursor::SizeNS => msg_send![class!(NSCursor), resizeUpDownCursor],
                // (from a corner of a frame, both ways: the two diagonal arrows)
                Cursor::SizeNWSE => msg_send![class!(NSCursor), frameResizeCursorFromPosition: 3usize, inDirections: 3usize],
                Cursor::SizeNESW => msg_send![class!(NSCursor), frameResizeCursorFromPosition: 9usize, inDirections: 3usize],
            };
            let _: () = msg_send![&*cur, set];
        }
    }

    fn key(&mut self, k: &KeyEv) -> Action {
        let typing = self.ov.typing.is_some();
        let key = match k.code {
            53 => Key::Esc,
            36 | 76 => Key::Enter,
            123 => Key::Left,
            124 => Key::Right,
            125 => Key::Down,
            126 => Key::Up,
            // (on a Mac the key that deletes is the backspace key)
            51 | 117 => Key::Delete,
            _ => match k.plain.chars().next().map(|c| c.to_ascii_uppercase()) {
                Some(c) if c.is_ascii_uppercase() => Key::Letter(c as u8),
                _ => Key::Other,
            },
        };
        let a = self.ov.key_down(key, k.cmd, k.shift);
        if typing && !k.cmd && !k.ctrl {
            if k.code == 51 {
                self.ov.type_char(8);
            } else if !matches!(key, Key::Esc | Key::Enter | Key::Left | Key::Right | Key::Up | Key::Down | Key::Delete) {
                // (the function keys type characters from a private range: not text)
                for c in k.chars.chars().filter(|c| !('\u{f700}'..='\u{f8ff}').contains(c)) {
                    self.ov.type_char(c as u32);
                }
            }
        }
        a
    }

    fn handle(&mut self, pane_idx: usize, ev: Ev) -> Action {
        // (Shift held while dragging keeps a mark straight or even: the overlay is told before
        // each movement of the mouse, and again when Shift alone is pressed or let go)
        if matches!(ev, Ev::MouseDown(..) | Ev::MouseMove(..) | Ev::MouseUp(..)) {
            self.ov.shift = shift_held();
        }
        // (Cmd held as the left button goes down: the area dragged is copied at once)
        if matches!(ev, Ev::MouseDown(..)) {
            self.ov.cmd = cmd_held();
            // (Option held: a new area is drawn by hand around what is wanted)
            self.ov.alt = opt_held();
        }
        match ev {
            Ev::MouseDown(..) | Ev::MiddleDown(..) => self.held = true,
            Ev::MouseUp(..) | Ev::MiddleUp(..) => self.held = false,
            _ => {}
        }
        let (ox, oy) = self.panes.get(pane_idx).map(|p| (p.rect.l, p.rect.t)).unwrap_or((0, 0));
        let map_pt = |x: i32, y: i32| (x + ox, y + oy);
        let a = match ev {
            Ev::Draw(dirty) => {
                let t0 = std::time::Instant::now();
                if self.frame_dirty {
                    let dirty_canvas = self.ov.dirty();
                    self.ov.update_frame(&mut self.frame);
                    self.frame_dirty = false;
                    if let Some(dc) = dirty_canvas {
                        self.sync_panes_rect(dc);
                    }
                }
                if let Some(p) = self.panes.get_mut(pane_idx) {
                    let s = p.surface.scale;
                    let dc = R {
                        l: p.rect.l + (dirty.origin.x * s).floor() as i32,
                        t: p.rect.t + (dirty.origin.y * s).floor() as i32,
                        r: p.rect.l + ((dirty.origin.x + dirty.size.width) * s).ceil() as i32,
                        b: p.rect.t + ((dirty.origin.y + dirty.size.height) * s).ceil() as i32,
                    };
                    copy_canvas_rect_to_pane(&self.frame, self.vw, p.rect, dc, &mut p.surface.buf, p.surface.w, p.surface.h);
                    p.surface.blit(dirty);
                }
                DRAWS.with(|d| d.borrow_mut().push((t0, t0.elapsed().as_secs_f32() * 1000.0)));
                return Action::None;
            }
            Ev::MouseDown(x, y) => {
                let (cx, cy) = map_pt(x, y);
                self.active_idx = self.pane_idx_at(cx, cy).unwrap_or(pane_idx);
                self.ov.lbutton_down(cx, cy);
                Action::None
            }
            Ev::MouseMove(x, y) => {
                let (cx, cy) = map_pt(x, y);
                self.active_idx = self.pane_idx_at(cx, cy).unwrap_or(pane_idx);
                self.ov.mouse_move(cx, cy);
                Action::None
            }
            Ev::MouseUp(x, y) => {
                let (cx, cy) = map_pt(x, y);
                self.ov.lbutton_up(cx, cy)
            }
            Ev::RightUp(x, y) => {
                let (cx, cy) = map_pt(x, y);
                self.active_idx = self.pane_idx_at(cx, cy).unwrap_or(pane_idx);
                self.ov.rbutton_up(cx, cy)
            }
            Ev::Wheel(dy, precise) => {
                // A wheel's notch is one step; a trackpad's fine movement adds up to steps.
                self.wheel += if precise { dy / 12.0 } else { dy.signum() };
                while self.wheel.abs() >= 1.0 {
                    self.ov.wheel(self.wheel > 0.0);
                    self.wheel -= self.wheel.signum();
                }
                Action::None
            }
            // (a pinch does nothing here: the wheel already sizes the tool)
            Ev::Magnify(_) => Action::None,
            Ev::Key(k) => self.key(&k),
            Ev::Flags(shift) => {
                if shift != self.ov.shift {
                    self.ov.shift = shift;
                    let (x, y) = self.ov.mouse;
                    self.ov.mouse_move(x, y);
                }
                Action::None
            }
            Ev::MiddleDown(x, y) => {
                let (cx, cy) = map_pt(x, y);
                self.active_idx = self.pane_idx_at(cx, cy).unwrap_or(pane_idx);
                self.ov.mbutton_down(cx, cy);
                Action::None
            }
            Ev::MiddleUp(x, y) => {
                let (cx, cy) = map_pt(x, y);
                self.ov.mbutton_up(cx, cy)
            }
            // (another program took the keyboard and the mouse while a button was down: the
            // end of the drag will never come here, so it is given up)
            Ev::ResignKey if self.held && !self.any_key_window() => {
                self.held = false;
                self.ov.drag_lost();
                Action::None
            }
            // (each overlay window covers one screen, taken once at canvas scale: it stays as opened)
            Ev::Exited | Ev::ResignKey | Ev::Rescale(_) => Action::None,
        };
        self.invalidate();
        // (while the screen is live under a countdown, or the window leaves, the pointer is
        // the other app's)
        if !self.leaving && !self.ov.count_live() {
            self.set_cursor();
        }
        if self.ov.animating() && !self.ticking {
            super::start_timer(super::Timer::OverlayFrame, 0.015);
            self.ticking = true;
        }
        a
    }
}

/// Whether Shift is held now.
fn shift_held() -> bool {
    let flags: usize = unsafe { msg_send![class!(NSEvent), modifierFlags] };
    flags & (1 << 17) != 0
}

/// Whether Option is held now.
fn opt_held() -> bool {
    let flags: usize = unsafe { msg_send![class!(NSEvent), modifierFlags] };
    flags & (1 << 19) != 0
}

/// Whether Cmd is held now.
fn cmd_held() -> bool {
    let flags: usize = unsafe { msg_send![class!(NSEvent), modifierFlags] };
    flags & (1 << 20) != 0
}

/// One frame while something moves (the toolbar glides, a countdown runs, a cancelled
/// capture leaves); the last one puts it in its place and stops the timer. What a countdown or
/// a leaving asks for is done once the overlay is no longer held: at zero of a delayed
/// recording the recording, and the close once a cancelled capture has left.
pub fn frame() {
    let act = OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return Action::None };
        let Some(h) = g.as_mut() else {
            super::stop_timer(super::Timer::OverlayFrame);
            return Action::None;
        };
        let more = h.ov.animating();
        h.ov.tick();
        let act = if h.leaving { h.leave_frame() } else { h.count_frame() };
        h.invalidate();
        if !more && !h.leaving && h.count.is_none() {
            super::stop_timer(super::Timer::OverlayFrame);
            h.ticking = false;
        }
        act
    });
    perform(act);
}

/// An event of a countdown's window (`Kind::Count`, 0 its shape): its picture drawn, or a
/// click on its shape, which cancels the countdown, and the overlay is back over the old
/// picture.
pub fn count_event(i: u8, ev: Ev) {
    if let Ev::Draw(dirty) = ev {
        OV.with(|o| {
            if let Ok(g) = o.try_borrow() {
                if let Some(p) = g.as_ref().and_then(|h| h.count.as_ref()).and_then(|c| c.panes.get(i as usize)) {
                    p.blit(dirty);
                }
            }
        });
        return;
    }
    let Ev::MouseUp(x, y) = ev else { return };
    if i != 0 {
        return;
    }
    OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return };
        let Some(h) = g.as_mut() else { return };
        let Some(at) = h.count.as_ref().and_then(|c| c.panes.first()).and_then(|p| p.at) else { return };
        if h.ov.count_click(at.l + x, at.t + y) {
            super::log("countdown: cancelled by a click on it");
            h.count_restore();
        }
    });
}

impl Host {
    /// Sets how solid the overlay's windows are, 0 to 1.
    fn set_alpha(&self, a: f32) {
        let val = a.clamp(0.0, 1.0) as f64;
        for p in &self.panes {
            unsafe {
                let _: () = msg_send![&*p.surface.win, setAlphaValue: val];
            }
        }
    }

    /// Whether the overlay's windows let the mouse through to what is under them.
    fn pass_mouse(&self, through: bool) {
        for p in &self.panes {
            unsafe {
                let _: () = msg_send![&*p.surface.win, setIgnoresMouseEvents: through];
            }
        }
    }

    /// The overlay's windows give up the keyboard and may not take it back by themselves: the app
    /// that had it before the overlay opened has it again (or, when that was Skyshot itself or
    /// is not known, whatever macOS gives it to).
    fn give_keys_away(&mut self) {
        self.held = false;
        self.allow_keys(false);
        unsafe {
            let me: Retained<AnyObject> = msg_send![class!(NSRunningApplication), currentApplication];
            let other = self.before.as_ref().filter(|b| {
                let same: bool = msg_send![&***b, isEqual: &*me];
                !same
            });
            match other {
                Some(app) => {
                    let _: bool = msg_send![&**app, activateWithOptions: 0usize];
                }
                None => {
                    let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
                    let _: () = msg_send![&*app, deactivate];
                }
            }
            let arrow: Retained<AnyObject> = msg_send![class!(NSCursor), arrowCursor];
            let _: () = msg_send![&*arrow, set];
        }
    }

    /// The frames go on (`frame`) while something moves.
    fn keep_ticking(&mut self) {
        if !self.ticking {
            super::start_timer(super::Timer::OverlayFrame, 0.015);
            self.ticking = true;
        }
    }

    /// A countdown has begun: its windows are made, and the overlay's own windows start to
    /// fade away, let the mouse through and give the keyboard back: the screens are live.
    fn count_open(&mut self) {
        if self.ov.count.is_none() || self.count.is_some() {
            return;
        }
        let k = self.scale;
        let panes = (0..5u8).map(|i| super::count::Pane::new(i, k, true)).collect();
        self.count = Some(CountWin { panes, hidden: false });
        self.pass_mouse(true);
        self.give_keys_away();
        self.invalidate_all();
        self.count_show();
        self.keep_ticking();
    }

    /// The overlay's windows are back, with the keyboard: over the new picture, or the old one
    /// after a cancel.
    fn count_restore(&mut self) {
        self.set_alpha(self.ov.count_veil());
        self.pass_mouse(false);
        self.allow_keys(true);
        // (on the screens again if they were taken off, in front, and with the keyboard)
        self.show_all(true);
        self.invalidate_all();
        if let Some(c) = self.count.as_mut() {
            c.hidden = false;
            if let Some(p) = c.panes.first_mut() {
                p.pass(true);
            }
        }
        self.set_cursor();
    }

    /// The countdown is over: its windows go, and the overlay's are as they always are.
    fn count_close(&mut self) {
        let Some(c) = self.count.take() else { return };
        drop(c);
        self.set_alpha(1.0);
        self.pass_mouse(false);
        self.allow_keys(true);
        self.invalidate_all();
    }

    /// Shows this frame of the countdown: how far the overlay's windows have faded, the shape
    /// (which takes a click only while the pointer is on it) and the area's edges.
    fn count_show(&mut self) {
        let Host { ov, count, panes, origin, scale, .. } = self;
        let Some(c) = count.as_mut() else { return };
        let (veil, live) = (ov.count_veil(), ov.count_live());
        let alpha = veil.clamp(0.0, 1.0) as f64;
        unsafe {
            for p in panes.iter() {
                let _: () = msg_send![&*p.surface.win, setAlphaValue: alpha];
                if live && veil <= 0.004 && !c.hidden {
                    let _: () = msg_send![&*p.surface.win, orderOut: std::ptr::null::<AnyObject>()];
                }
            }
            if live && veil <= 0.004 && !c.hidden {
                c.hidden = true;
            }
        }
        // (the countdown's window hears no movement while the mouse goes through it: where
        // the pointer is is asked every frame)
        let (mx, my) = capture::mouse();
        let k = *scale;
        let (px, py) = (((mx - origin.0) * k).round() as i32, ((my - origin.1) * k).round() as i32);
        ov.count_point(px, py);
        let hot = ov.count_hot().map(|r| r.has(px, py)).unwrap_or(false);
        let Some((main, strips)) = c.panes.split_first_mut() else { return };
        main.pass(!hot);
        match ov.count_pane() {
            Some(r) => main.show_at(*origin, k, r, |buf| ov.count_paint(buf)),
            None => main.hide(),
        }
        match ov.count_strips() {
            Some(rs) => {
                for (i, (r, p)) in rs.into_iter().zip(strips.iter_mut()).enumerate() {
                    p.show_at(*origin, k, r, |buf| ov.count_paint_strip(i, buf));
                }
            }
            None => strips.iter_mut().for_each(|p| p.hide()),
        }
    }

    /// All screens as they are now, without any of Skyshot's overlay windows (each pane's own
    /// is left out for that moment), and the windows across them: for an area taken again.
    fn take_again(&self) -> Option<(Shot, (Vec<R>, Vec<(R, f32)>))> {
        let own_numbers: Vec<isize> = self.panes.iter().map(|p| p.surface.number()).collect();
        for &n in &own_numbers {
            capture::keep_out(n as u32, true);
        }
        let grabbed = grab_all_screens();
        for &n in &own_numbers {
            capture::keep_out(n as u32, false);
        }
        let (shot, layout, _) = grabbed?;
        let found = windows_on_screens(layout.origin, layout.scale, &layout.rects, &own_numbers, R { l: 0, t: 0, r: shot.w, b: shot.h });
        let wins = found.iter().map(|w| w.0).collect();
        WIN_NUMBERS.with(|n| *n.borrow_mut() = found.into_iter().filter_map(|(r, n)| Some((r, n?))).collect());
        // (how round a picked window's corners are is asked of it again when it goes out:
        // `round_picked`)
        Some((shot, (wins, Vec::new())))
    }

    /// The new picture is in the overlay: drawn whole into all pane windows.
    fn show_retaken(&mut self) {
        let bounds = self.ov.bounds();
        self.ov.compose(&mut self.frame, bounds);
        self.ov.prev_ext = self.ov.extent();
        self.frame_dirty = false;
        self.sync_panes_rect(bounds);
        self.invalidate_all();
        RETAKES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// One frame of a countdown. What it returns is done once the overlay is no longer held:
    /// at zero of a delayed recording, the recording. At zero of a delayed capture the menu
    /// grows back over the new picture, and nothing more happens by itself.
    fn count_frame(&mut self) -> Action {
        use crate::ui::overlay::count::Step;
        if self.count.is_none() {
            return Action::None;
        }
        // (Esc does not cancel, as on Windows: the screen is live and the keys are the other
        // app's while it counts, and Esc there closes a menu opened for the picture; a click on
        // the countdown cancels)
        match self.ov.count_tick() {
            Step::Run => self.count_show(),
            Step::Idle | Step::Done => self.count_close(),
            Step::Shoot => {
                // Zero: nothing of Skyshot is on the screen, and the screen is taken again.
                if let Some(c) = self.count.as_mut() {
                    c.panes.iter_mut().for_each(|p| p.hide());
                }
                let (shot, wins) = match self.take_again() {
                    Some((s, w)) => (Some(s), Some(w)),
                    None => (None, None),
                };
                if !self.ov.count_shot_with(shot, wins) {
                    // (no picture, or one of another size: the old picture, the area and the
                    // marks are kept, the menu grows back over them, and a note says so)
                    self.count_restore();
                    self.count_show();
                    let (t, l) = crate::ui::overlay::count::RETAKE_FAILED;
                    crate::sound::play(crate::sound::Sound::Error);
                    crate::notify(t, l);
                    return Action::None;
                }
                self.show_retaken();
                // The menu grows back over the new picture (`Phase::Back`), as after a cancel,
                // and the shutter says it was taken: nothing is saved or copied, the user goes
                // on from there.
                self.count_restore();
                self.count_show();
                crate::sound::play(crate::sound::Sound::Shutter);
            }
            Step::Start(act) => {
                let (origin, k) = (self.origin, self.scale);
                HANDOFF.with(|h| h.set(self.ov.count_handoff().map(|f| (f, (origin.0 + (f.x - self.ov.shot.x) as f64 / k, origin.1 + (f.y - self.ov.shot.y) as f64 / k)))));
                let ov = &self.ov;
                let screen = ov
                    .sel
                    .and_then(|s| self.pane_at_canvas((s.l + s.r) / 2, (s.t + s.b) / 2))
                    .or_else(|| self.active_pane())
                    .map(|p| p.screen.id)
                    .unwrap_or(0);
                AGAIN.with(|a| a.set(ov.sel.map(|area| Again { area, screen, kind: ov.ring_kind, video: ov.video })));
                self.count = None;
                return act;
            }
        }
        Action::None
    }

    /// The capture was cancelled: the window fades away while the overlay folds its menu back
    /// (`Overlay::leave`). From now on it lets the mouse through to what is under it, hears
    /// nothing, and the app that had the keyboard before has it back. False: nothing moves
    /// (less motion asked for, a countdown), and it closes at once.
    fn leave(&mut self) -> bool {
        if self.count.is_some() || !self.ov.leave() {
            return false;
        }
        self.leaving = true;
        keep(&self.ov);
        self.pass_mouse(true);
        self.give_keys_away();
        self.keep_ticking();
        true
    }

    /// One frame of leaving: how much of the window shows now. `Action::Close` once it has
    /// left.
    fn leave_frame(&mut self) -> Action {
        self.pass_mouse(true);
        if self.any_key_window() {
            self.give_keys_away();
        }
        self.set_alpha(self.ov.leave_veil());
        if self.ov.left() {
            Action::Close
        } else {
            Action::None
        }
    }
}

/// A capture was cancelled (`Action::Close`): its window fades away while the menu folds back
/// (`Overlay::leave`, `Host::leave`), and goes when that is done; at once where nothing moves
/// (less motion asked for, a countdown).
fn cancel() {
    // (Some(false): it is on its way out, and the frames go on until it has left)
    let staying = OV.with(|o| o.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(|h| if h.leaving { !h.ov.left() } else { h.leave() })));
    if staying != Some(true) {
        close();
    }
}

/// Ends the fading away of a cancelled capture at once: its window goes, and the screen has
/// had a moment to be drawn without it, so that a picture taken next has nothing of it (a new
/// capture was asked for: every way to take one calls this first).
pub fn end_leave() {
    let leaving = OV.with(|o| o.try_borrow().map(|g| g.as_ref().is_some_and(|h| h.leaving)).unwrap_or(false));
    if leaving {
        close();
        unsafe {
            let _: () = msg_send![class!(CATransaction), flush];
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

/// Keeps what the next capture starts from: the colour, the size and the area.
fn keep(ov: &Overlay) {
    // (the place of a picture marked up again is not an area the user chose: `open_picture`)
    let (color, width, rect) = (ov.color, ov.width, ov.sel.filter(|_| ov.laid.is_none()).map(|s| [s.l, s.t, s.r, s.b]));
    config::update(|c| {
        c.arrow_color = color;
        c.arrow_width = width;
        if rect.is_some() {
            c.last_rect = rect;
        }
    });
}

/// An event of one of the overlay's pane windows (`pane_idx`).
pub fn event(pane_idx: usize, ev: Ev) {
    let mic = config::get().rec_mic;
    let act = OV.with(|o| match o.try_borrow_mut() {
        Ok(mut g) => g.as_mut().map(|h| h.handle(pane_idx, ev)),
        Err(_) => None,
    });
    // (the microphone turned on from its chip beside Record's seconds: macOS asks for it now,
    // as from Settings, not in the middle of the recording)
    if !mic && config::get().rec_mic {
        super::audio::ask_microphone();
    }
    if let Some(a) = act {
        perform(a);
    }
}

/// Takes the overlay off the screen and remembers its settings. Returns what it held.
fn close() -> Option<Host> {
    let mut host = OV.with(|o| o.try_borrow_mut().ok().and_then(|mut g| g.take()))?;
    // (a text reading still under way belongs to this picture, not to the next)
    OCR_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    super::stop_timer(super::Timer::OverlayFrame);
    keep(&host.ov);
    // (a countdown's windows go with it)
    host.count = None;
    for p in &host.panes {
        p.surface.close();
    }
    unsafe {
        let arrow: Retained<AnyObject> = msg_send![class!(NSCursor), arrowCursor];
        let _: () = msg_send![&*arrow, set];
        // The keyboard goes back to the app that had it (one that left gave it back as it
        // began to leave, and the user may have gone on elsewhere since).
        if let Some(app) = host.before.as_ref().filter(|_| !host.leaving) {
            let _: bool = msg_send![&**app, activateWithOptions: 0usize];
        }
    }
    Some(host)
}

fn perform(act: Action) {
    match act {
        Action::None => {}
        Action::Count => OV.with(|o| {
            if let Ok(mut g) = o.try_borrow_mut() {
                if let Some(h) = g.as_mut() {
                    h.count_open();
                }
            }
        }),
        Action::Retake => {
            // "Now" under Delay capture: the screen is taken again without the overlay's window;
            // the area and the marks stay as they are, the menu is back over the new picture
            // and the shutter is heard, as at zero of a countdown. Nothing is saved or copied.
            let taken = OV.with(|o| {
                let Ok(mut g) = o.try_borrow_mut() else { return None };
                let h = g.as_mut()?;
                let ok = match h.take_again() {
                    Some((shot, wins)) => h.ov.retake_with(shot, Some(wins)),
                    None => false,
                };
                if ok {
                    h.show_retaken();
                }
                Some(ok)
            });
            match taken {
                Some(true) => crate::sound::play(crate::sound::Sound::Shutter),
                Some(false) => {
                    // (the old picture, the area and the marks stay; a note says so)
                    let (t, l) = crate::ui::overlay::count::RETAKE_FAILED;
                    crate::sound::play(crate::sound::Sound::Error);
                    crate::notify(t, l);
                }
                None => {}
            }
        }
        // (never asked for on a Mac until its text reading is wired to it: ui::private::FINDS)
        Action::Private => {
            // The text is read from the screen as it was (as for copying text), on the same
            // reading's way; the private details found get a blur each, and the overlay stays
            // open to be checked (`ocr_wait`, with this reading's number in PRIVATE).
            let Some(img) = selected_plain() else { return };
            let sel = selection();
            let gen = OCR_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            PRIVATE.store(gen, std::sync::atomic::Ordering::SeqCst);
            super::log(&format!("private: reading {} x {} px", img.w, img.h));
            std::thread::spawn(move || {
                let read = super::ocr::read(img);
                let mut slot = READ.lock().unwrap_or_else(|e| e.into_inner());
                if OCR_GEN.load(std::sync::atomic::Ordering::SeqCst) == gen {
                    *slot = Some((gen, sel, read));
                }
            });
            READING.store(gen, std::sync::atomic::Ordering::SeqCst);
            super::later(0.05, move || ocr_wait(gen));
        }
        Action::Print => {
            // The selection as it would be copied, with its marks; the overlay goes and
            // Skyshot's print window opens on it (print.rs). (laid on white: paper has no
            // see-through pixels)
            let Some(Made { img, clear, .. }) = made() else { return not_made() };
            let img = if clear { output::on_white(&img) } else { img };
            remember_shot();
            close();
            config::count(config::Counted::Shot);
            crate::sound::play(crate::sound::Sound::Shutter);
            if !super::print::open(img) {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The print window could not be opened.");
            }
        }
        Action::Close => cancel(),
        Action::Record | Action::Gif | Action::Scroll | Action::ScrollHand => {
            // (begun by a countdown: once saved, the overlay comes back over the area)
            let again = AGAIN.with(|a| a.take());
            let from = HANDOFF.with(|h| h.take());
            let Some(host) = close() else { return };
            let Some(s) = host.ov.sel else { return };
            // The selection in points on the virtual desktop.
            let (x, y) = host.canvas_to_points(s.l, s.t);
            let (w, h) = (s.w() as f64 / host.scale, s.h() as f64 / host.scale);
            let k = host
                .pane_at_canvas((s.l + s.r) / 2, (s.t + s.b) / 2)
                .map(|p| p.screen.scale)
                .unwrap_or(host.scale);
            // (the Mac App Store build has no Auto: Whole page is By hand there, by every way
            // it is asked for, and the scroller is left out of it)
            #[cfg(not(feature = "appstore"))]
            let auto = act == Action::Scroll;
            #[cfg(feature = "appstore")]
            let auto = false;
            if auto {
                #[cfg(not(feature = "appstore"))]
                super::scroll::start(x, y, w, h, k);
            } else if act == Action::ScrollHand || act == Action::Scroll {
                super::byhand::start(x, y, w, h, k);
            } else {
                super::rec::start_from(x, y, w, h, k, act == Action::Gif, from);
                if let Some(a) = again {
                    super::rec::come_back(a);
                }
            }
        }
        Action::Copy => {
            // (the overlay stays, with the selection and its marks, until the copy is done)
            // (see-through pixels are kept: a PNG with alpha on the pasteboard)
            let Some(Made { img, clear, k, from, .. }) = made() else { return not_made() };
            // (one picture, shared by the pasteboard's history and the card: not copied)
            let img = std::sync::Arc::new(img);
            let keep = config::get().toasts.then(|| img.clone());
            let copied = if clear { copy_clear(&img, k) } else { copy_out(img, k) };
            if !copied {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The screenshot could not be copied. It is still open: try again.");
                return;
            }
            remember_shot();
            close();
            config::count(config::Counted::Shot);
            crate::sound::play(crate::sound::Sound::Shutter);
            // (the thumbnail of what was copied, in place of a note, flying in from where it was seen)
            if keep.is_some() {
                super::fly::fly_from(from);
            }
            match keep {
                Some(img) if clear => super::thumb::show_clear(img, k, "Copied"),
                Some(img) => super::thumb::show(img, k, "Copied"),
                None => {}
            }
        }
        Action::TextPicked => copy_picked(),
        // The colour under the pointer (#RRGGBB, picked by the magnifier's C): copied as text.
        Action::CopyColor => {
            let Some(hex) = OV.with(|o| o.borrow().as_ref().map(|h| h.ov.picked.clone())).filter(|t| !t.is_empty()) else { return };
            // (a test writes the colour to a file and leaves the clipboard alone)
            if let Some(f) = super::test_env("SKYSHOT_COLOR_OUT") {
                let _ = std::fs::write(f, &hex);
                close();
                return;
            }
            if !super::clip::copy_again(&hex) {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The colour could not be copied. Try again.");
                return;
            }
            // (said by a chip with the colour where the pointer was, once the overlay is gone,
            // as Copy text does: no note, as on Windows)
            let at = close().map(|h| h.canvas_to_points(h.ov.mouse.0, h.ov.mouse.1));
            crate::sound::play(crate::sound::Sound::TextCopied);
            if let Some((x, y)) = at {
                super::signal::chip_at(&hex, x, y);
            }
        }
        Action::Ocr => {
            // The text is read from the screen as it was, without the marks drawn over it, on a
            // thread of its own (the first reading after a start can take a while); the
            // picture stays open until the text is on the clipboard.
            let Some(img) = selected_plain() else {
                super::log("ocr: nothing selected");
                return;
            };
            // (each reading carries its number and the selection it was made of: one that comes
            // back to another selection, or to an overlay opened since, is thrown away)
            let sel = selection();
            let gen = OCR_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            super::log(&format!("ocr: reading {} x {} px", img.w, img.h));
            std::thread::spawn(move || {
                let read = super::ocr::read(img);
                // (looked at under the lock: a request made or a picture closed meanwhile wins)
                let mut slot = READ.lock().unwrap_or_else(|e| e.into_inner());
                if OCR_GEN.load(std::sync::atomic::Ordering::SeqCst) == gen {
                    *slot = Some((gen, sel, read));
                }
            });
            READING.store(gen, std::sync::atomic::Ordering::SeqCst);
            // (this request's own wait: it ends with its answer, or as soon as it is not the
            // latest any more)
            super::later(0.05, move || ocr_wait(gen));
            // (the very first reading on a Mac loads the recognition first: say so if it takes
            // more than a moment)
            super::later(1.0, move || {
                if READING.load(std::sync::atomic::Ordering::SeqCst) == gen {
                    crate::notify("Reading the text…", "The first time takes a little longer.");
                }
            });
        }
        Action::Pin => {
            let Some(Made { img, clear, x, y, k, .. }) = made() else {
                super::log("pin: nothing made");
                return not_made();
            };
            if super::pin::count() >= crate::ui::pin::MAX {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "Pin limit reached. Close a pinned picture and try again.");
                return;
            }
            // (pinned first, then the overlay goes: a picture that could not be pinned is
            // still open) (with its see-through pixels where it has them)
            if !super::pin::open_with(img, x, y, k, clear) {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The picture could not be pinned. It is still open.");
                return;
            }
            remember_shot();
            close();
            crate::sound::play(crate::sound::Sound::Shutter);
            // (the new pin pulses and "Pinned" shows by the pointer, now that the overlay is
            // gone; the shutter is its one sound)
            super::pin::sign_newest("Pinned", true, false);
        }
        Action::Save | Action::SavePdf => {
            // (made before the question where to: a picture too large for its backdrop is said
            // at once, and nothing is asked)
            // (the overlay stays, with the selection and its marks, until the file is written)
            let Some(Made { img, clear, k, from, .. }) = made() else { return not_made() };
            // Straight into the folder chosen in the panel, under the next free number; or
            // where the save dialog says. (Cancelled there: back to the picture, nothing lost.)
            let ext = if act == Action::SavePdf { "pdf" } else { "png" };
            let Some(path) = output::target(false, "Screenshot", ext, 1) else {
                OV.with(|o| {
                    if let Ok(g) = o.try_borrow() {
                        if let Some(h) = g.as_ref() {
                            h.show_all(true);
                        }
                    }
                });
                return;
            };
            // (with this picture's own density, whatever was captured since it was opened; see-
            // through pixels are kept in a PNG, and laid on white in a PDF)
            let pct = (k * 100.0).round() as u32;
            let ok = output::encode_cut_at(&img, ext, clear, pct).map(|d| write_beside(&path, &d)).unwrap_or(false);
            if !ok {
                // (a numbered name reserved for it stays empty: it goes)
                if std::fs::metadata(&path).map(|m| m.len() == 0).unwrap_or(false) {
                    let _ = std::fs::remove_file(&path);
                }
                OV.with(|o| {
                    if let Ok(g) = o.try_borrow() {
                        if let Some(h) = g.as_ref() {
                            h.show_all(true);
                        }
                    }
                });
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The screenshot could not be saved. It is still open: try again or copy it.");
            } else {
                remember_shot();
                close();
                config::count(config::Counted::Shot);
                crate::sound::play(crate::sound::Sound::Shutter);
                if config::get().toasts {
                    super::fly::fly_from(from);
                }
                if config::get().toasts && ext == "png" && clear {
                    super::thumb::show_clear(img, k, "Saved");
                } else if config::get().toasts && ext == "png" {
                    super::thumb::show(img, k, "Saved");
                } else if config::get().toasts {
                    // (a PDF: the same card, its buttons for the file; laid on white, as the
                    // PDF has it)
                    super::thumb::show_pdf(if clear { output::on_white(&img) } else { img }, k, &path);
                }
            }
        }
    }
}

/// The text reading under way (see `Action::Ocr`), and what it found: the reading's number,
/// the selection it was made of, and the words.
/// (the number of the reading under way, 0 when none is)
static READING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static READ: std::sync::Mutex<Option<(u64, Option<[i32; 4]>, super::ocr::Read)>> = std::sync::Mutex::new(None);
/// The number of the latest reading asked for; closing the overlay moves it on, so nothing read
/// before lands on the next picture.
static OCR_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The selection now (left, top, right, bottom), if there is one.
fn selection() -> Option<[i32; 4]> {
    OV.with(|o| o.try_borrow().ok()?.as_ref()?.ov.sel.map(|s| [s.l, s.t, s.r, s.b]))
}

/// Waits on the main thread for the text reading; then copies the text and closes the overlay,
/// or says that nothing was found (the overlay stays then).
/// The number of the reading asked for by "Hide private details" (0: none).
static PRIVATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The private details among the words read get a blur each; the note says how it went.
fn hid_private(read: super::ocr::Read) {
    match read {
        super::ocr::Read::Words(words) => {
            let n = OV.with(|o| {
                let Ok(mut g) = o.try_borrow_mut() else { return 0 };
                let Some(h) = g.as_mut() else { return 0 };
                let n = h.ov.hide_private(&words);
                h.invalidate();
                n
            });
            super::log(&format!("private: {} words read, {n} hidden", words.len()));
            if n > 0 {
                crate::notify(&if n == 1 { "Hid 1 private detail".to_string() } else { format!("Hid {n} private details") }, "Check them. The same button (Cmd+H) shows them again.");
            } else {
                crate::notify("Nothing private found", "No e-mail address, phone number, card number or IBAN was found in the selection.");
            }
        }
        super::ocr::Read::Nothing => crate::notify("Nothing private found", "No text could be read in the selection."),
        super::ocr::Read::Unavailable => { crate::sound::play(crate::sound::Sound::Error); crate::notify("Text cannot be read here", "The text recognition of macOS did not answer. Try again.") }
    }
}

fn ocr_wait(gen: u64) {
    WAITS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let taken = {
        let mut slot = READ.lock().unwrap_or_else(|e| e.into_inner());
        if OCR_GEN.load(std::sync::atomic::Ordering::SeqCst) != gen || !is_open() {
            // (the picture was closed, or a newer reading was asked for: this wait ends, and
            // anything of this request is thrown away; a newer request has its own wait)
            if slot.as_ref().map(|r| r.0 == gen).unwrap_or(false) {
                slot.take();
            }
            None
        } else if slot.as_ref().map(|r| r.0 == gen).unwrap_or(false) {
            Some(slot.take())
        } else {
            Some(None)
        }
    };
    let Some(answer) = taken else {
        let _ = READING.compare_exchange(gen, 0, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst);
        super::log("ocr: a reading no longer wanted: its wait ends");
        return;
    };
    let Some((_, sel, read)) = answer else {
        super::later(0.05, move || ocr_wait(gen));
        return;
    };
    let _ = READING.compare_exchange(gen, 0, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst);
    if sel != selection() {
        super::log("ocr: the selection changed while reading: thrown away");
        return;
    }
    // A reading for "Hide private details": a blur over each private detail found.
    if PRIVATE.load(std::sync::atomic::Ordering::SeqCst) == gen {
        hid_private(read);
        return;
    }
    super::log(&format!("ocr: read: {}", match &read {
        super::ocr::Read::Words(w) => format!("{} words", w.len()),
        super::ocr::Read::Nothing => "nothing".into(),
        super::ocr::Read::Unavailable => "unavailable".into(),
    }));
    match read {
        // The words found are shown on the picture, to be picked with the mouse; Copy (or
        // Enter) copies them (`Action::TextPicked`).
        super::ocr::Read::Words(words) => {
            let shown = OV.with(|o| {
                let Ok(mut g) = o.try_borrow_mut() else { return false };
                let Some(h) = g.as_mut() else { return false };
                let ok = h.ov.set_words(words);
                h.invalidate();
                ok
            });
            if !shown {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("No text found", "Nothing in the selection could be read as text.");
            }
        }
        super::ocr::Read::Nothing => { crate::sound::play(crate::sound::Sound::Error); crate::notify("No text found", "Nothing in the selection could be read as text.") }
        super::ocr::Read::Unavailable => { crate::sound::play(crate::sound::Sound::Error); crate::notify("Text cannot be read here", "The text recognition of macOS did not answer. Try again.") }
    }
}

/// Copies the words picked (all of them when none were) and closes the overlay; the quiet
/// click and a chip "Copied" by the pointer say it was done (no note), as on Windows.
fn copy_picked() {
    let Some(t) = OV.with(|o| o.borrow().as_ref().map(|h| h.ov.picked.clone())).filter(|t| !t.is_empty()) else { return };
    // (a test writes the text to a file and leaves the clipboard alone)
    if let Some(f) = super::test_env("SKYSHOT_OCR_OUT") {
        let _ = std::fs::write(f, &t);
        close();
        return;
    }
    // (the picture stays open until the text is on the clipboard)
    if !super::clip::copy_again(&t) {
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Skyshot", "The text could not be copied. The screenshot is still open: try again.");
        return;
    }
    remember_shot();
    // (where the mouse is, in points on the screen: the chip stands there once the overlay is
    // gone)
    let at = close().map(|h| h.canvas_to_points(h.ov.mouse.0, h.ov.mouse.1));
    crate::sound::play(crate::sound::Sound::TextCopied);
    if let Some((x, y)) = at {
        super::signal::chip_at("Copied", x, y);
    }
}

/// What is selected, without the marks (the screen as it was), as a picture.
fn selected_plain() -> Option<output::Image> {
    OV.with(|o| {
        let g = o.try_borrow().ok()?;
        let h = g.as_ref()?;
        flat(&h.ov, false)
    })
}

/// What goes out of the overlay (copied, saved, pinned, printed), made once (`picture_out`):
/// the picture with its marks, wearing its backdrop or a window's shadow; whether it keeps
/// see-through pixels (`clear`: copied and saved as a PNG with alpha, pinned so, laid on white
/// only for paper and a PDF); where its top-left corner lies on the screen (points); the
/// screen's pixels to the point; and where it was seen on the screen (points), for its card to
/// fly in from: a picture shown smaller flies from there at the size it was seen (`shown_out`),
/// though what goes out keeps its full size.
struct Made {
    img: output::Image,
    clear: bool,
    x: f64,
    y: f64,
    k: f64,
    from: [f64; 4],
}

fn made() -> Option<Made> {
    round_picked();
    OV.with(|o| {
        let g = o.try_borrow().ok()?;
        let h = g.as_ref()?;
        let ov = &h.ov;
        let s = ov.sel?;
        let img = ov.picture_out()?;
        // (a freeform edge makes the picture larger on every side: it stands that much further
        // out; a backdrop's margin and the room for a window's shadow do the same)
        let pad = if ov.backdrop.is_none() && ov.shaped() { ((img.w as i32 - (s.r.min(ov.shot.w) - s.l.max(0))) / 2).max(0) } else { ov.outset() };
        let k = h.scale;
        let (l, t) = (s.l.max(0) - pad, s.t.max(0) - pad);
        let (x, y) = h.canvas_to_points(l, t);
        let from = ov
            .shown_out()
            .map(|r| {
                let (fx, fy) = h.canvas_to_points(r.l, r.t);
                [fx, fy, r.w() as f64 / k, r.h() as f64 / k]
            })
            .unwrap_or([x, y, img.w as f64 / k, img.h as f64 / k]);
        Some(Made { clear: ov.clear(), img, x, y, k, from })
    })
}

/// Nothing was made: there is no picture, or its backdrop would be too large to make. Then the
/// picture stays open as it is, and the second is said.
fn not_made() {
    if OV.with(|o| o.try_borrow().ok().is_some_and(|g| g.as_ref().is_some_and(|h| h.ov.backdrop.is_some() && h.ov.sel.is_some()))) {
        let (t, l) = crate::ui::overlay::backdrop::TOO_LARGE;
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify(t, l);
    }
}

/// The window picked by a click, when it goes out with its shadow: how round its corners are,
/// asked of the window itself the first time (`backdrop::window_round`), for
/// `Overlay::win_shadow`.
fn round_picked() {
    OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return };
        let Some(h) = g.as_mut() else { return };
        let Some(s) = h.ov.sel.filter(|_| h.ov.win_shadow().is_some()) else { return };
        if h.ov.win_round.iter().any(|(r, _)| *r == s) {
            return;
        }
        let number = WIN_NUMBERS.with(|n| n.borrow().iter().find(|(r, _)| *r == s).map(|w| w.1));
        let k = h.pane_at_canvas((s.l + s.r) / 2, (s.t + s.b) / 2).map(|p| p.screen.scale).unwrap_or(h.scale);
        // (a window cut by the screen's edge, or filling it, goes out square)
        let round = number.map(|n| super::backdrop::window_round(n, k)).unwrap_or(0.0);
        h.ov.win_round.push((s, round));
    });
}

/// Puts a picture on the pasteboard as a PNG, and into the clipboard history (and to the other
/// computers when sharing is on). False when the pasteboard did not take it.
///
/// The picture is shared, not copied (`Arc`): the card in the corner shows the same one, as on
/// Windows.
pub fn copy_out(img: impl Into<std::sync::Arc<output::Image>>, k: f64) -> bool {
    let img = img.into();
    // (the PNG says the density this picture was taken at, whatever was captured since)
    let Some(png) = output::encode_png_at(&img, (k * 100.0).round() as u32) else { return false };
    if !output::copy_png(&png) {
        return false;
    }
    // (the thumbnail is made on a thread of its own)
    let share = super::clip::sharing_pictures();
    std::thread::spawn(move || {
        crate::history::add_image(&img, &png, None);
        if share {
            crate::sync::send_picture(png);
        }
    });
    true
}

/// Puts a picture with see-through pixels (a freeform area, a see-through backdrop, a window
/// with its shadow) on the pasteboard as a PNG that keeps them; the same PNG
/// goes into the clipboard history (its thumbnail on white) and to the other computers when
/// sharing is on. False when the pasteboard did not take it.
pub fn copy_clear(img: &output::Image, k: f64) -> bool {
    let Some(png) = output::encode_png_clear_at(img, (k * 100.0).round() as u32) else { return false };
    if !output::copy_png(&png) {
        return false;
    }
    let flat = output::on_white(img);
    let share = super::clip::sharing_pictures();
    std::thread::spawn(move || {
        crate::history::add_image(&flat, &png, None);
        if share {
            crate::sync::send_picture(png);
        }
    });
    true
}

/// A capture was completed (copied, saved, pinned, its text copied): its area and screen are
/// what "Repeat last area" takes again. (A selection closed unused changes nothing.)
fn remember_shot() {
    let Some((rect, display)) = OV.with(|o| {
        let g = o.try_borrow().ok()?;
        let h = g.as_ref()?;
        // (nor is the place of a picture marked up again: "Repeat last area" never takes it)
        let s = h.ov.sel.filter(|_| h.ov.laid.is_none())?;
        let p = h.pane_at_canvas((s.l + s.r) / 2, (s.t + s.b) / 2)?;
        let ratio = p.screen.scale / h.scale;
        let max_w = (p.screen.w * p.screen.scale).round() as i32;
        let max_h = (p.screen.h * p.screen.scale).round() as i32;
        let local = [
            (((s.l - p.rect.l) as f64 * ratio).round() as i32).clamp(0, max_w),
            (((s.t - p.rect.t) as f64 * ratio).round() as i32).clamp(0, max_h),
            (((s.r - p.rect.l) as f64 * ratio).round() as i32).clamp(0, max_w),
            (((s.b - p.rect.t) as f64 * ratio).round() as i32).clamp(0, max_h),
        ];
        (local[2] > local[0] && local[3] > local[1]).then_some((local, p.screen.id))
    }) else {
        return;
    };
    config::update(|c| {
        c.last_shot = Some(rect);
        c.last_shot_display = Some(display);
    });
}

fn selected() -> Option<output::Image> {
    OV.with(|o| {
        let g = o.try_borrow().ok()?;
        let h = g.as_ref()?;
        flat(&h.ov, true)
    })
}

/// The selection as a picture, with its marks or without them; one with see-through pixels (a
/// freeform area, a see-through backdrop, a window with its shadow: `clear`) laid on white, as
/// reading its text and printing it have no use for them.
fn flat(ov: &crate::ui::overlay::Overlay, marks: bool) -> Option<output::Image> {
    let img = ov.picture(marks)?;
    Some(if ov.clear() { output::on_white(&img) } else { img })
}

/// Writes `data` to `path` through a file of its own beside it, which takes the name only once
/// it is whole on the disk: a failed save never leaves half a file under that name.
pub fn write_beside(path: &std::path::Path, data: &[u8]) -> bool {
    use std::io::Write;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.{}.part", crate::sync::proto::hex(&crate::sync::proto::random::<8>())));
    let ok = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).and_then(|mut f| {
        f.write_all(data)?;
        f.sync_all()
    });
    if ok.is_ok() && std::fs::rename(&tmp, path).is_ok() {
        return true;
    }
    let _ = std::fs::remove_file(&tmp);
    false
}

/// For the live test: selects the middle of the screen, draws an arrow in it, and saves what
/// would be copied as a PNG.
/// For the tests (`SKYSHOT_PRIVATE_TEST=picture.png`): that picture laid into the screen's
/// picture at its top left corner and selected, then "Hide private details" (as the button):
/// the log says what was read and hidden; `SKYSHOT_PRIVATE_OUT` gets the selection as it
/// would be copied.
pub fn test_private(pic: &std::path::Path) {
    let Some(img) = std::fs::read(pic).ok().and_then(|d| output::decode_png(&d)) else { return };
    OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return };
        let Some(h) = g.as_mut() else { return };
        h.ov.animate = false;
        let (sw, iw, ih) = (h.ov.shot.w as usize, img.w as usize, img.h as usize);
        for y in 0..ih.min(h.ov.shot.h as usize) {
            for x in 0..iw.min(sw) {
                let (d, s) = ((y * sw + x) * 4, (y * iw + x) * 4);
                h.ov.shot.px[d..d + 4].copy_from_slice(&img.px[s..s + 4]);
            }
        }
        let (r, b) = (iw.min(sw) as i32, ih.min(h.ov.shot.h as usize) as i32);
        h.ov.mouse_move(0, 0);
        h.ov.lbutton_down(0, 0);
        h.ov.mouse_move(r - 1, b - 1);
        h.ov.lbutton_up(r - 1, b - 1);
        h.invalidate();
    });
    perform(Action::Private);
}

/// For the tests: Cmd+H pressed in the overlay, as the keyboard would.
pub fn test_cmd_h() {
    let act = OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return Action::None };
        let Some(h) = g.as_mut() else { return Action::None };
        let a = h.ov.key_down(Key::Letter(b'H'), true, false);
        h.invalidate();
        a
    });
    perform(act);
}

/// For the tests: how many marks the picture has, and the selection as it would be copied
/// written to `out`.
pub fn test_marks(out: Option<&std::path::Path>) -> usize {
    OV.with(|o| {
        let Ok(g) = o.try_borrow() else { return 0 };
        let Some(h) = g.as_ref() else { return 0 };
        let img = h.ov.sel.and_then(|s| output::crop(&h.ov.shot, s.l, s.t, s.r, s.b, &h.ov.marks));
        if let (Some(out), Some(img)) = (out, img) {
            let _ = std::fs::write(out, output::encode_png(&img).unwrap_or_default());
        }
        h.ov.marks.len()
    })
}

pub fn test_select(crop_to: &std::path::Path) {
    OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return };
        let Some(h) = g.as_mut() else { return };
        let (w, hh) = (h.ov.shot.w, h.ov.shot.h);
        let s = R { l: w / 4, t: hh / 4, r: w * 3 / 4, b: hh * 5 / 8 };
        h.ov.lbutton_down(s.l, s.t);
        h.ov.mouse_move(s.r, s.b);
        h.ov.lbutton_up(s.r, s.b);
        h.ov.marks.push(crate::draw::Mark::Arrow(crate::draw::Arrow::new((s.l + 80) as f32, (s.t + 80) as f32, (s.l + 500) as f32, (s.t + 260) as f32, 0xff3b30, 5.0 * h.ov.scale)));
        h.ov.mouse_move(s.l + 100, s.b + 60);
        h.invalidate();
        h.invalidate_all();
        if let Some(img) = output::crop(&h.ov.shot, s.l, s.t, s.r, s.b, &h.ov.marks) {
            let _ = std::fs::write(crop_to, output::encode_png(&img).unwrap_or_default());
        }
    });
}

/// For the ring test: whether the round menu is open, still moving, and given frames; then
/// `key` (Esc) pressed when asked, and what it asked for done.
pub fn test_ring(key: bool) -> (bool, bool, bool) {
    // (Esc as the system sends it, through the active overlay window's own events)
    if key {
        let idx = OV.with(|o| o.borrow().as_ref().map(|h| h.active_idx).unwrap_or(0));
        event(idx, Ev::Key(super::surface::KeyEv { code: 53, chars: "\u{1b}".into(), plain: "\u{1b}".into(), cmd: false, shift: false, ctrl: false, opt: false }));
    }
    OV.with(|o| o.borrow().as_ref().map(|h| (h.ov.ring.is_some(), h.ov.ring.as_ref().map(|r| r.busy()).unwrap_or(false), h.ticking)).unwrap_or((false, false, false)))
}

/// For the live test: whether an area is chosen, then a right-click in the middle of the
/// screen through the window's own events (as the system sends it).
pub fn test_rclick() -> bool {
    let at = OV.with(|o| {
        o.borrow().as_ref().map(|h| {
            let cx = h.ov.bounds().r / 2;
            let cy = h.ov.bounds().b / 2;
            let idx = h.pane_idx_at(cx, cy).unwrap_or(0);
            let (ox, oy) = h.panes.get(idx).map(|p| (p.rect.l, p.rect.t)).unwrap_or((0, 0));
            (h.ov.sel.is_some(), idx, (cx - ox, cy - oy))
        })
    });
    let Some((sel, idx, (x, y))) = at else { return false };
    event(idx, Ev::RightUp(x, y));
    sel
}

/// For the live test: with nothing chosen, a right click on the middle of the first window lit
/// up (`on_window`), or on a point under no window; gives where it was (if such a point was
/// found) and whether an area was chosen before.
pub fn test_rclick_where(on_window: bool) -> Option<((i32, i32), bool)> {
    let at = OV.with(|o| {
        let g = o.borrow();
        let h = g.as_ref()?;
        let b = h.ov.bounds();
        let p = if on_window {
            let r = *h.ov.wins.first()?;
            ((r.l + r.r) / 2, (r.t + r.b) / 2)
        } else {
            let mut found = None;
            'look: for y in (b.t + 8..b.b - 8).step_by(16) {
                for x in (b.l + 8..b.r - 8).step_by(16) {
                    if h.ov.win_at(x, y).is_none() {
                        found = Some((x, y));
                        break 'look;
                    }
                }
            }
            found?
        };
        let idx = h.pane_idx_at(p.0, p.1).unwrap_or(0);
        let (ox, oy) = h.panes.get(idx).map(|pn| (pn.rect.l, pn.rect.t)).unwrap_or((0, 0));
        Some((p, h.ov.sel.is_some(), idx, (p.0 - ox, p.1 - oy)))
    })?;
    event(at.2, Ev::RightUp(at.3 .0, at.3 .1));
    Some((at.0, at.1))
}

/// For the live test: how many windows the overlay can light up.
pub fn test_wins() -> usize {
    OV.with(|o| o.borrow().as_ref().map_or(0, |h| h.ov.wins.len()))
}

/// For the live test: the eyedropper taken out (as "Pick from screen" does), then whether its
/// pointer was made and is the one the overlay asks for.
pub fn test_dropper() -> (bool, bool) {
    OV.with(|o| {
        let mut g = o.borrow_mut();
        let Some(h) = g.as_mut() else { return (false, false) };
        h.ov.palette = false;
        h.ov.dropper = true;
        let (x, y) = (h.ov.bounds().r / 2, h.ov.bounds().b / 2);
        h.ov.mouse_move(x, y);
        h.invalidate();
        h.set_cursor();
        (h.dropper.is_some(), h.ov.cursor() == Cursor::Dropper)
    })
}

thread_local! {
    /// When each picture of the overlay was drawn, and how long drawing it took (ms): for the
    /// live tests' frame rate.
    static DRAWS: RefCell<Vec<(std::time::Instant, f32)>> = const { RefCell::new(Vec::new()) };
}

/// For the live test: the pictures drawn since the last call, as (how many, over how many
/// milliseconds from the first to the last, the longest drawing in ms).
pub fn test_draws() -> (usize, f32, f32) {
    DRAWS.with(|d| {
        let v = std::mem::take(&mut *d.borrow_mut());
        let span = match (v.first(), v.last()) {
            (Some(a), Some(b)) => b.0.duration_since(a.0).as_secs_f32() * 1000.0,
            _ => 0.0,
        };
        let gaps: Vec<String> = v.windows(2).map(|w| format!("{:.1}", w[1].0.duration_since(w[0].0).as_secs_f32() * 1000.0)).collect();
        let took: Vec<String> = v.iter().map(|x| format!("{:.1}", x.1)).collect();
        super::log(&format!("ring test: gaps between drawings (ms) {}; each drawing took {}", gaps.join(" "), took.join(" ")));
        (v.len(), span, v.iter().map(|x| x.1).fold(0.0, f32::max))
    })
}

/// For the live test: closes the overlay as Esc does.
pub fn test_close() {
    perform(Action::Close);
}

/// For the live test of Mark up: where the picture marked up lies (left, top, right, bottom in
/// the screen's pixels), its own size, and whether it is the selection.
pub fn test_laid() -> Option<([i32; 4], (u32, u32), bool)> {
    OV.with(|o| {
        let g = o.borrow();
        let h = g.as_ref()?;
        let p = h.ov.laid.as_ref()?;
        Some(([p.rect.l, p.rect.t, p.rect.r, p.rect.b], (p.full.w, p.full.h), h.ov.sel == Some(p.rect)))
    })
}

/// For the scroll test: the window of the app called `owner` whose title has `title` in it
/// (the test's own page: never just whatever window is in front), in points on the screen
/// (x, y, w, h).
pub fn test_window_of(owner: &str, title: &str) -> Option<(f64, f64, f64, f64)> {
    unsafe {
        let list = CGWindowListCopyWindowInfo(1 | 16, 0);
        if list.is_null() {
            return None;
        }
        let mut found = None;
        for i in 0..CFArrayGetCount(list) {
            let d = CFArrayGetValueAtIndex(list, i);
            let name = CFDictionaryGetValue(d, kCGWindowOwnerName) as *const objc2_foundation::NSString;
            let layer = CFDictionaryGetValue(d, kCGWindowLayer);
            let mut l = 1i32;
            if name.is_null() || layer.is_null() || !CFNumberGetValue(layer, 3 /* 32-bit */, &mut l as *mut i32 as *mut _) || l != 0 {
                continue;
            }
            let mut rc = NSRect::ZERO;
            let b = CFDictionaryGetValue(d, kCGWindowBounds);
            let wname = CFDictionaryGetValue(d, kCGWindowName) as *const objc2_foundation::NSString;
            if wname.is_null() || !(*wname).to_string().contains(title) {
                continue;
            }
            if (*name).to_string() == owner && !b.is_null() && CGRectMakeWithDictionaryRepresentation(b, &mut rc) && rc.size.height > 200.0 {
                found = Some((rc.origin.x, rc.origin.y, rc.size.width, rc.size.height));
                break;
            }
        }
        CFRelease(list);
        found
    }
}

/// For the save test: saves the selection as Cmd+S does.
/// For the tests: as if "Copy the text" was clicked (with `SKYSHOT_OCR_OUT` the text goes to
/// that file, not to the clipboard).
pub fn test_ocr() {
    perform(Action::Ocr);
}

/// For the tests: "Copy text" as the shortcut opens it, an area dragged in the middle of the
/// screen, and what letting the button go asks for done.
pub fn test_text_drag() {
    open_text();
    let act = OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return Action::None };
        let Some(h) = g.as_mut() else { return Action::None };
        let (w, hh) = (h.ov.shot.w, h.ov.shot.h);
        let s = R { l: w / 4, t: hh / 4, r: w * 3 / 4, b: hh * 5 / 8 };
        h.ov.lbutton_down(s.l, s.t);
        h.ov.mouse_move(s.r, s.b);
        let a = h.ov.lbutton_up(s.r, s.b);
        h.invalidate();
        a
    });
    super::log(&format!("ocr test: letting go asked for Ocr: {}", act == Action::Ocr));
    perform(act);
}

/// How many times a reading's wait looked (for the tests: it must stop).
static WAITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// For the tests: a reading asked for on one picture, that picture closed and another opened
/// before its answer: its wait must end, not go on for ever.
pub fn test_reading_after_close() {
    let gen = OCR_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    READING.store(gen, std::sync::atomic::Ordering::SeqCst);
    super::later(0.05, move || ocr_wait(gen));
    close();
    open(false);
    super::later(0.5, || {
        let a = WAITS.load(std::sync::atomic::Ordering::SeqCst);
        super::later(0.5, move || {
            let b = WAITS.load(std::sync::atomic::Ordering::SeqCst);
            super::log(&format!("ocr test: closed and opened again: waits {a} then {b}; still reading {}; open {}", READING.load(std::sync::atomic::Ordering::SeqCst) != 0, is_open()));
            close();
        });
    });
}

/// For the tests: what an empty area gives (nothing read), while the overlay is open.
pub fn test_nothing_read() {
    let gen = OCR_GEN.load(std::sync::atomic::Ordering::SeqCst);
    *READ.lock().unwrap_or_else(|e| e.into_inner()) = Some((gen, selection(), super::ocr::Read::Nothing));
    READING.store(gen, std::sync::atomic::Ordering::SeqCst);
    ocr_wait(gen);
}

/// For the tests: words read from another selection than the one there now are thrown away
/// (true when they were: none of them shows).
pub fn test_stale_read() -> bool {
    let gen = OCR_GEN.load(std::sync::atomic::Ordering::SeqCst);
    let other = selection().map(|[l, t, r, b]| [l + 1, t, r, b]);
    let word = crate::ui::words::Word { x: 0.0, y: 0.0, w: 10.0, h: 10.0, text: "stale".into() };
    *READ.lock().unwrap_or_else(|e| e.into_inner()) = Some((gen, other, super::ocr::Read::Words(vec![word])));
    READING.store(gen, std::sync::atomic::Ordering::SeqCst);
    ocr_wait(gen);
    OV.with(|o| o.borrow().as_ref().map(|h| h.ov.words.is_none()).unwrap_or(false))
}

/// Opens the overlay from a click on the menu bar icon at `at` (points): a plain click on that
/// spot again closes it (`Overlay::opened_at`).
pub fn open_from_icon(at: (f64, f64)) {
    open(false);
    OV.with(|o| {
        if let Ok(mut g) = o.try_borrow_mut() {
            if let Some(h) = g.as_mut() {
                h.ov.opened_at = Some(h.points_to_canvas(at.0, at.1));
            }
        }
    });
}

/// For the tests: opened from the icon at `at`, then a plain click `off` pixels to the right
/// of that spot; says whether the overlay closed.
pub fn test_icon_click(at: (f64, f64), off: i32) -> bool {
    open_from_icon(at);
    let act = OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return Action::None };
        let Some(h) = g.as_mut() else { return Action::None };
        let Some((x, y)) = h.ov.opened_at else { return Action::None };
        h.ov.lbutton_down(x + off, y);
        h.ov.lbutton_up(x + off, y)
    });
    perform(act);
    let closed = !is_open();
    if !closed {
        close();
    }
    closed
}

/// For the tests: the pointer moved to (x, y) of the overlay (pixels) with the magnifier
/// showing, then C pressed; returns what C asked for after it was done.
pub fn test_loupe(x: i32, y: i32) -> bool {
    let act = OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return Action::None };
        let Some(h) = g.as_mut() else { return Action::None };
        h.ov.mouse_move(x, y);
        h.invalidate();
        Action::None
    });
    let _ = act;
    true
}

/// For the tests: C pressed (the magnifier's copy of the colour), and what it asks for done.
pub fn test_copy_colour() -> bool {
    let act = OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return Action::None };
        let Some(h) = g.as_mut() else { return Action::None };
        h.ov.key_down(crate::ui::overlay::Key::Letter(b'C'), false, false)
    });
    let ok = act == Action::CopyColor;
    perform(act);
    ok
}

/// For the tests: the colour of a pixel of the overlay's picture.
pub fn test_colour_at(x: i32, y: i32) -> Option<u32> {
    OV.with(|o| o.borrow().as_ref().and_then(|h| h.ov.color_at(x, y)))
}

/// For the tests: whether words read are shown on the picture.
pub fn test_words() -> usize {
    OV.with(|o| o.borrow().as_ref().and_then(|h| h.ov.words.as_ref().map(|(w, _)| w.list.len())).unwrap_or(0))
}

/// For the tests: the first two words dragged over with the mouse (`pick`: letting go copies
/// them), or Enter (all of them); what that asks for is then done (Copy).
pub fn test_pick_and_copy(pick: bool) {
    let act = OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return Action::None };
        let Some(h) = g.as_mut() else { return Action::None };
        // (a drag over them copies them as it is let go)
        let at = h.ov.words.as_ref().filter(|_| pick).and_then(|(w, (ox, oy))| {
            let a = w.list.first()?;
            let b = w.list.get(1).unwrap_or(a);
            let mid = |x: &crate::ui::words::Word| (ox + (x.x + x.w / 2.0) as i32, oy + (x.y + x.h / 2.0) as i32);
            Some((mid(a), mid(b)))
        });
        let a = match at {
            Some(((ax, ay), (bx, by))) => {
                h.ov.mouse_move(ax, ay);
                h.ov.lbutton_down(ax, ay);
                h.ov.mouse_move((ax + bx) / 2, (ay + by) / 2 + 6);
                h.ov.mouse_move(bx, by);
                h.ov.lbutton_up(bx, by)
            }
            None => h.ov.key_down(crate::ui::overlay::Key::Enter, false, false),
        };
        h.invalidate();
        a
    });
    super::log(&format!("ocr test: {} asked for TextPicked: {}", if pick { "letting go of the drag" } else { "Enter" }, act == Action::TextPicked));
    perform(act);
}

/// For the tests (`SKYSHOT_DRAG_COPY_TEST=1`): an area dragged with the middle button, through
/// the window's own events (down, moves, up), is copied at once; the log says the action and
/// the size of the picture on the test pasteboard against the area dragged.
pub fn test_drag_copy() {
    let act = OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return None };
        let h = g.as_mut()?;
        h.ov.animate = false;
        let (w, hh) = (h.ov.shot.w, h.ov.shot.h);
        // (`SKYSHOT_FLIGHT_BIG`: most of the screen, as a large shot is)
        let big = super::test_env("SKYSHOT_FLIGHT_BIG").is_some();
        let (a, b) = if big { ((w / 8, hh / 8), (w * 7 / 8, hh * 7 / 8)) } else { ((w / 4, hh / 4), (w / 2, hh / 2)) };
        let idx = h.pane_idx_at(a.0, a.1).unwrap_or(0);
        let (ox, oy) = h.panes.get(idx).map(|p| (p.rect.l, p.rect.t)).unwrap_or((0, 0));
        h.handle(idx, Ev::MouseMove(a.0 - ox, a.1 - oy));
        h.handle(idx, Ev::MiddleDown(a.0 - ox, a.1 - oy));
        for i in 1..=5 {
            h.handle(idx, Ev::MouseMove(a.0 + (b.0 - a.0) * i / 5 - ox, a.1 + (b.1 - a.1) * i / 5 - oy));
        }
        let act = h.handle(idx, Ev::MiddleUp(b.0 - ox, b.1 - oy));
        super::log(&format!("drag copy test: dragged {} x {} px, the middle button let go asked for Copy: {}", b.0 - a.0, b.1 - a.1, act == Action::Copy));
        Some(act)
    });
    let Some(act) = act else {
        super::log("drag copy test: no overlay");
        return;
    };
    perform(act);
    let size = super::clip::test_png().and_then(|d| crate::output::decode_png(&d)).map(|i| (i.w, i.h));
    super::log(&format!("drag copy test: on the pasteboard {size:?}; overlay open {}", is_open()));
}

/// What the backdrop test copied (`test_backdrop_copy`): the area's size, and how much larger
/// the picture is on every side.
pub struct BackdropCopy {
    pub w: i32,
    pub h: i32,
    pub pad: i32,
}

/// For the tests (`SKYSHOT_BACKDROP_TEST`, mac/backdrop.rs): the middle of the screen chosen,
/// or the first window lit up picked by a click on it (`window`), through the window's own
/// events; Cmd+B pressed (the log says whether Backdrop's choices opened); then the ground
/// `kind` chosen (None: none, for a window's shadow) and the picture copied.
pub fn test_backdrop_copy(window: bool, kind: Option<u8>) -> Option<BackdropCopy> {
    let act = OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else {
            super::log("backdrop test: the overlay was busy");
            return None;
        };
        let Some(h) = g.as_mut() else {
            super::log("backdrop test: the overlay is not open");
            return None;
        };
        h.ov.animate = false;
        let idx;
        if window {
            let r = *h.ov.wins.first()?;
            let (x, y) = ((r.l + r.r) / 2, (r.t + r.b) / 2);
            idx = h.pane_idx_at(x, y).unwrap_or(0);
            let (ox, oy) = h.panes.get(idx).map(|p| (p.rect.l, p.rect.t)).unwrap_or((0, 0));
            h.handle(idx, Ev::MouseMove(x - ox, y - oy));
            h.handle(idx, Ev::MouseDown(x - ox, y - oy));
            h.handle(idx, Ev::MouseUp(x - ox, y - oy));
            super::log(&format!("backdrop test: window picked {}", h.ov.win_pick.is_some() && h.ov.win_pick == h.ov.sel));
        } else {
            let (w, hh) = (h.ov.shot.w, h.ov.shot.h);
            let s = R { l: w / 4, t: hh / 4, r: w * 3 / 4, b: hh * 5 / 8 };
            idx = h.pane_idx_at(s.l, s.t).unwrap_or(0);
            let (ox, oy) = h.panes.get(idx).map(|p| (p.rect.l, p.rect.t)).unwrap_or((0, 0));
            h.handle(idx, Ev::MouseMove(s.l - ox, s.t - oy));
            h.handle(idx, Ev::MouseDown(s.l - ox, s.t - oy));
            h.handle(idx, Ev::MouseMove(s.r - ox, s.b - oy));
            h.handle(idx, Ev::MouseUp(s.r - ox, s.b - oy));
        }
        let Some(s) = h.ov.sel else {
            super::log(&format!("backdrop test: no area after the drag (shot {} x {}, drag {:?})", h.ov.shot.w, h.ov.shot.h, std::mem::discriminant(&h.ov.drag)));
            return None;
        };
        // (Cmd+B as the keyboard sends it)
        h.handle(idx, Ev::Key(super::surface::KeyEv { code: 11, chars: "b".into(), plain: "b".into(), cmd: true, shift: false, ctrl: false, opt: false }));
        super::log(&format!("backdrop test: Cmd+B opened the choices {} (on the {})", h.ov.chips_of() == Some(crate::ui::overlay::Btn::Backdrop), if h.ov.ring_mode() { "ring" } else { "toolbar" }));
        match kind {
            Some(k) => h.ov.backdrop_pick(k),
            None => h.ov.backdrop = None,
        }
        h.invalidate();
        Some((s, h.ov.outset()))
    });
    let (s, pad) = act?;
    // (how round a window's corners are is asked of it here, and logged: mac/backdrop.rs)
    perform(Action::Copy);
    Some(BackdropCopy { w: s.w(), h: s.h(), pad })
}

/// For the tests (`SKYSHOT_LASSO_TEST=copy|png|pdf`): the overlay opened for a freeform
/// area, a rough circle drawn with the left button through the overlay's own events, then
/// copied (to the test pasteboard) or saved. `SKYSHOT_LASSO_OUT` gets what was copied, and
/// `SKYSHOT_LASSO_FLAT` the picture as printing and pinning take it (on white).
pub fn test_lasso(how: &str) {
    // (`SKYSHOT_LASSO_EDGE=n`: the freeform edge, 0 none, 1 line, 2 line and shadow)
    if let Some(e) = super::test_env("SKYSHOT_LASSO_EDGE").and_then(|v| v.parse::<u8>().ok()) {
        config::update(|c| c.cut_edge = e);
    }
    open_free();
    let act = OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return None };
        let h = g.as_mut()?;
        h.ov.animate = false;
        let (w, hh) = (h.ov.shot.w as f32, h.ov.shot.h as f32);
        let (cx, cy, r) = (w / 2.0, hh / 2.0, hh / 5.0);
        let at = |i: i32| {
            let a = i as f32 / 40.0 * std::f32::consts::TAU;
            ((cx + r * a.cos()) as i32, (cy + r * a.sin()) as i32)
        };
        let p0 = at(0);
        let idx = h.pane_idx_at(p0.0, p0.1).unwrap_or(0);
        let (ox, oy) = h.panes.get(idx).map(|pn| (pn.rect.l, pn.rect.t)).unwrap_or((0, 0));
        h.handle(idx, Ev::MouseMove(p0.0 - ox, p0.1 - oy));
        h.handle(idx, Ev::MouseDown(p0.0 - ox, p0.1 - oy));
        for i in 1..=40 {
            let p = at(i);
            h.handle(idx, Ev::MouseMove(p.0 - ox, p.1 - oy));
        }
        let act = h.handle(idx, Ev::MouseUp(p0.0 - ox, p0.1 - oy));
        super::log(&format!("lasso test: free {}, shaped {}, sel {:?}, outline points {}, let go asked for nothing {}", h.ov.free, h.ov.shaped(), h.ov.sel.map(|s| (s.l, s.t, s.r, s.b)), h.ov.outline().map(|o| o.len()).unwrap_or(0), act == Action::None));
        Some(())
    });
    if act.is_none() {
        super::log("lasso test: no overlay");
        return;
    }
    if let (Some(f), Some(img)) = (super::test_env("SKYSHOT_LASSO_FLAT"), selected()) {
        let _ = std::fs::write(f, output::encode_png(&img).unwrap_or_default());
    }
    let out = |name: &str| super::test_env("SKYSHOT_LASSO_DIR").map(|d| std::path::Path::new(&d).join(name));
    let save_png = |name: &str| {
        if let (Some(f), Some(png)) = (out(name), super::clip::test_png()) {
            let _ = std::fs::write(f, png);
        }
    };
    match how {
        // Pinned (its outside see-through), then copied and saved from the pin.
        "pin" => {
            let sel = OV.with(|o| o.borrow().as_ref().and_then(|h| h.ov.sel.map(|s| h.canvas_to_points(s.l, s.t))));
            perform(Action::Pin);
            super::log(&format!("lasso test: the selection's corner at {sel:?}; pinned {:?}", super::pin::test_last(out("pin.png").as_deref())));
            super::pin::test_copy_save(true);
            save_png("pin-copied.png");
            super::pin::test_copy_save(false);
        }
        // Copied: the corner card (see-through), then copied, saved and dragged from it.
        "card" => {
            perform(Action::Copy);
            if let Some(f) = out("card.png") {
                super::thumb::test_save(&f);
            }
            super::log(&format!("lasso test: card {:?}", super::thumb::test_state()));
            super::thumb::test_click(crate::ui::thumb::Item::Copy);
            save_png("card-copied.png");
            super::thumb::test_click(crate::ui::thumb::Item::Save);
            let drag = super::thumb::test_drag_file();
            if let (Some(d), Some(f)) = (drag, out("card-drag.png")) {
                let _ = std::fs::copy(d, f);
            }
            super::log(&format!("lasso test: card after {:?}", super::thumb::test_state()));
        }
        "copy" => {
            perform(Action::Copy);
            let png = super::clip::test_png();
            super::log(&format!("lasso test: copied {} bytes; overlay open {}", png.as_ref().map(|p| p.len()).unwrap_or(0), is_open()));
            if let (Some(f), Some(png)) = (super::test_env("SKYSHOT_LASSO_OUT"), png) {
                let _ = std::fs::write(f, png);
            }
        }
        "pdf" => perform(Action::SavePdf),
        _ => perform(Action::Save),
    }
    super::log(&format!("lasso test: done; overlay open {}", is_open()));
}

/// For the tests (`SKYSHOT_TOOLS_TEST=folder`): the middle of the screen selected, then every
/// tool of the toolbar with every one of its variants picked (the variant from the tool's row)
/// and one mark made with it, each in its own cell of the selection (text: "Hi" typed). Then a
/// line dragged with Shift held, and Delete pressed. Saves the overlay with the shapes' row
/// open (`row.png`), at the end (`bar.png`), and the selection as it would be copied
/// (`tools.png`); the log says what each step did.
pub fn test_tools(dir: &std::path::Path) {
    use crate::draw::Mark;
    use crate::ui::overlay::{Btn, Tool};
    let _ = std::fs::create_dir_all(dir);
    let snap = |h: &Host, name: &str| {
        let (w, hh) = (h.ov.shot.w, h.ov.shot.h);
        let mut px = vec![0u8; (w * hh * 4) as usize];
        h.ov.compose(&mut px, R { l: 0, t: 0, r: w, b: hh });
        let img = output::Image { w: w as u32, h: hh as u32, px };
        let _ = std::fs::write(dir.join(name), output::encode_png(&img).unwrap_or_default());
    };
    let mid = |r: &R| ((r.l + r.r) / 2, (r.t + r.b) / 2);
    let click = |h: &mut Host, (x, y): (i32, i32)| {
        h.ov.mouse_move(x, y);
        h.ov.lbutton_down(x, y);
        h.ov.lbutton_up(x, y)
    };
    let drag = |h: &mut Host, (x1, y1): (i32, i32), (x2, y2): (i32, i32)| {
        h.ov.mouse_move(x1, y1);
        h.ov.lbutton_down(x1, y1);
        for i in 1..=6 {
            // (a little wave, so a pen's line is not straight)
            let f = i as f32 / 6.0;
            let wave = ((f * 6.0).sin() * (y2 - y1) as f32 * 0.15) as i32;
            h.ov.mouse_move(x1 + ((x2 - x1) as f32 * f) as i32, y1 + ((y2 - y1) as f32 * f) as i32 + if i < 6 { wave } else { 0 });
        }
        h.ov.lbutton_up(x2, y2)
    };
    OV.with(|o| {
        let Ok(mut g) = o.try_borrow_mut() else { return };
        let Some(h) = g.as_mut() else { return };
        h.ov.animate = false;
        let (w, hh) = (h.ov.shot.w, h.ov.shot.h);
        let s = R { l: w / 4, t: hh / 4, r: w * 3 / 4, b: hh * 5 / 8 };
        drag(h, (s.l, s.t), (s.r, s.b));
        let vertical = h.ov.layout().map(|b| b.vertical).unwrap_or(false);
        super::log(&format!("tools test: toolbar standing {vertical}"));
        // (a grid of cells over the selection: six across, four down)
        let (cw, ch) = ((s.r - s.l) / 6, (s.b - s.t) / 4);
        let mut k = 0;
        for t in Tool::ALL {
            for v in 0..t.count() {
                if h.ov.tool != t {
                    let Some(btn) = h.ov.layout().and_then(|b| b.items.iter().find(|(b, _)| *b == Btn::Tool(t)).map(|(_, r)| mid(r))) else {
                        super::log(&format!("tools test: no {} on the toolbar", t.name()));
                        return;
                    };
                    click(h, btn);
                }
                if let Some(row) = h.ov.row_layout() {
                    if t == Tool::Shape && v == 0 {
                        let (panel, bar) = (row.rect, h.ov.layout().map(|b| b.rect).unwrap_or(R { l: 0, t: 0, r: 0, b: 0 }));
                        let apart = panel.r <= bar.l || panel.l >= bar.r || panel.b <= bar.t || panel.t >= bar.b;
                        let on_screen = panel.l >= 0 && panel.t >= 0 && panel.r <= w && panel.b <= hh;
                        super::log(&format!("tools test: the shapes' row {} x {} px at {}, {}, standing {}; clear of the toolbar {apart}; on the screen {on_screen}", panel.r - panel.l, panel.b - panel.t, panel.l, panel.t, row.vertical));
                        snap(h, "row.png");
                    }
                    if let Some(cell) = row.items.iter().find(|(b, _)| *b == Btn::Var(v)).map(|(_, r)| mid(r)) {
                        click(h, cell);
                    }
                } else if t.count() > 1 {
                    super::log(&format!("tools test: {} opened no row", t.name()));
                }
                let before = h.ov.marks.len();
                let (cx, cy) = (s.l + (k % 6) * cw, s.t + (k / 6) * ch);
                let (a, b) = ((cx + cw / 6, cy + ch / 6), (cx + cw * 5 / 6, cy + ch * 5 / 6));
                if t == Tool::Text {
                    click(h, a);
                    for c in "Hi".chars() {
                        h.ov.type_char(c as u32);
                    }
                    let _ = h.ov.key_down(Key::Enter, false, false);
                } else {
                    drag(h, a, b);
                }
                k += 1;
                // (an ellipse is taken hold of on its own line, not in the middle of its box)
                if t == Tool::Shape && v == 1 {
                    if let Some(Mark::Shape { l, t: top, r, b, .. }) = h.ov.marks.last().cloned() {
                        let n = h.ov.marks.len() - 1;
                        let (my, mx) = (((top + b) / 2.0) as i32, ((l + r) / 2.0) as i32);
                        super::log(&format!("tools test: the ellipse taken on its line: {}; in its middle: {}", h.ov.mark_at(l as i32 + 2, my) == Some(n), h.ov.mark_at(mx, my) == Some(n)));
                    }
                }
                let i = t.idx();
                super::log(&format!("tools test: {} {v} ({}): chosen {}, remembered {}, marks {before} -> {}", t.name(), t.var(v).1, h.ov.vars[i], config::get().vars[i], h.ov.marks.len()));
            }
        }
        // A line with Shift held: it keeps to the nearest of the straight and slanting ways.
        if let Some(btn) = h.ov.layout().and_then(|b| b.items.iter().find(|(b, _)| *b == Btn::Tool(Tool::Arrow)).map(|(_, r)| mid(r))) {
            click(h, btn);
            if let Some(cell) = h.ov.row_layout().and_then(|r| r.items.iter().find(|(b, _)| *b == Btn::Var(2)).map(|(_, r)| mid(r))) {
                click(h, cell);
            }
            let (cx, cy) = (s.l + (k % 6) * cw, s.t + (k / 6) * ch);
            h.ov.shift = true;
            drag(h, (cx + 10, cy + ch / 2), (cx + cw - 10, cy + ch / 2 + ch / 5));
            h.ov.shift = false;
            if let Some(Mark::Arrow(a)) = h.ov.marks.last() {
                super::log(&format!("tools test: with Shift the line went from {:.0}, {:.0} to {:.0}, {:.0} (level: {})", a.x1, a.y1, a.x2, a.y2, (a.y1 - a.y2).abs() < 0.5));
            }
            let n = h.ov.marks.len();
            let _ = h.ov.key_down(Key::Delete, false, false);
            super::log(&format!("tools test: Delete: marks {n} -> {}", h.ov.marks.len()));
        }
        snap(h, "bar.png");
        if let Some(img) = output::crop(&h.ov.shot, s.l, s.t, s.r, s.b, &h.ov.marks) {
            let _ = std::fs::write(dir.join("tools.png"), output::encode_png(&img).unwrap_or_default());
            // (the copy is what the overlay shows: compared 24 pixels in from the frame, past
            // its corner and side handles, with no mark chosen)
            h.ov.selected = None;
            h.ov.mouse_move(0, 0);
            let (w, hh) = (h.ov.shot.w, h.ov.shot.h);
            let mut px = vec![0u8; (w * hh * 4) as usize];
            h.ov.compose(&mut px, R { l: 0, t: 0, r: w, b: hh });
            let (mut differ, mut seen) = (0usize, 0usize);
            let inset = 24;
            for y in inset..(s.b - s.t - inset) {
                for x in inset..(s.r - s.l - inset) {
                    let a = (((s.t + y) * w + s.l + x) * 4) as usize;
                    let b = ((y * img.w as i32 + x) * 4) as usize;
                    seen += 1;
                    if px[a..a + 3] != img.px[b..b + 3] {
                        differ += 1;
                        if differ <= 3 || differ % 200 == 0 {
                            super::log(&format!("tools test: differs at {x}, {y}: overlay {:?} copy {:?}", &px[a..a + 3], &img.px[b..b + 3]));
                        }
                    }
                }
            }
            super::log(&format!("tools test: the copy against the overlay: {differ} of {seen} pixels differ"));
        }
        h.invalidate();
    });
}

/// For the tests: closes the overlay (to open it again another way).
pub fn close_for_test() {
    close();
}

/// For the tests: as if "Pin" was clicked.
pub fn test_pin() {
    perform(Action::Pin);
}

pub fn test_save() {
    perform(Action::Save);
}

/// For the save test: saves the selection as a PDF, as Cmd+P does.
pub fn test_save_pdf() {
    perform(Action::SavePdf);
}

/// The overlay's window as the live tests see it (counttest.rs).
#[derive(Debug)]
pub struct WinState {
    /// How solid it is, 0 to 1.
    pub alpha: f64,
    pub ignores_mouse: bool,
    pub key: bool,
    pub visible: bool,
    pub number: isize,
    pub leaving: bool,
}

/// For the live tests: the overlay's active window, open or leaving (None when there is none).
pub fn test_win() -> Option<WinState> {
    OV.with(|o| {
        let g = o.try_borrow().ok()?;
        let h = g.as_ref()?;
        let p = h.active_pane()?;
        let w = &p.surface.win;
        unsafe {
            Some(WinState {
                alpha: msg_send![&**w, alphaValue],
                ignores_mouse: msg_send![&**w, ignoresMouseEvents],
                key: msg_send![&**w, isKeyWindow],
                visible: msg_send![&**w, isVisible],
                number: p.surface.number(),
                leaving: h.leaving,
            })
        }
    })
}

/// For the live tests: whether one of Skyshot's windows, by its number, is still on the screen.
pub fn test_window_shown(number: isize) -> bool {
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let w: Option<Retained<AnyObject>> = msg_send![&*app, windowWithWindowNumber: number];
        w.map(|w| msg_send![&*w, isVisible]).unwrap_or(false)
    }
}

/// For the countdown test: an area chosen in the middle of the screen, as a drag does, with an
/// arrow drawn in it when `marks`; a few pixels of the picture under it are made a colour no screen shows
/// in that corner, so that a picture taken again is known by their being gone. Gives the area
/// and how many marks it has.
pub fn test_count_area(marks: bool) -> Option<(R, usize)> {
    OV.with(|o| {
        let mut g = o.try_borrow_mut().ok()?;
        let h = g.as_mut()?;
        let (w, hh) = (h.ov.shot.w, h.ov.shot.h);
        let s = R { l: w / 4, t: hh / 4, r: w * 3 / 4, b: hh * 5 / 8 };
        h.ov.mouse_move(s.l, s.t);
        h.ov.lbutton_down(s.l, s.t);
        h.ov.mouse_move(s.r, s.b);
        let _ = h.ov.lbutton_up(s.r, s.b);
        if marks {
            h.ov.marks.push(crate::draw::Mark::Arrow(crate::draw::Arrow::new((s.l + 80) as f32, (s.t + 80) as f32, (s.l + 400) as f32, (s.t + 220) as f32, 0xff3b30, 5.0 * h.ov.scale)));
        }
        for px in h.ov.shot.px.chunks_exact_mut(4).take(4) {
            px.copy_from_slice(&TEST_MARK);
        }
        h.ov.inval = Some(h.ov.bounds());
        h.invalidate();
        Some((h.ov.sel?, h.ov.marks.len()))
    })
}

/// The colour `test_count_area` leaves in the picture's first pixels (BGRA).
const TEST_MARK: [u8; 4] = [1, 2, 3, 255];

/// For the countdown test: the area, how many marks there are, the menu, and whether the
/// picture is still the one `test_count_area` marked (false: it was taken again).
pub fn test_area() -> Option<(Option<R>, usize, Option<crate::ui::overlay::radial::Kind>, bool)> {
    OV.with(|o| {
        let g = o.try_borrow().ok()?;
        let h = g.as_ref()?;
        let marked = h.ov.shot.px.chunks_exact(4).take(4).all(|p| p == TEST_MARK);
        Some((h.ov.sel, h.ov.marks.len(), h.ov.ring_kind, marked))
    })
}

/// For the countdown test: a countdown of `secs` for `src` (Delay capture, Record, GIF), as a
/// click on its seconds chip asks for it; whether it began.
pub fn test_count_start(src: crate::ui::overlay::Btn, secs: u8) -> bool {
    let began = OV.with(|o| o.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(|h| h.ov.count_start(src, secs))).unwrap_or(false));
    if began {
        perform(Action::Count);
    }
    began
}

/// For the countdown test: the countdown's phase and the seconds it shows, the overlay's
/// window, and each of its own windows (`count::Pane::state`). None while nothing counts.
#[allow(clippy::type_complexity)]
pub fn test_count() -> Option<(crate::ui::overlay::count::Phase, u8, Vec<Option<(usize, bool, bool, bool, bool)>>)> {
    OV.with(|o| {
        let g = o.try_borrow().ok()?;
        let h = g.as_ref()?;
        let c = h.ov.count.as_ref()?;
        let left = (c.vals().rem * c.secs as f32).ceil() as u8;
        let panes = h.count.as_ref().map(|w| w.panes.iter().map(|p| p.state()).collect()).unwrap_or_default();
        Some((c.phase, left, panes))
    })
}

/// For the countdown test: a click in the middle of the countdown's shape, through its
/// window's own events (as the system sends it). False when it showed nowhere to click.
pub fn test_count_click() -> bool {
    let at = OV.with(|o| {
        let g = o.try_borrow().ok()?;
        let h = g.as_ref()?;
        let hot = h.ov.count_hot()?;
        let pane = h.count.as_ref()?.panes.first()?.at?;
        Some(((hot.l + hot.r) / 2 - pane.l, (hot.t + hot.b) / 2 - pane.t))
    });
    let Some((x, y)) = at else { return false };
    count_event(0, Ev::MouseUp(x, y));
    true
}

/// For the countdown test: how many times an area was taken again so far.
pub fn test_retakes() -> u32 {
    RETAKES.load(std::sync::atomic::Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scr(x: f64, y: f64, w: f64, h: f64, scale: f64, id: u32) -> Screen {
        Screen { x, y, w, h, scale, id, visible: (x, y, w, h) }
    }

    #[test]
    fn virtual_layout_handles_negative_and_mixed_dpi_screens() {
        // Secondary display on the left (1x, 1920x1080) and main Retina display on the right (2x, 1440x900).
        let screens = vec![scr(0.0, 0.0, 1440.0, 900.0, 2.0, 1), scr(-1920.0, -90.0, 1920.0, 1080.0, 1.0, 2)];
        let layout = virtual_layout(&screens).expect("non-empty layout");
        assert_eq!(layout.origin, (-1920.0, -90.0));
        assert_eq!(layout.scale, 2.0);
        // Monitor 1 starts at (-(-1920)*2, -(-90)*2) = (3840, 180) and spans 2880x1800 px.
        assert_eq!(layout.rects[0], R { l: 3840, t: 180, r: 6720, b: 1980 });
        // Monitor 2 starts at (0, 0) and is scaled at canvas density 2.0 => 3840x2160 px.
        assert_eq!(layout.rects[1], R { l: 0, t: 0, r: 3840, b: 2160 });
        assert_eq!(layout.vw, 6720);
        assert_eq!(layout.vh, 2160);
    }

    #[test]
    fn blit_screen_and_copy_rect_handle_mixed_scale_and_clipping() {
        let mut canvas = vec![0u8; 8 * 4 * 4];
        // 2x2 red source written into a 4x4 rect at (4, 0) in an 8x4 canvas.
        let src = [10u8, 20, 30, 255].repeat(4);
        let dst = R { l: 4, t: 0, r: 8, b: 4 };
        blit_screen_into_canvas(&mut canvas, 8, dst, 2, 2, &src);

        // Dirty rect spanning across the left boundary of dst: only pixels in [4..6, 1..3] are copied into pane local coords [0..2, 1..3].
        let mut pane = vec![0u8; 4 * 4 * 4];
        let dirty = R { l: 2, t: 1, r: 6, b: 3 };
        copy_canvas_rect_to_pane(&canvas, 8, dst, dirty, &mut pane, 4, 4);

        // Pane pixel (0, 1) -> in dirty (and dst), so copied; (2, 1) -> outside dirty (x=6), stays 0.
        assert_eq!(&pane[4 * 4..4 * 4 + 4], &[10, 20, 30, 255]);
        assert_eq!(&pane[4 * 4 + 2 * 4..4 * 4 + 3 * 4], &[0, 0, 0, 0]);
        // Pane pixel (0, 0) -> outside dirty (y=0), stays 0.
        assert_eq!(&pane[0..4], &[0, 0, 0, 0]);
    }
}
