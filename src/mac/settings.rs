//! The Settings window on a Mac. What it shows is the shared ui/settings.rs; what its rows do
//! is what the panel's rows did (flyout.rs). Here: the window, the mouse and keys, and its
//! motion: it fades in, switches slide, the highlight under the pointer fades, and a tab's
//! content slides in over the old one. It is moved by its header. Beside it on the
//! Appearance tab, the live preview (setside.rs); both are drawn at the screen's own rate
//! while something of either moves, and not at all otherwise.

use super::capture;
use super::flyout;
use super::setside::{self, Side};
use super::surface::{Ev, Kind, SkyWindow, Surface, LEVEL_FLOAT};
use crate::glass;
use crate::ui::anim;
use crate::ui::panel::{capturing, Item as PItem};
use crate::ui::settings::{draw, items, switches, Item, View, DEVICES_TAB, H, HEAD, LINKS, M, TABS, W};
use crate::config;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSPoint, NSRect};
use std::cell::{Cell, RefCell};
use std::time::Instant;
use tiny_skia::Pixmap;

struct Win {
    surface: Surface,
    bd: Option<Pixmap>,
    s: f32,
    view: View,
    last: Instant,
    /// How far the window has faded in, 0 to 1.
    shown: f32,
    /// How far down (points) the window stands while it rises into place as it fades in.
    risen: f64,
    /// The picture before the tab changed, and how far the new one has come over it.
    old: Option<Vec<u8>>,
    cross: f32,
    /// The frame timer runs: something of the window itself (`own_moving`) or of the live
    /// preview (`side_moving`) moved at the last frame.
    ticking: bool,
    own_moving: bool,
    side_moving: bool,
    /// The live preview's window, once the Appearance tab was shown where there is room.
    side: Option<Side>,
    /// Dragging by the header: where the pointer and the window were when it began.
    drag: Option<((f64, f64), NSPoint)>,
    /// The history's size slider is held: it follows the pointer until the button is let go.
    sliding: bool,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
    /// The tab the window was on when it was last closed.
    static LAST_TAB: Cell<usize> = const { Cell::new(0) };
}

fn knob_targets() -> [f32; crate::ui::settings::SWITCHES] {
    switches().map(|on| if on { 1.0 } else { 0.0 })
}

impl Win {
    /// Moves what is moving by the time since the last frame, draws, and shows. Asks for
    /// frames while anything still moves.
    fn render(&mut self) {
        // (the first frame of a motion is one frame long, not the time since the last drawing:
        // otherwise what starts to move would jump most of its way at once)
        let dt = if self.own_moving { self.last.elapsed().as_secs_f32().min(0.05) } else { 1.0 / 60.0 };
        self.last = Instant::now();
        let mut moving = false;
        for (k, t) in self.view.knobs.iter_mut().zip(knob_targets()) {
            moving |= anim::approach(k, t, dt, 0.14);
        }
        moving |= anim::approach(&mut self.view.hover_a, 1.0, dt, anim::HOVER_IN);
        moving |= anim::approach(&mut self.shown, 1.0, dt, anim::ARRIVE_S);
        moving |= anim::approach(&mut self.cross, 1.0, dt, anim::SWAP_S);
        self.view.slide = anim::RISE * (1.0 - anim::ease_out(self.cross));
        // The panel glides to the tab's own height on the clock (fast at first, settling at
        // the end), in step with the rows that open with it; the window keeps the highest
        // tab's height, the rest of it see-through.
        moving |= crate::ui::settings::glide_height(&mut self.view, self.s);
        moving |= crate::update::checking();
        let (lw, lh) = (self.surface.w, self.surface.h);
        draw(&mut self.surface.buf, lw, lh, self.s, &self.view, self.bd.as_ref());
        // (options of the Appearance tab are opening or shutting, or a preset's picture plays)
        moving |= crate::ui::settings::animating();
        if self.cross < 1.0 {
            if let Some(old) = &self.old {
                anim::blend_from(&mut self.surface.buf, old, anim::ease_out(self.cross));
            }
        } else {
            self.old = None;
        }
        unsafe {
            let _: () = msg_send![&*self.surface.win, setAlphaValue: anim::ease_out(self.shown) as f64];
        }
        // (it rises `anim::RISE` points into place as it fades in, as on Windows)
        let rise = ((1.0 - anim::ease_out(self.shown)) * anim::RISE) as f64;
        if (rise - self.risen).abs() > 0.01 {
            self.surface.shift(0.0, rise - self.risen);
            self.risen = rise;
        }
        self.surface.invalidate(None);
        self.own_moving = moving;
        self.render_side();
    }

    /// One frame of whatever moves: all of the window while something of its own does, else
    /// the preview alone.
    fn frame(&mut self) {
        if self.own_moving {
            self.render();
        } else {
            self.render_side();
        }
    }

    /// The live preview's frame (setside.rs), and the frame timer kept running for exactly as
    /// long as either window has something moving.
    fn render_side(&mut self) {
        self.side_moving = setside::frame(&mut self.side, &self.surface, &self.view, anim::ease_out(self.shown), self.drag.is_some());
        let moving = self.own_moving || self.side_moving;
        if moving && !self.ticking {
            super::start_timer(super::Timer::SettingsFrame, 0.015);
            self.ticking = true;
        } else if !moving && self.ticking {
            super::stop_timer(super::Timer::SettingsFrame);
            self.ticking = false;
        }
    }

    fn item_at(&self, mx: i32, my: i32) -> Option<Item> {
        let (x, y) = (mx as f32 / self.s - M, my as f32 / self.s - M);
        // (the content may still be sliding: its items are where they will be)
        let mut v = self.view.clone();
        v.slide = 0.0;
        items(&v, self.s).into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }

    fn go(&mut self, tab: usize) {
        if tab == self.view.tab {
            return;
        }
        crate::ui::settings::end_tool_capture();
        // (what Tab had reached belongs to the tab that goes)
        self.view.focus = None;
        // (the picture as it is now stays under the new tab while that comes in)
        self.old = Some(self.surface.buf.clone());
        self.cross = 0.0;
        self.view.tab = tab;
        self.view.hover = None;
        self.render();
    }
}

pub fn is_open() -> bool {
    WIN.with(|w| w.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// Whether macOS is set to show less motion (Accessibility > Display > Reduce motion).
/// Tells the shared motion (`anim::reduced`) whether macOS's Reduce motion is on, as Windows
/// tells it the system's animation setting: asked again whenever a window that moves opens.
pub fn sync_motion() {
    crate::ui::anim::set_reduced(reduce_motion());
}

pub fn reduce_motion() -> bool {
    unsafe {
        let ws: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        msg_send![&*ws, accessibilityDisplayShouldReduceMotion]
    }
}

/// Opens the window in the middle of the screen the pointer is on, on `tab` (or the one it was
/// last on). Open already, it comes to the front.
pub fn open(tab: Option<usize>) {
    sync_motion();
    if is_open() {
        WIN.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                if let Some(w) = g.as_mut() {
                    w.surface.show(true);
                    if let Some(t) = tab {
                        w.go(t);
                    }
                }
            }
        });
        return;
    }
    anim::set_reduced(reduce_motion());
    let t0 = Instant::now();
    let (mx, my) = capture::mouse();
    let Some(screen) = capture::screen_at(mx, my) else { return };
    let (vx, vy, vw, vh) = screen.visible;
    let (x, y) = (vx + (vw - W as f64) / 2.0, vy + (vh - H as f64) / 2.0);
    let s = screen.scale as f32;
    let (pw, ph) = ((W * s) as i32, (H * s) as i32);
    let bd = capture::allowed()
        .then(|| capture::capture_points(x, y, W as f64, H as f64))
        .flatten()
        .and_then(|(bw, bh, px)| glass::backdrop(&px, bw as usize, bh as usize, 0, 0, pw, ph));
    let t_glass = t0.elapsed();
    let m = M as f64;
    let Some(surface) = Surface::new(Kind::Settings, x - m, y - m, W as f64 + 2.0 * m, H as f64 + 2.0 * m, screen.scale, LEVEL_FLOAT, true, false) else { return };
    let tab = tab.unwrap_or_else(|| LAST_TAB.with(|t| t.get())).min(TABS.len() - 1);
    let view = View { tab, hover: None, hover_a: 1.0, knobs: knob_targets(), slide: 0.0, height: 0.0, focus: None };
    let shown = if anim::reduced() { 1.0 } else { 0.0 };
    let mut w = Win { surface, bd, s, view, last: Instant::now(), shown, risen: 0.0, old: None, cross: 1.0, ticking: false, own_moving: false, side_moving: false, side: None, drag: None, sliding: false };
    w.render();
    w.surface.show(true);
    let t_shown = t0.elapsed();
    // (the live preview, when it opens on Appearance: put beside it now that it is on screen)
    w.render_side();
    WIN.with(|c| *c.borrow_mut() = Some(w));
    // `SKYSHOT_BENCH=file` appends how long opening took.
    if let Some(f) = std::env::var_os("SKYSHOT_BENCH") {
        use std::io::Write;
        if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = writeln!(out, "settings tab {tab}: glass {:.1} ms, shown {:.1} ms, with the preview {:.1} ms", t_glass.as_secs_f64() * 1000.0, t_shown.as_secs_f64() * 1000.0, t0.elapsed().as_secs_f64() * 1000.0);
        }
    }
    // (a slow look at what may change outside: the devices, the switches)
    super::start_timer(super::Timer::Settings, 0.5);
}

pub fn close() {
    // (closed in the middle of a drag of the history's slider: the number shown is kept, as
    // if it had been let go)
    crate::ui::settings::end_slide();
    super::stop_timer(super::Timer::Settings);
    super::stop_timer(super::Timer::SettingsFrame);
    if let Some(mut w) = WIN.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        LAST_TAB.with(|t| t.set(w.view.tab));
        if capturing().is_some() {
            flyout::end_capture();
        }
        // (the preview's window first, while the one it is a child of is still there; both
        // go their short way out: fade.rs)
        if let Some(side) = w.side.take() {
            setside::leave(side);
        }
        super::fade::fade_out(w.surface);
        // (nothing plays any more, and nothing is kept for the next window)
        crate::ui::settings::closed();
    }
}

/// Draws the window again, when it is open (something outside changed).
pub fn refresh() {
    WIN.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(w) = g.as_mut() {
                w.render();
            }
        }
    });
}

/// The frame timer: draws while something moves.
pub fn frame() {
    setside::count(|n| n.ticks += 1);
    WIN.with(|c| match c.try_borrow_mut() {
        Ok(mut g) => {
            if let Some(w) = g.as_mut() {
                if w.own_moving {
                    setside::count(|n| n.own += 1);
                }
                w.frame();
            }
        }
        Err(_) => setside::count(|n| n.busy += 1),
    });
}

/// An event of the live preview's window (setside.rs): the pointer trying the menu in it.
pub fn side_event(ev: Ev) {
    WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return };
        let Some(w) = g.as_mut() else { return };
        let Some(side) = w.side.as_mut() else { return };
        if setside::event(side, ev) {
            w.frame();
        }
    });
}

/// The slow timer: draws when the devices or the switches may show something new.
pub fn watch() {
    WIN.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(w) = g.as_mut() {
                // (and now and then while something is still to be made ahead)
                if w.view.tab == DEVICES_TAB || w.view.knobs != knob_targets() || crate::update::checking() || crate::ui::settings::warming() {
                    w.render();
                }
            }
        }
    });
}

/// What a click or a key asks for; done after the window's state is let go (a folder picker
/// or another window may open, and this window must be free to draw meanwhile).
enum Act {
    None,
    Close,
    Tab(usize),
    Do(Item),
    SetKey(config::Hotkey),
    CancelKey,
    SetToolKey(u8),
    CancelToolKey,
}

fn perform(act: Act) {
    match act {
        Act::None => {}
        Act::Close => {
            crate::ui::settings::end_tool_capture();
            close();
        }
        Act::Tab(t) => WIN.with(|c| {
            if let Some(w) = c.borrow_mut().as_mut() {
                w.go(t);
            }
        }),
        Act::SetKey(h) => {
            flyout::set_key(h);
            refresh();
        }
        Act::CancelKey => {
            flyout::end_capture();
            refresh();
        }
        Act::SetToolKey(k) => {
            crate::ui::settings::set_captured_tool_key(k);
            refresh();
        }
        Act::CancelToolKey => {
            crate::ui::settings::end_tool_capture();
            refresh();
        }
        Act::Do(item) => {
            match item {
                // (a folder picker is an ordinary window: this one steps down under it meanwhile)
                Item::P(p @ PItem::Change(_)) => {
                    set_level(0);
                    flyout::click(p);
                    set_level(LEVEL_FLOAT);
                }
                Item::P(p) => flyout::click(p),
                Item::Guides => config::update(|c| c.guides = !c.guides),
                Item::WinShadow => crate::ui::settings::toggle_win_shadow(),
                Item::RecSound(i) => {
                    crate::ui::settings::toggle_rec_sound(i);
                    // (the microphone just turned on: macOS asks for it now, not in the middle of
                    // the first recording)
                    if i == 1 && config::get().rec_mic {
                        super::audio::ask_microphone();
                    }
                }
                Item::Sharper => crate::ui::settings::toggle_sharper(),
                Item::Sounds => crate::ui::settings::toggle_sounds(),
                // (Windows only: never offered on a Mac)
                Item::DesktopMenu => {}
                Item::KeysSub(sub) => {
                    flyout::end_capture();
                    crate::ui::settings::set_keys_sub(sub);
                }
                Item::ToolKey(i) => {
                    flyout::end_capture();
                    crate::ui::settings::start_tool_capture(i);
                }
                Item::ResetToolKeys => {
                    flyout::end_capture();
                    crate::ui::settings::end_tool_capture();
                    config::reset_tool_shortcuts();
                }
                Item::ResetKeys => {
                    flyout::end_capture();
                    // (all four together: if another app holds one of the defaults, the ones
                    // that worked come back, and the note says so)
                    let old = config::hotkeys();
                    config::reset_hotkeys();
                    if !crate::register_hotkeys() {
                        for (i, h) in old.iter().enumerate() {
                            config::set_hotkey(i, *h);
                        }
                        crate::register_hotkeys();
                        crate::notify("A default shortcut is taken", "Another app uses one of them. Your shortcuts stay as they were.");
                    }
                }
                Item::ShareClip => {
                    config::update(|c| c.share_clip = !c.share_clip);
                    // (off: text from the others is refused here too)
                    crate::sync::take_text(config::get().share_clip);
                }
                Item::SharePictures => {
                    config::update(|c| c.share_pictures = !c.share_pictures);
                    // (off: screenshots from the others are refused here too)
                    crate::sync::take_pictures(config::get().share_pictures);
                }
                Item::SharePins => {
                    config::update(|c| c.share_pins = !c.share_pins);
                    crate::sync::take_pins(config::get().share_pins);
                }
                Item::OpenDevices => super::devices::open(),
                Item::HistoryOn => crate::ui::settings::toggle_history_on(),
                Item::HistoryKeep => crate::ui::settings::toggle_history_keep(),
                Item::Menu(_) | Item::Look(_) | Item::Focus(_) | Item::Far(_) | Item::Count(_) | Item::Grad | Item::Preset(_) => crate::ui::settings::pick_menu(item),
                Item::MenuSw(i) => crate::ui::settings::toggle_menu_switch(i),
                Item::Welcome => {
                    close();
                    super::welcome::open(0);
                    return;
                }
                Item::Link(i) => {
                    let _ = std::process::Command::new("/usr/bin/open").arg(LINKS[i].1).spawn();
                }
                _ => {}
            }
            refresh();
        }
    }
}

/// For the live test: Settings as an ordinary window (level 0), one the overlay can light up.
pub fn test_ordinary() {
    set_level(0);
}

fn set_level(level: isize) {
    WIN.with(|c| {
        if let Ok(g) = c.try_borrow() {
            if let Some(w) = g.as_ref() {
                unsafe {
                    let _: () = msg_send![&*w.surface.win, setLevel: level];
                }
            }
        }
    });
}

pub fn event(ev: Ev) {
    let act = WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return Act::None };
        let Some(w) = g.as_mut() else { return Act::None };
        match ev {
            Ev::Draw(dirty) => {
                w.surface.blit(dirty);
                Act::None
            }
            // (moved to a screen with another scaling: drawn anew at it, its glass too)
            Ev::Rescale(k) => {
                if w.surface.rescale(k) {
                    w.s = k as f32;
                    w.bd = w.surface.glass_behind(M as f64, W as f64, H as f64);
                    // (as on Windows: the panel takes its tab's height at once at the new scale)
                    w.view.height = 0.0;
                    w.old = None;
                    w.render();
                    w.render_side();
                }
                Act::None
            }
            // (the history's size: the number follows the pointer, and is written once let go)
            Ev::MouseDown(x, y) if w.item_at(x, y).map(crate::ui::settings::is_slider).unwrap_or(false) => {
                w.sliding = true;
                if let Some(i) = w.item_at(x, y) {
                    crate::ui::settings::slide_start(i, &w.view, w.s, x as f32 / w.s - M);
                }
                w.render();
                Act::None
            }
            Ev::MouseMove(x, _) if w.sliding => {
                crate::ui::settings::slide(&w.view, w.s, x as f32 / w.s - M);
                w.render();
                Act::None
            }
            Ev::MouseUp(..) | Ev::ResignKey if w.sliding => {
                w.sliding = false;
                crate::ui::settings::commit_slide();
                w.render();
                Act::None
            }
            Ev::MouseDown(x, y) => {
                // (the header moves the window; the × is left to its click)
                let (dx, dy) = (x as f32 / w.s - M, y as f32 / w.s - M);
                if (0.0..HEAD).contains(&dy) && (0.0..W - 60.0).contains(&dx) {
                    let frame: NSRect = unsafe { msg_send![&*w.surface.win, frame] };
                    w.drag = Some((capture::mouse(), frame.origin));
                }
                Act::None
            }
            Ev::MouseMove(_, _) if w.drag.is_some() => {
                if let Some(((mx, my), o)) = w.drag {
                    let (nx, ny) = capture::mouse();
                    let p = NSPoint::new(o.x + (nx - mx), o.y - (ny - my));
                    unsafe {
                        let _: () = msg_send![&*w.surface.win, setFrameOrigin: p];
                    }
                    // (the preview goes with it, as its child; on another side where the room
                    // is there)
                    w.render_side();
                }
                Act::None
            }
            Ev::MouseUp(_, _) if w.drag.take().map(|((mx, my), _)| capture::mouse() != (mx, my)).unwrap_or(false) => {
                // (let go: the preview finds its place for where the window now stands)
                w.render_side();
                Act::None
            }
            Ev::MouseMove(x, y) => {
                let h = w.item_at(x, y);
                if h != w.view.hover {
                    w.view.hover = h;
                    w.view.hover_a = 0.0;
                    w.render();
                }
                Act::None
            }
            Ev::Exited => {
                if w.view.hover.take().is_some() {
                    w.render();
                }
                Act::None
            }
            Ev::MouseUp(x, y) => match w.item_at(x, y) {
                Some(Item::Close) => Act::Close,
                Some(Item::Tab(t)) => Act::Tab(t),
                Some(i) => Act::Do(i),
                None => Act::None,
            },
            // Waiting for an annotation tool shortcut: Esc cancels, Backspace/Delete clears,
            // unmodified A-Z or Space sets the shortcut.
            Ev::Key(k) if crate::ui::settings::capturing_tool().is_some() => {
                if k.code == 53 {
                    Act::CancelToolKey
                } else if k.code == 51 || k.code == 117 {
                    Act::SetToolKey(0)
                } else if k.code == 49 && !(k.cmd || k.ctrl || k.opt) {
                    Act::SetToolKey(b' ')
                } else if !(k.cmd || k.ctrl || k.opt) {
                    let b = k.plain.as_bytes().first().copied().filter(|c| k.plain.len() == 1 && c.is_ascii_alphabetic());
                    match b {
                        Some(ch) => Act::SetToolKey(ch.to_ascii_uppercase()),
                        None => Act::None,
                    }
                } else {
                    Act::None
                }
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
                    Act::SetKey(config::Hotkey { mods: flyout::carbon_mods(&k), vk: k.code as u32 })
                }
            }
            // Esc and Cmd+W close; the arrows and Ctrl+Tab go through the tabs.
            Ev::Key(k) => match k.code {
                // (a slider that Tab has reached: Left and Right move it, Home and End to its
                // ends; before anything else the keys do)
                123 | 124 | 115 | 119 if w.view.focus.map(crate::ui::settings::is_slider).unwrap_or(false) => {
                    let step = match k.code {
                        123 => -1,
                        124 => 1,
                        115 => -2,
                        _ => 2,
                    };
                    if let Some(f) = w.view.focus {
                        crate::ui::settings::slider_key(f, step);
                    }
                    w.render();
                    Act::None
                }
                53 => Act::Close,
                13 if k.cmd => Act::Close,
                125 => Act::Tab((w.view.tab + 1) % TABS.len()),
                48 if k.ctrl && k.shift => Act::Tab((w.view.tab + TABS.len() - 1) % TABS.len()),
                48 if k.ctrl => Act::Tab((w.view.tab + 1) % TABS.len()),
                126 => Act::Tab((w.view.tab + TABS.len() - 1) % TABS.len()),
                // Tab (Shift+Tab back) goes through the switches, choices and buttons; Space or
                // Return works the one reached.
                48 if !k.cmd && !k.opt => {
                    w.view.focus = crate::ui::settings::focus_step(&w.view, w.s, k.shift);
                    w.render();
                    Act::None
                }
                49 | 36 | 76 if !k.cmd => match w.view.focus {
                    Some(f) => Act::Do(f),
                    None => Act::None,
                },
                _ => Act::None,
            },
            _ => Act::None,
        }
    });
    perform(act);
}

/// For the tests: a key pressed in the window (`shift`, `ctrl` held), then what Tab has reached
/// and the tab shown.
pub fn test_key(code: u16, shift: bool, ctrl: bool) -> (Option<Item>, usize) {
    event(Ev::Key(super::surface::KeyEv { code, chars: String::new(), plain: String::new(), cmd: false, shift, ctrl, opt: false }));
    WIN.with(|c| c.borrow().as_ref().map(|w| (w.view.focus, w.view.tab)).unwrap_or((None, 0)))
}

/// For the tests: the panel's height now and the one its tab needs (design units).
pub fn test_height() -> Option<(f32, f32)> {
    WIN.with(|c| c.borrow().as_ref().map(|w| (w.view.height, crate::ui::settings::tab_height(&w.view, w.s))))
}

/// For the tests: as if that part of the open window was clicked.
pub fn test_click(item: Item) {
    perform(match item {
        Item::Close => Act::Close,
        Item::Tab(t) => Act::Tab(t),
        i => Act::Do(i),
    });
}

/// For the tests (`SKYSHOT_HISTORY_SETTINGS_TEST=1`): on the General tab, the history's size
/// slider is pressed near its left end, dragged to its middle and past its right end, and let
/// go; then the switch that keeps the history is clicked twice. The log says what was set.
pub fn test_history_settings() {
    open(Some(0));
    let at = |frac: f32| {
        WIN.with(|c| {
            let g = c.borrow();
            let w = g.as_ref()?;
            let mut v = w.view.clone();
            v.slide = 0.0;
            let (_, r) = items(&v, w.s).into_iter().find(|(i, _)| *i == Item::HistoryMax)?;
            Some((((r[0] + r[2] * frac + M) * w.s) as i32, ((r[1] + r[3] / 2.0 + M) * w.s) as i32))
        })
    };
    let (Some(a), Some(b), Some(c)) = (at(0.02), at(0.5), at(1.5)) else {
        super::log("history settings test: no slider on the General tab");
        return;
    };
    let before = config::get().history_max;
    event(Ev::MouseDown(a.0, a.1));
    super::log(&format!("history settings test: pressed near the left: shows {}, setting still {}", crate::ui::settings::history_max_shown(), config::get().history_max));
    event(Ev::MouseMove(b.0, b.1));
    super::log(&format!("history settings test: in the middle: shows {}", crate::ui::settings::history_max_shown()));
    event(Ev::MouseMove(c.0, c.1));
    event(Ev::MouseUp(c.0, c.1));
    super::log(&format!("history settings test: let go past the right end: setting {before} -> {}", config::get().history_max));
    // (pressed in the middle, and the window closed before the button is let go)
    event(Ev::MouseDown(b.0, b.1));
    close();
    super::log(&format!("history settings test: closed while held in the middle: setting {}, shows {}", config::get().history_max, crate::ui::settings::history_max_shown()));
    open(Some(0));
    let keep = config::get().history_keep;
    test_click(Item::HistoryKeep);
    let once = config::get().history_keep;
    test_click(Item::HistoryKeep);
    super::log(&format!("history settings test: keep {keep} -> {once} -> {}", config::get().history_keep));
}

/// For the live preview's test (setside.rs): what its window is, beside this one, and the
/// window itself.
pub fn test_side() -> Option<(String, Option<objc2::rc::Retained<SkyWindow>>)> {
    WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|w| (setside::probe(&w.surface, w.side.as_ref()), w.side.as_ref().map(setside::window)))))
}

/// For the tests: what Tab has reached (`focus`) and what the pointer is on (`hover`), set as
/// if so; drawn.
pub fn test_focus(focus: Option<Item>, hover: Option<Item>) {
    WIN.with(|c| {
        if let Some(w) = c.borrow_mut().as_mut() {
            (w.view.focus, w.view.hover) = (focus, hover);
            w.render();
        }
    });
}

/// For the preview's test: whether the window itself moved at its last frame, whether the
/// preview did, and whether the frame timer is asked for.
pub fn test_state() -> Option<(bool, bool, bool)> {
    WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|w| (w.own_moving, w.side_moving, w.ticking))))
}

/// For the preview's test: the screen the window is on (from 0, as NSScreen lists them).
pub fn test_screen() -> Option<usize> {
    WIN.with(|c| {
        let g = c.try_borrow().ok()?;
        let w = g.as_ref()?;
        unsafe {
            let sc: Option<Retained<AnyObject>> = msg_send![&*w.surface.win, screen];
            let sc = sc?;
            let all: Retained<objc2_foundation::NSArray<AnyObject>> = msg_send![class!(NSScreen), screens];
            (0..all.count()).find(|&i| std::ptr::eq(Retained::as_ptr(&all.objectAtIndex(i)), Retained::as_ptr(&sc)))
        }
    })
}

/// For the live test: the window's buffer (px), its scale, and whether it has its glass.
/// For the side drag test: the window moved `dx` points to the right as a drag by its title
/// moves it (`dragging`), or let go (`dragging` false, nothing moved).
pub fn test_drag_step(dx: f64, dragging: bool) {
    WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return };
        let Some(w) = g.as_mut() else { return };
        if dragging {
            let frame: NSRect = unsafe { msg_send![&*w.surface.win, frame] };
            w.drag = Some(((0.0, 0.0), frame.origin));
            w.surface.shift(dx, 0.0);
        } else {
            w.drag = None;
        }
        w.render_side();
    });
}

/// For the side drag test: the preview's side, width, on screen, sliding back for a new place.
pub fn test_side_state() -> Option<(bool, f32, bool, bool)> {
    WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().and_then(|w| w.side.as_ref().map(setside::state))))
}

/// For the live test: the window's top (points from the top of the main screen) and how
/// solid it is.
pub fn test_place() -> Option<(f64, f64)> {
    WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|w| (super::fly::frame_of(&w.surface)[1], unsafe { objc2::msg_send![&*w.surface.win, alphaValue] }))))
}

pub fn test_size() -> Option<(i32, i32, f32, bool)> {
    WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|w| (w.surface.w, w.surface.h, w.s, w.bd.is_some()))))
}
