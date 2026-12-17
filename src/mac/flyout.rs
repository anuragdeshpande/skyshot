//! The window of the menu bar icon's panel (what is on it: ui/panel.rs).

use super::capture;
use super::surface::{Ev, KeyEv, Kind, Surface, LEVEL_FLOAT};
use crate::draw::set_theme;
use crate::glass;
use crate::ui::panel::{self, capturing, folder, layout, Item, CAPTURING, M, W};
use crate::{config, output};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use std::cell::{Cell, RefCell};
use std::time::Instant;
use tiny_skia::Pixmap;

struct Flyout {
    surface: Surface,
    bd: Option<Pixmap>,
    scale: f32,
    hover: Option<Item>,
    /// The panel's timer runs at frames (something on it moves).
    frames: bool,
    /// The app that was in front, to hand the keyboard back to.
    before: Option<Retained<AnyObject>>,
}

thread_local! {
    static FLY: RefCell<Option<Flyout>> = const { RefCell::new(None) };
    /// When the panel last closed: a click on the icon that closed it must not open it again.
    static CLOSED: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub fn is_open() -> bool {
    FLY.with(|f| f.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// Whether the panel closed a moment ago because it lost the keyboard (by the very click that
/// is being handled).
pub fn just_closed() -> bool {
    CLOSED.with(|c| c.get()).map(|t| t.elapsed().as_millis() < 300).unwrap_or(false)
}

/// Opens the panel under the menu bar icon, whose middle is at `x` and whose bottom is at
/// `y` (points from the top-left of the main screen).
pub fn open(x: f64, y: f64) {
    if is_open() {
        return;
    }
    crate::ui::anim::set_reduced(super::settings::reduce_motion());
    // (a screen above the main one has negative y: the point itself picks the screen)
    let Some(screen) = capture::screen_at(x, y).or_else(|| capture::screen_at(x, y.max(0.0))) else { return };
    let s = screen.scale as f32;
    let (_, ph) = layout(s);
    let (w, h) = (W as f64, ph as f64);
    let edge = 10.0;
    let px = (x - w / 2.0).min(screen.x + screen.w - edge - w).max(screen.x + edge);
    let py = (y + 6.0).min(screen.y + screen.h - edge - h).max(screen.y + edge);
    let (pw, php) = ((W * s) as i32, (ph * s) as i32);

    let bd = capture::allowed()
        .then(|| capture::capture_points(px, py, w, h))
        .flatten()
        .and_then(|(bw, bh, bpx)| glass::backdrop(&bpx, bw as usize, bh as usize, 0, 0, pw, php));
    let m = M as f64;
    let Some(surface) = Surface::new(Kind::Panel, px - m, py - m, w + 2.0 * m, h + 2.0 * m, screen.scale, LEVEL_FLOAT, true, false) else { return };
    let before: Option<Retained<AnyObject>> = unsafe {
        let ws: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        msg_send![&*ws, frontmostApplication]
    };
    let mut f = Flyout { surface, bd, scale: s, hover: None, frames: false, before };
    // (its actions arrive one after the other, and the highlight glides from row to row)
    panel::opened();
    f.render();
    FLY.with(|c| *c.borrow_mut() = Some(f));
    FLY.with(|c| {
        if let Some(f) = c.borrow().as_ref() {
            f.surface.appear(true);
        }
    });
}

/// Stops waiting for a new shortcut and puts the hotkeys back.
pub fn end_capture() {
    if CAPTURING.with(|c| c.take()).is_some() {
        crate::register_hotkeys();
    }
}

pub fn close() {
    close_with(false);
}

/// Closed by the user (Esc, a click beside it, the menu bar icon again): it goes its short way
/// out (fade.rs). A row's command closes it at once instead (`close`): a capture must neither
/// wait for it nor find it.
pub fn dismiss() {
    close_with(true);
}

fn close_with(fade: bool) {
    end_capture();
    if let Some(f) = FLY.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        panel::closed();
        if !crate::update::checking() {
            super::stop_timer(super::Timer::Panel);
        }
        if fade {
            super::fade::fade_out(f.surface);
        } else {
            f.surface.close();
        }
        unsafe {
            if let Some(app) = &f.before {
                let _: bool = msg_send![&**app, activateWithOptions: 0usize];
            }
        }
    }
}

/// Draws the panel again, when it is open (an update look has ended).
pub fn refresh() {
    rerender();
}

/// The turning mark while an update look is under way, and the frames while something on the
/// panel moves; stops when neither is left, or with the panel.
pub fn tick() {
    let moving = panel::animating();
    if !is_open() || (!crate::update::checking() && !moving) {
        super::stop_timer(super::Timer::Panel);
        FLY.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                if let Some(f) = g.as_mut() {
                    f.frames = false;
                }
            }
        });
    }
    rerender();
}

fn rerender() {
    FLY.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(f) = g.as_mut() {
                f.render();
            }
        }
    });
}

enum Act {
    None,
    Close,
    /// Closed because the keyboard went to another window.
    Lost,
    Click(Item),
    /// New keys for the shortcut that was waiting.
    SetKey(config::Hotkey),
    CancelKey,
}

pub fn set_key(h: config::Hotkey) {
    let Some(i) = CAPTURING.with(|c| c.take()) else { return };
    let old = config::hotkeys()[i];
    config::set_hotkey(i, h);
    if !crate::register_hotkeys() {
        config::set_hotkey(i, old);
        crate::register_hotkeys();
        crate::notify("Skyshot", "That shortcut is already in use. The old one stays.");
    }
    rerender();
}

pub fn event(ev: Ev) {
    let act = FLY.with(|c| match c.try_borrow_mut() {
        Ok(mut g) => g.as_mut().map(|f| f.handle(ev)),
        Err(_) => None,
    });
    match act {
        Some(Act::Close) => dismiss(),
        // (the keyboard went elsewhere, as it does when the menu bar icon is pressed: that
        // press must not open it again; any other close leaves the icon free)
        Some(Act::Lost) => {
            dismiss();
            CLOSED.with(|c| c.set(Some(Instant::now())));
        }
        Some(Act::Click(item)) => click(item),
        Some(Act::SetKey(h)) => set_key(h),
        Some(Act::CancelKey) => {
            end_capture();
            rerender();
        }
        _ => {}
    }
}

/// For the tests: as if that row of the open panel was clicked.
pub fn test_click(item: Item) {
    click(item);
}

pub fn click(item: Item) {
    match item {
        Item::Act(crate::ui::panel::ACT_HISTORY) => {
            close();
            super::history::open();
        }
        Item::Act(i) => {
            use crate::ui::panel::*;
            close();
            // (the panel has to leave the screen before it is captured)
            super::later(0.17, move || match i {
                ACT_AREA => super::overlay::open(false),
                ACT_FULL => crate::full_save(),
                ACT_TEXT => super::overlay::open_text(),
                ACT_FREE => super::overlay::open_free(),
                _ => super::overlay::open(true),
            });
        }
        Item::Theme(i) => {
            config::update(|c| c.theme = i as u8);
            set_theme(i as u8);
            rerender();
        }
        Item::Toggle(i) => {
            match i {
                0 => config::update(|c| c.capture_cursor = !c.capture_cursor),
                1 => config::update(|c| c.toasts = !c.toasts),
                2 => config::update(|c| c.keep_selection = !c.keep_selection),
                3 => config::update(|c| c.ask_save = !c.ask_save),
                4 => config::update(|c| c.check_updates = !c.check_updates),
                _ => crate::set_autostart(!crate::autostart_on()),
            }
            rerender();
        }
        Item::CheckNow => {
            // (the panel stays open: its update row shows the look and then the answer)
            super::update::check(true);
            if crate::update::checking() {
                super::start_timer(super::Timer::Panel, 0.04);
            }
            rerender();
        }
        Item::Quit => {
            close();
            super::quit();
        }
        Item::Devices => {
            close();
            super::devices::open();
        }
        Item::Settings => {
            close();
            super::settings::open(None);
        }
        Item::Install | Item::Uninstall => {}
        Item::Key(i) => {
            // The hotkeys are off while waiting, so the keys reach this panel.
            end_capture();
            crate::unregister_hotkeys();
            CAPTURING.with(|c| c.set(Some(i)));
            rerender();
        }
        Item::Folder(i) => {
            close();
            super::files::open_folder(&folder(i));
        }
        Item::Change(i) => {
            close();
            let title = if i == 0 { "Folder for screenshots" } else { "Folder for recordings" };
            if let Some(p) = output::pick_folder(title, &folder(i)) {
                let p = p.to_string_lossy().into_owned();
                config::update(|c| if i == 0 { c.shots_dir = p } else { c.videos_dir = p });
            }
        }
    }
}

impl Flyout {
    fn handle(&mut self, ev: Ev) -> Act {
        match ev {
            Ev::Draw(dirty) => {
                self.surface.blit(dirty);
                Act::None
            }
            Ev::MouseMove(x, y) => {
                let h = panel::item_at(self.scale, x, y);
                if h != self.hover {
                    self.hover = h;
                    self.render();
                }
                Act::None
            }
            Ev::Exited => {
                // (a button held down while the pointer left: given up, it eases back)
                panel::release();
                if self.hover.is_some() {
                    self.hover = None;
                    self.render();
                }
                Act::None
            }
            // (the window is larger than the panel by the room of its shadow, which reaches up
            // over the menu bar and its icon: a click there is meant for the icon, and closes)
            Ev::MouseDown(x, y) | Ev::RightUp(x, y) if !self.on_panel(x, y) => Act::Close,
            // A row or button held down shows so at once (it acts when let go, as before).
            Ev::MouseDown(x, y) => {
                panel::press(panel::item_at(self.scale, x, y));
                self.render();
                Act::None
            }
            Ev::MouseUp(x, y) => {
                panel::release();
                self.render();
                panel::item_at(self.scale, x, y).map(Act::Click).unwrap_or(Act::None)
            }
            // Waiting for a shortcut: the first key that is not a modifier, with the modifiers
            // held.
            Ev::Key(k) if capturing().is_some() => {
                if k.code == 53 && !(k.cmd || k.ctrl || k.opt || k.shift) {
                    Act::CancelKey
                } else if matches!(k.code, 51 | 117) && !(k.cmd || k.ctrl || k.opt || k.shift) {
                    // (Backspace or Delete: the shortcut is cleared and takes no key)
                    Act::SetKey(config::Hotkey::NONE)
                } else {
                    Act::SetKey(config::Hotkey { mods: carbon_mods(&k), vk: k.code as u32 })
                }
            }
            Ev::Key(k) if k.code == 53 => Act::Close,
            // (Cmd+, opens Settings, as in any Mac app)
            Ev::Key(k) if k.cmd && k.plain == "," => Act::Click(Item::Settings),
            Ev::ResignKey => Act::Lost,
            _ => Act::None,
        }
    }

    /// Whether a point of the window (pixels) is on the panel itself, not on its shadow's room.
    fn on_panel(&self, x: i32, y: i32) -> bool {
        let m = (M * self.scale) as i32;
        x >= m && x < self.surface.w - m && y >= m && y < self.surface.h - m
    }

    fn render(&mut self) {
        let (lw, lh) = (self.surface.w, self.surface.h);
        let t0 = Instant::now();
        panel::render(&mut self.surface.buf, lw, lh, self.scale, self.hover, self.bd.as_ref());
        self.surface.invalidate(None);
        DRAWN.with(|d| d.set(d.get() + 1));
        SPENT.with(|d| d.set(d.get() + t0.elapsed().as_secs_f64()));
        if panel::animating() && !self.frames {
            super::start_timer(super::Timer::Panel, 0.015);
            self.frames = true;
        }
    }
}

/// The held modifiers as Carbon's hotkeys count them.
pub fn carbon_mods(k: &KeyEv) -> u32 {
    let mut m = 0;
    if k.cmd {
        m |= 0x0100;
    }
    if k.shift {
        m |= 0x0200;
    }
    if k.opt {
        m |= 0x0800;
    }
    if k.ctrl {
        m |= 0x1000;
    }
    m
}

thread_local! {
    /// How many times the panel was drawn (for the tests).
    static DRAWN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// How long the drawing took in all (seconds, for the tests).
    static SPENT: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// For the tests (`SKYSHOT_PANEL_TEST=folder`): opens the panel and says in the log whether it
/// moves and how often it was drawn while it did; saves it a moment after opening
/// (`opening.png`) and once still (`open.png`), then closes it.
pub fn test_motion(dir: std::path::PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let save = |dir: &std::path::Path, name: &str| {
        FLY.with(|c| {
            if let Some(f) = c.borrow().as_ref() {
                let img = crate::output::Image { w: f.surface.w as u32, h: f.surface.h as u32, px: f.surface.buf.clone() };
                let _ = std::fs::write(dir.join(name), crate::output::encode_png(&img).unwrap_or_default());
            }
        });
    };
    DRAWN.with(|d| d.set(0));
    SPENT.with(|d| d.set(0.0));
    let at = capture::mouse();
    open(at.0.max(400.0), 30.0);
    super::log(&format!("panel test: open {}, moving {}", is_open(), panel::animating()));
    let d = dir.clone();
    super::later(0.08, move || save(&d, "opening.png"));
    let d = dir.clone();
    super::later(1.5, move || {
        let frames = FLY.with(|c| c.borrow().as_ref().map(|f| f.frames).unwrap_or(false));
        let n = DRAWN.with(|d| d.get());
        super::log(&format!("panel test: after 1.5 s moving {}, frame timer on {frames}, drawn {n} times, {:.1} ms a time", panel::animating(), SPENT.with(|d| d.get()) * 1000.0 / n.max(1) as f64));
        save(&d, "open.png");
        close();
        super::log(&format!("panel test: closed, open {}", is_open()));
    });
}
