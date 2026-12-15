//! A short list to pick one thing from, on a Mac (how it looks: ui/pick.rs): the computers a
//! pinned picture can be pinned on. It opens at the pointer and takes the keyboard; a click on
//! a row or Enter picks, Esc or a click anywhere else (the list is no longer the key window)
//! closes it.

use super::capture;
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT};
use crate::ui::pick::{self, View, M, W};
use std::cell::RefCell;
use tiny_skia::Pixmap;

struct Pick {
    surface: Surface,
    view: View,
    s: f32,
    bd: Option<Pixmap>,
    then: Option<Box<dyn FnOnce(usize)>>,
}

thread_local! {
    static PICK: RefCell<Option<Pick>> = const { RefCell::new(None) };
}

impl Pick {
    fn render(&mut self) {
        let (lw, lh) = (self.surface.w, self.surface.h);
        pick::draw(&mut self.surface.buf, lw, lh, self.s, &self.view, self.bd.as_ref());
        self.surface.invalidate(None);
        // (frames while the tile glides or fades, or a press eases back)
        frames();
    }

    fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        self.view.row_at(x as f32 / self.s - M, y as f32 / self.s - M)
    }
}

pub fn is_open() -> bool {
    PICK.with(|c| c.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

pub fn close() {
    close_with(false);
}

/// Closed by the user, with a pick or without one (Esc, a click elsewhere): its short way out
/// (fade.rs, W09, as on Windows). Nothing waits for it: what was picked is done at once.
fn cancel() {
    close_with(true);
}

fn close_with(fade: bool) {
    if let Some(p) = PICK.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        super::stop_timer(super::Timer::PickFrame);
        pick::closed();
        if fade {
            super::fade::fade_out(p.surface);
        } else {
            p.surface.close();
        }
    }
}

/// Asks for frames while something in the list moves (`pick::animating`): `Timer::PickFrame`.
fn frames() {
    if pick::animating() && !super::timer_on(super::Timer::PickFrame) {
        super::start_timer(super::Timer::PickFrame, 0.015);
    }
}

/// One frame of what moves in the list (`Timer::PickFrame`, at the screen's refresh); the
/// frames stop once nothing does, or the list is gone.
pub fn frame() {
    let open = PICK.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return true };
        let Some(p) = g.as_mut() else { return false };
        p.render();
        true
    });
    if !open || !pick::animating() {
        super::stop_timer(super::Timer::PickFrame);
    }
}

/// Opens the list under the pointer and to its left, on its screen; `marks` puts a tick beside
/// the rows done already; `then` is told the row picked (never, when the list is closed
/// without a pick).
pub fn open(title: &str, rows: &[String], marks: &[bool], then: impl FnOnce(usize) + 'static) {
    close();
    let (mx, my) = capture::mouse();
    let Some(screen) = capture::screen_at(mx, my) else { return };
    let s = screen.scale as f32;
    let view = View::new(title, rows).with_marks(marks);
    let (w, h) = (W as f64, view.height() as f64);
    let (vx, vy, vw, vh) = screen.visible;
    let x = (mx - w + 12.0).clamp(vx, (vx + vw - w).max(vx));
    let y = (my + 10.0).clamp(vy, (vy + vh - h).max(vy));
    let bd = capture::allowed()
        .then(|| capture::capture_points(x, y, w, h))
        .flatten()
        .and_then(|(bw, bh, px)| crate::glass::backdrop(&px, bw as usize, bh as usize, 0, 0, (w as f32 * s) as i32, (h as f32 * s) as i32));
    let m = M as f64;
    let Some(surface) = Surface::new(Kind::Pick, x - m, y - m, w + 2.0 * m, h + 2.0 * m, screen.scale, LEVEL_FLOAT, true, false) else { return };
    // (its tile glides from row to row, a row held down shows so)
    pick::opened();
    let mut p = Pick { surface, view, s, bd, then: Some(Box::new(then)) };
    p.render();
    PICK.with(|c| *c.borrow_mut() = Some(p));
    PICK.with(|c| {
        if let Some(p) = c.borrow().as_ref() {
            p.surface.appear(true);
        }
    });
}

/// The row is picked: the list goes, then what was asked for is done.
fn pick_row(i: usize) {
    let then = PICK.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().and_then(|p| p.then.take())));
    cancel();
    if let Some(f) = then {
        f(i);
    }
}

pub fn event(ev: Ev) {
    enum Act {
        None,
        Close,
        Pick(usize),
    }
    let act = PICK.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return Act::None };
        let Some(p) = g.as_mut() else { return Act::None };
        match ev {
            Ev::Draw(dirty) => {
                p.surface.blit(dirty);
                Act::None
            }
            Ev::MouseMove(x, y) => {
                let h = p.row_at(x, y);
                if h != p.view.hover {
                    p.view.hover = h;
                    p.render();
                }
                Act::None
            }
            // (the pointer left: a row held down is given up, the tile fades, and Enter picks
            // nothing until an arrow key lights a row)
            Ev::Exited => {
                pick::release();
                p.view.hover = None;
                p.render();
                Act::None
            }
            // (a click on its shadow's room is a click elsewhere too)
            Ev::MouseDown(x, y) if p.row_at(x, y).is_none() => Act::Close,
            // A row held down shows so at once; it is picked when let go, as before.
            Ev::MouseDown(x, y) => {
                pick::press(p.row_at(x, y));
                p.render();
                Act::None
            }
            Ev::MouseUp(x, y) => {
                pick::release();
                match p.row_at(x, y) {
                    Some(i) => Act::Pick(i),
                    None => {
                        p.render();
                        Act::None
                    }
                }
            }
            Ev::Key(k) => match k.code {
                // Escape
                53 => Act::Close,
                // Return, Enter
                36 | 76 => p.view.hover.map(Act::Pick).unwrap_or(Act::None),
                // Up, Down
                126 | 125 => {
                    p.view.step(k.code == 125);
                    p.render();
                    Act::None
                }
                _ => Act::None,
            },
            // (a click anywhere else: the list is no longer the key window)
            Ev::ResignKey => Act::Close,
            _ => Act::None,
        }
    });
    match act {
        Act::None => {}
        Act::Close => cancel(),
        Act::Pick(i) => pick_row(i),
    }
}

/// For the tests: the list's rows and the one lit, when it is open.
pub fn test_state() -> Option<(Vec<String>, Option<usize>)> {
    PICK.with(|c| c.borrow().as_ref().map(|p| (p.view.rows.clone(), p.view.hover)))
}

/// For the tests: a key pressed in the list (its code).
pub fn test_key(code: u16) {
    event(Ev::Key(super::surface::KeyEv { code, chars: String::new(), plain: String::new(), cmd: false, shift: false, ctrl: false, opt: false }));
}
