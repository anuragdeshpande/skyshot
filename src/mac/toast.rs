//! The window of Skyshot's own small notes (how one is drawn: ui/note.rs). One at a time,
//! bottom centre of the screen the mouse is on; it fades in, stays a few seconds and fades
//! out. A click shows the file it names in the Finder. "Recording saved" has a Trim button,
//! which opens the recording in the trim window (mac/trim.rs).

use super::capture;
use super::surface::{Ev, Kind, Surface, LEVEL_OVERLAY};
use crate::glass;
use crate::ui::note::{self, H, M};
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Instant;

struct Toast {
    surface: Surface,
    start: Instant,
    hold: u128,
    file: Option<PathBuf>,
    /// What is needed to draw it again (the button lights under the pointer).
    look: Look,
}

struct Look {
    title: String,
    detail: String,
    bd: Option<tiny_skia::Pixmap>,
    pw: i32,
    ph: i32,
    good: bool,
    s: f32,
    /// The note's width (design units), and its button with whether the pointer is on it.
    w: f32,
    action: Option<(String, bool)>,
}

impl Toast {
    fn render(&mut self) {
        let l = &self.look;
        let (lw, lh) = (self.surface.w, self.surface.h);
        let action = l.action.as_ref().map(|(a, hot)| (a.as_str(), *hot));
        note::render_with(&mut self.surface.buf, lw, lh, l.s, &l.title, &l.detail, l.bd.as_ref(), l.pw, l.ph, l.good, action);
        self.surface.invalidate(None);
    }

    /// Whether a point of the window (pixels) is on the button.
    fn on_action(&self, x: i32, y: i32) -> bool {
        let l = &self.look;
        l.action.as_ref().map(|(a, _)| note::on_action(l.w, a, l.s, x as f32 / l.s - M, y as f32 / l.s - M)).unwrap_or(false)
    }
}

thread_local! {
    static TOAST: RefCell<Option<Toast>> = const { RefCell::new(None) };
}

/// Shows a note. When `detail` is the path of a file, a click on the note shows that file in
/// its folder.
pub fn show(title: &str, detail: &str) {
    show_with(title, detail, None);
}

/// Shows "Recording saved" with a Trim button for the recording at `path`; it stays longer,
/// to be reached.
pub fn show_trim(title: &str, path: &std::path::Path) {
    show_with(title, &path.to_string_lossy(), Some("Trim"));
}

fn show_with(title: &str, detail: &str, action: Option<&str>) {
    close();
    let (mx, my) = capture::mouse();
    let Some(screen) = capture::screen_at(mx, my) else { return };
    let s = screen.scale as f32;
    let file = Some(PathBuf::from(detail)).filter(|p| p.is_absolute() && p.exists());
    let (detail, w) = note::measure_with(title, detail, action, s);
    // (in points: the window; in pixels: the note inside it)
    let (ww, wh) = ((w + 2.0 * M) as f64, (H + 2.0 * M) as f64);
    let (pw, ph, m) = ((w * s).round() as i32, (H * s).round() as i32, (M * s).round() as i32);
    let (vx, vy, vw, vh) = screen.visible;
    let px = vx + vw / 2.0 - w as f64 / 2.0;
    let py = vy + vh - H as f64 - 26.0;

    // What is behind the note, for the glass (only when Skyshot may see the screen).
    let bd = capture::allowed()
        .then(|| capture::capture_points(px, py, w as f64, H as f64))
        .flatten()
        .and_then(|(bw, bh, bpx)| glass::backdrop(&bpx, bw as usize, bh as usize, 0, 0, pw, ph));

    // (above the overlay too: a note such as "No text found" is said while it stays open)
    let Some(surface) = Surface::new(Kind::Note, px - M as f64, py - M as f64, ww, wh, screen.scale, LEVEL_OVERLAY + 1, false, false) else { return };
    // A note never shows up in a screenshot or a recording.
    surface.hide_from_capture();
    let good = file.is_some() || title.starts_with("Copied");
    let _ = m;
    let hold = if action.is_some() { note::ACTION_HOLD_MS } else { note::hold_ms(&detail) };
    let look = Look { title: title.to_string(), detail, bd, pw, ph, good, s, w, action: action.map(|a| (a.to_string(), false)) };
    let mut t = Toast { surface, start: Instant::now(), hold, file, look };
    t.render();
    t.surface.set_alpha(0);
    t.surface.show(false);
    TOAST.with(|c| *c.borrow_mut() = Some(t));
    super::start_timer(super::Timer::Note, 1.0 / 60.0);
}

/// For the tests: a click on the note's button (or on the note), as the mouse would.
pub fn test_click(on_button: bool) {
    let at = TOAST.with(|t| {
        t.borrow().as_ref().map(|t| {
            let l = &t.look;
            match &l.action {
                Some((a, _)) if on_button => {
                    let [x, y, w, h] = note::action_rect(l.w, a, l.s);
                    (((x + w / 2.0 + M) * l.s) as i32, ((y + h / 2.0 + M) * l.s) as i32)
                }
                _ => ((M * l.s + 20.0 * l.s) as i32, ((M + H / 2.0) * l.s) as i32),
            }
        })
    });
    if let Some((x, y)) = at {
        event(Ev::MouseUp(x, y));
    }
}

/// For the tests: what the note says (its title, and the file it names whole, or its detail),
/// and whether it has a button.
pub fn test_state() -> Option<(String, String, bool)> {
    TOAST.with(|t| t.borrow().as_ref().map(|t| (t.look.title.clone(), t.file.as_ref().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| t.look.detail.clone()), t.look.action.is_some())))
}

pub fn is_open() -> bool {
    TOAST.with(|t| t.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

pub fn close() {
    if let Some(t) = TOAST.with(|t| t.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        super::stop_timer(super::Timer::Note);
        t.surface.close();
    }
}

/// The timer of the fade.
pub fn tick() {
    let over = TOAST.with(|t| {
        let Ok(mut g) = t.try_borrow_mut() else { return false };
        let Some(t) = g.as_mut() else { return false };
        // (a note with a button stays whole while the pointer is anywhere on it, moving or
        // not: `note::held_at`, as on Windows)
        let on = t.look.action.is_some() && {
            let (mx, my) = capture::mouse();
            let [x, y, w, h] = super::fly::frame_of(&t.surface);
            mx >= x && mx < x + w && my >= y && my < y + h
        };
        let e = t.start.elapsed().as_millis();
        let held = note::held_at(e, on);
        if held != e {
            t.start = Instant::now() - std::time::Duration::from_millis(held as u64);
        }
        match note::alpha_at(t.start.elapsed().as_millis(), t.hold) {
            Some(a) => {
                t.surface.set_alpha(a);
                false
            }
            None => true,
        }
    });
    if over {
        close();
    }
}

pub fn event(ev: Ev) {
    match ev {
        Ev::Draw(dirty) => TOAST.with(|t| {
            if let Ok(g) = t.try_borrow() {
                if let Some(t) = g.as_ref() {
                    t.surface.blit(dirty);
                }
            }
        }),
        Ev::MouseMove(x, y) => TOAST.with(|t| {
            if let Ok(mut g) = t.try_borrow_mut() {
                if let Some(t) = g.as_mut() {
                    let hot = t.on_action(x, y);
                    if let Some((_, h)) = t.look.action.as_mut() {
                        if *h != hot {
                            *h = hot;
                            t.render();
                        }
                    }
                }
            }
        }),
        Ev::Exited => TOAST.with(|t| {
            if let Ok(mut g) = t.try_borrow_mut() {
                if let Some(t) = g.as_mut() {
                    if let Some((_, h)) = t.look.action.as_mut() {
                        if std::mem::take(h) {
                            t.render();
                        }
                    }
                }
            }
        }),
        Ev::MouseUp(x, y) => {
            let (file, trim) = TOAST.with(|t| t.try_borrow().ok().and_then(|g| g.as_ref().map(|t| (t.file.clone(), t.on_action(x, y)))).unwrap_or((None, false)));
            close();
            match file {
                Some(f) if trim => super::trim::open(&f),
                Some(f) => super::files::reveal(&f),
                None => {}
            }
        }
        _ => {}
    }
}
