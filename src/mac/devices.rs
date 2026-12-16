//! The Devices window on a Mac. What it shows is the shared ui/devices.rs; what it does is
//! src/sync. Here: the window, the mouse and keys, and joining on a thread of its own.

use super::capture;
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT};
use crate::glass;
use crate::sync;
use crate::ui::devices::{draw, items, Item, Page, View, H, M, W};
use objc2::rc::Retained;
use objc2::msg_send;
use objc2_foundation::NSString;
use std::cell::RefCell;
use std::time::Instant;
use tiny_skia::Pixmap;

struct Win {
    surface: Surface,
    bd: Option<Pixmap>,
    s: f32,
    view: View,
    started: Instant,
    /// Where the pointer is on the window while it is there (pixels): what it is on is looked
    /// at again whenever the window is drawn, as the list can change under a still pointer.
    mouse: Option<(i32, i32)>,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
}

impl Win {
    fn render(&mut self) {
        self.view.sync = sync::view();
        self.view.clip_note = super::clip::note();
        // (out of the group, or on another page, there is no row to rename or take out)
        if !self.view.sync.in_group || self.view.page != Page::Main {
            self.view.editing = None;
            self.view.caret = None;
            self.view.removing = None;
        }
        // (the computers can come, go or change places under a still pointer: what it is on
        // is what is there now)
        if let Some((mx, my)) = self.mouse {
            self.view.hover = self.item_at(mx, my);
        }
        // (always into the same buffer: a new page fades in over what it showed last)
        let (lw, lh) = (self.surface.w, self.surface.h);
        draw(&mut self.surface.buf, lw, lh, self.s, &self.view, self.bd.as_ref());
        self.surface.invalidate(None);
        // (a new page, a row that moves or comes, a hover or a press: frames meanwhile)
        glide();
    }

    fn item_at(&self, mx: i32, my: i32) -> Option<Item> {
        let (x, y) = (mx as f32 / self.s - M, my as f32 / self.s - M);
        items(&self.view).into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }

    fn go(&mut self, page: Page) {
        self.view.page = page;
        self.view.hover = None;
        self.render();
    }
}

pub fn is_open() -> bool {
    WIN.with(|w| w.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// Opens the window in the middle of the screen the pointer is on.
pub fn open() {
    if is_open() {
        return;
    }
    // (sharing runs whenever this computer is in a group; opening the window starts it too)
    super::start_sharing();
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
    let m = M as f64;
    let Some(surface) = Surface::new(Kind::Devices, x - m, y - m, W as f64 + 2.0 * m, H as f64 + 2.0 * m, screen.scale, LEVEL_FLOAT, true, false) else { return };
    let view = View { page: Page::Main, hover: None, sync: sync::view(), typed: String::new(), share_clip: crate::config::get().share_clip, share_pictures: crate::config::get().share_pictures, clip_note: None, error: String::new(), phase: 0.0, editing: None, caret: None, removing: None };
    let mut w = Win { surface, bd, s, view, started: Instant::now(), mouse: None };
    // (the tile under the pointer glides from row to row)
    crate::ui::devices::opened();
    w.render();
    WIN.with(|c| *c.borrow_mut() = Some(w));
    WIN.with(|c| {
        if let Some(w) = c.borrow().as_ref() {
            w.surface.appear(true);
        }
    });
    super::start_timer(super::Timer::Devices, 0.5);
}

/// For the soak test: the window closed.
pub fn test_close() {
    close();
}

fn close() {
    super::stop_timer(super::Timer::Devices);
    super::stop_timer(super::Timer::DevicesFrame);
    crate::ui::devices::closed();
    // (a join still under way is called off: it must not put this Mac in a group afterwards)
    sync::cancel_join();
    if let Some(w) = WIN.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        // (its short way out, but at once while it shows a pairing code: fade.rs)
        if w.view.page == Page::Code {
            sync::close_pairing();
            w.surface.close();
        } else {
            super::fade::fade_out(w.surface);
        }
    }
    // (opening the window started sharing; outside a group there is nothing to keep it for)
    if !sync::view().in_group {
        super::stop_sharing();
    }
}

/// Digits on the clipboard (a code copied from a message), at most six. Only on Cmd+V: macOS
/// lets a program read the clipboard without asking when the user pastes.
fn clipboard_digits() -> String {
    clipboard_text().chars().filter(|c| c.is_ascii_digit()).take(6).collect()
}

/// The text on the clipboard (its first line, at most 200 characters); only on Cmd+V, as above.
fn clipboard_text() -> String {
    unsafe {
        let pb = super::clip::pasteboard();
        let kind = NSString::from_str("public.utf8-plain-text");
        let s: Option<Retained<NSString>> = msg_send![&*pb, stringForType: &*kind];
        s.map(|s| s.to_string().lines().next().unwrap_or("").chars().take(200).collect()).unwrap_or_default()
    }
}

/// (on a connection's thread) Another computer took this one out of the group: it has left
/// it; the main thread asks whether to clear the clipboard history here too.
pub fn taken_out(by: String) {
    super::taken_out(Box::into_raw(Box::new(by)) as usize);
}

/// (main thread) The question after being taken out of the group: Clear History empties the
/// clipboard history (the pinned entries stay), Keep leaves it. (`SKYSHOT_TAKEN_OUT_ANSWER`
/// = clear or keep answers it in tests, without the window.)
pub fn taken_out_ask(ptr: usize) {
    if ptr == 0 {
        return;
    }
    let by = unsafe { *Box::from_raw(ptr as *mut String) };
    let who = if by.is_empty() { "Another computer".to_string() } else { by };
    let clear = match super::test_env("SKYSHOT_TAKEN_OUT_ANSWER").ok_or(()) {
        Ok(a) => a == "clear",
        Err(_) => unsafe {
            let app: Retained<objc2::runtime::AnyObject> = msg_send![objc2::class!(NSApplication), sharedApplication];
            let _: () = msg_send![&*app, activateIgnoringOtherApps: true];
            let alert: Retained<objc2::runtime::AnyObject> = msg_send![objc2::class!(NSAlert), new];
            let _: () = msg_send![&*alert, setMessageText: &*NSString::from_str(&format!("{who} took this Mac out of the Skyshot group"))];
            let _: () = msg_send![&*alert, setInformativeText: &*NSString::from_str("Clear the clipboard history on this Mac too? Pinned entries stay.")];
            let _: *mut objc2::runtime::AnyObject = msg_send![&*alert, addButtonWithTitle: &*NSString::from_str("Clear History")];
            let _: *mut objc2::runtime::AnyObject = msg_send![&*alert, addButtonWithTitle: &*NSString::from_str("Keep")];
            // (a modal alert stays under windows that float, as Skyshot's do: they step down
            // under it meanwhile, as the welcome does for a folder picker)
            let windows: Retained<objc2::runtime::AnyObject> = msg_send![&*app, windows];
            let n: usize = msg_send![&*windows, count];
            let mut lowered = Vec::new();
            for k in 0..n {
                let w: *mut objc2::runtime::AnyObject = msg_send![&*windows, objectAtIndex: k];
                let level: isize = msg_send![w, level];
                if level >= LEVEL_FLOAT {
                    let _: () = msg_send![w, setLevel: 0isize];
                    lowered.push((Retained::retain(w), level));
                }
            }
            let r: isize = msg_send![&*alert, runModal];
            for (w, level) in lowered.into_iter().filter_map(|(w, l)| w.map(|w| (w, l))) {
                let _: () = msg_send![&*w, setLevel: level];
            }
            // (NSAlertFirstButtonReturn)
            r == 1000
        },
    };
    let cleared = clear && crate::history::clear();
    sync::note(if cleared { "Taken out of the group; the clipboard history was cleared" } else { "Taken out of the group" });
    super::log(&format!("taken out of the group by {who}; history cleared: {cleared}"));
}

/// Ends renaming a computer: with `keep`, the typed name is given to it on every computer of
/// the group; else it stays as it was.
fn end_editing(w: &mut Win, keep: bool) {
    w.view.caret = None;
    if let Some((id, typed)) = w.view.editing.take() {
        if keep {
            sync::rename(id.as_deref(), &typed);
        }
    }
    w.render();
}

/// What a click or a key asks for; done after the window's state is let go.
enum Act {
    None,
    Close,
    Join(String),
}

fn click(w: &mut Win, item: Item) -> Act {
    // (a click anywhere else ends the renaming and keeps the name; a click on the row being
    // renamed leaves it be; a click on another row renames that one next)
    if w.view.editing.is_some() {
        let editing = w.view.editing.as_ref().map(|e| e.0.clone());
        if matches!(item, Item::Name(n) if crate::ui::devices::row_of(&w.view, n).map(|r| r.0) == editing) {
            return Act::None;
        }
        end_editing(w, true);
    }
    match (item, w.view.page) {
        (Item::RemoveYes, _) => {
            match w.view.removing.take().map(|r| r.0) {
                Some(Some(id)) => sync::remove(&id),
                Some(None) => sync::leave(),
                None => {}
            }
            w.render();
        }
        (Item::RemoveNo, _) => {
            w.view.removing = None;
            w.render();
        }
        (Item::Name(n), Page::Main) => {
            w.view.removing = None;
            w.view.editing = crate::ui::devices::row_of(&w.view, n);
            w.view.caret = None;
            w.render();
        }
        (Item::Close, _) => return Act::Close,
        (Item::ShareClip, _) => {
            crate::config::update(|c| c.share_clip = !c.share_clip);
            w.view.share_clip = crate::config::get().share_clip;
            // (off: text from the others is refused here too)
            crate::sync::take_text(w.view.share_clip);
            // (its knob travels in the shared drawing: frames while it does)
            w.render();
        }
        (Item::SharePictures, _) => {
            crate::config::update(|c| c.share_pictures = !c.share_pictures);
            w.view.share_pictures = crate::config::get().share_pictures;
            // (off: screenshots from the others are refused here too)
            sync::take_pictures(w.view.share_pictures);
            w.render();
        }
        (Item::Primary, Page::Main) => {
            if sync::open_pairing().is_some() {
                w.go(Page::Code);
            } else {
                w.render();
            }
        }
        (Item::Primary, Page::Code) => {
            sync::close_pairing();
            w.go(Page::Main);
        }
        (Item::Primary, Page::Join) if w.view.typed.len() == 6 => {
            w.view.error.clear();
            w.started = Instant::now();
            w.go(Page::Joining);
            // (its bar travels on the frames, not on the half-second look: smooth; not with
            // less motion)
            if !crate::ui::anim::reduced() {
                super::start_timer(super::Timer::DevicesFrame, 0.015);
            }
            return Act::Join(w.view.typed.clone());
        }
        (Item::Secondary, Page::Main) if w.view.sync.in_group => {
            sync::leave();
            w.render();
        }
        (Item::Secondary, Page::Main) => {
            w.view.typed.clear();
            w.view.error.clear();
            w.go(Page::Join);
        }
        (Item::Secondary, Page::Join) => {
            sync::cancel_join();
            w.go(Page::Main);
        }
        _ => {}
    }
    Act::None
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
            Ev::MouseMove(x, y) => {
                w.mouse = Some((x, y));
                let h = w.item_at(x, y);
                if h != w.view.hover {
                    w.view.hover = h;
                    w.render();
                }
                Act::None
            }
            Ev::Exited => {
                w.mouse = None;
                // (a button held down while the pointer left: given up, it eases back)
                crate::ui::devices::release();
                w.view.hover = None;
                w.render();
                Act::None
            }
            // A button held down shows so at once; it acts when let go, as before.
            Ev::MouseDown(x, y) => {
                crate::ui::devices::press(w.item_at(x, y));
                w.render();
                Act::None
            }
            // (let go: what was held eases back, drawn and given frames, before it acts)
            Ev::MouseUp(x, y) => match {
                crate::ui::devices::release();
                w.render();
                w.item_at(x, y)
            } {
                // (a click in the name being typed puts the caret there)
                Some(Item::Name(n)) if w.view.editing.is_some() && crate::ui::devices::row_of(&w.view, n).map(|r| r.0) == w.view.editing.as_ref().map(|e| e.0.clone()) => {
                    w.view.caret = Some(crate::ui::devices::caret_at(&w.view, x as f32 / w.s - M, w.s));
                    w.render();
                    Act::None
                }
                Some(i) => click(w, i),
                // (a click on no button while renaming keeps the name, as a click elsewhere does)
                None => {
                    if w.view.editing.is_some() {
                        end_editing(w, true);
                    }
                    Act::None
                }
            },
            // A right click (two fingers on a trackpad) on a computer asks whether to take it
            // out of the group.
            Ev::RightUp(x, y) => {
                if let Some(Item::Name(n)) = w.item_at(x, y) {
                    if w.view.editing.is_some() {
                        end_editing(w, false);
                    }
                    w.view.removing = crate::ui::devices::row_of(&w.view, n);
                    w.render();
                }
                Act::None
            }
            Ev::Key(k) if w.view.removing.is_some() && k.code == 53 => {
                w.view.removing = None;
                w.render();
                Act::None
            }
            // Renaming a computer: letters, Delete, Cmd+V at the caret; the arrows, Home and End
            // (also Cmd+arrows) move it, Fn+Delete takes the letter after it; Return keeps the
            // name, Esc does not.
            Ev::Key(k) if w.view.editing.is_some() => {
                let len = w.view.editing.as_ref().map(|e| e.1.chars().count()).unwrap_or(0);
                let at = crate::ui::devices::caret(&w.view);
                match k.code {
                    36 | 76 => end_editing(w, true),
                    53 => end_editing(w, false),
                    123 if k.cmd => w.view.caret = Some(0),
                    124 if k.cmd => w.view.caret = Some(len),
                    123 => w.view.caret = Some(at.saturating_sub(1)),
                    124 => w.view.caret = Some((at + 1).min(len)),
                    115 | 126 => w.view.caret = Some(0),
                    119 | 125 => w.view.caret = Some(len),
                    117 => {
                        if let Some((_, typed)) = w.view.editing.as_mut() {
                            let mut chars: Vec<char> = typed.chars().collect();
                            if at < chars.len() {
                                chars.remove(at);
                            }
                            *typed = chars.into_iter().collect();
                        }
                    }
                    _ => {
                        if let Some((_, typed)) = w.view.editing.as_mut() {
                            // (typed at the caret: a name of at most 40 characters takes no more)
                            let mut chars: Vec<char> = typed.chars().collect();
                            let mut at = at;
                            if k.code == 51 {
                                if at > 0 {
                                    chars.remove(at - 1);
                                    at -= 1;
                                }
                            } else {
                                let add: Vec<char> = if k.cmd && k.plain.eq_ignore_ascii_case("v") {
                                    clipboard_text().chars().collect()
                                } else if !k.cmd && !k.ctrl {
                                    // (arrows and other function keys type characters of the
                                    // private area: not a name)
                                    k.chars.chars().filter(|c| !c.is_control() && !('\u{f700}'..='\u{f8ff}').contains(c)).collect()
                                } else {
                                    vec![]
                                };
                                let add: Vec<char> = add.into_iter().take(40usize.saturating_sub(chars.len())).collect();
                                chars.splice(at..at, add.iter().copied());
                                at += add.len();
                            }
                            *typed = chars.into_iter().collect();
                            w.view.caret = Some(at);
                        }
                    }
                }
                w.render();
                Act::None
            }
            Ev::Key(k) if w.view.page != Page::Joining => {
                // Typing the code: digits, Delete, Cmd+V; Return joins; Esc goes back or closes.
                if w.view.page == Page::Join && !k.cmd {
                    if let Some(c) = k.chars.chars().next().filter(|c| c.is_ascii_digit()) {
                        if w.view.typed.len() < 6 {
                            w.view.typed.push(c);
                            w.view.error.clear();
                        }
                        w.render();
                        return Act::None;
                    }
                    if k.code == 51 {
                        w.view.typed.pop();
                        w.render();
                        return Act::None;
                    }
                }
                if w.view.page == Page::Join && k.cmd && k.plain.eq_ignore_ascii_case("v") {
                    w.view.typed = clipboard_digits();
                    w.render();
                    return Act::None;
                }
                match k.code {
                    36 | 76 => click(w, Item::Primary),
                    53 if w.view.page == Page::Main => Act::Close,
                    53 => click(w, if w.view.page == Page::Code { Item::Primary } else { Item::Secondary }),
                    _ => Act::None,
                }
            }
            _ => Act::None,
        }
    });
    perform(act);
}

fn perform(act: Act) {
    match act {
        Act::None => {}
        Act::Close => close(),
        Act::Join(code) => {
            std::thread::spawn(move || {
                let done = match sync::join(&code) {
                    Ok(_) => (true, String::new()),
                    Err(e) => (false, e),
                };
                super::devices_joined(Box::into_raw(Box::new(done)) as usize);
            });
        }
    }
}

/// Joining is over (on the main thread): back to the list, or the reason on the Join page.
pub fn joined(ptr: usize) {
    if ptr == 0 {
        return;
    }
    let (ok, why) = unsafe { *Box::from_raw(ptr as *mut (bool, String)) };
    WIN.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(w) = g.as_mut() {
                if ok {
                    w.view.page = Page::Main;
                } else {
                    super::log(&format!("devices: could not join: {why}"));
                    w.view.page = Page::Join;
                    w.view.error = why;
                }
                w.render();
            }
        }
    });
}

/// Frames while something in the window moves (the tile, a switch's knob, a press easing
/// back, a row gliding or coming, a new page arriving); a timer already running is left be.
fn glide() {
    if crate::ui::devices::animating() && !super::timer_on(super::Timer::DevicesFrame) {
        super::start_timer(super::Timer::DevicesFrame, 0.015);
    }
}

/// One frame of the gliding tile, a switch's knob, or the joining bar; the frames stop when
/// nothing of them moves (the bar: once the page is another).
pub fn frame() {
    let joining = WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return false };
        let Some(w) = g.as_mut() else { return false };
        let joining = w.view.page == Page::Joining && !crate::ui::anim::reduced();
        if joining {
            w.view.phase = (w.started.elapsed().as_millis() % 1600) as f32 / 1600.0;
        }
        w.render();
        joining
    });
    if !crate::ui::devices::animating() && !joining {
        super::stop_timer(super::Timer::DevicesFrame);
    }
}

/// The timer that keeps the window current (computers, the code's time, the bar).
pub fn tick() {
    WIN.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(w) = g.as_mut() {
                w.view.phase = (w.started.elapsed().as_millis() % 1600) as f32 / 1600.0;
                // (the code ran out, or someone joined with it: back to the list)
                if w.view.page == Page::Code && sync::view().code.is_none() {
                    w.view.page = Page::Main;
                }
                w.render();
            }
        }
    });
}

/// For the tests: the middle of an item of the window, in the view's pixels.
fn at_item(item: Item) -> Option<(i32, i32)> {
    WIN.with(|c| {
        let g = c.borrow();
        let w = g.as_ref()?;
        let (_, r) = items(&w.view).into_iter().find(|(i, _)| *i == item)?;
        Some((((r[0] + r[2] / 2.0 + M) * w.s) as i32, ((r[1] + r[3] / 2.0 + M) * w.s) as i32))
    })
}

/// For the tests: the pointer put on the second computer's row, then whether the tile is on
/// its way and the window is given frames, now and a little later.
pub fn test_glide() {
    if let Some((x, y)) = at_item(Item::Name(1)) {
        event(Ev::MouseMove(x, y));
    }
    super::log(&format!("devices glide: on the row, moving {} frames {}", crate::ui::devices::animating(), super::timer_on(super::Timer::DevicesFrame)));
    super::later(0.6, || super::log(&format!("devices glide: after 0.6 s, moving {} frames {}", crate::ui::devices::animating(), super::timer_on(super::Timer::DevicesFrame))));
}

/// For the tests: opens the window on a page by itself (`SKYSHOT_DEVICES_TEST`: add opens "Add
/// device", join types `SKYSHOT_SYNC_CODE` and joins), and saves a picture of the screen.
pub fn test_drive(what: String, dir: std::path::PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    open();
    let snap = move |name: &str| {
        if let Some(s) = capture::screens().first() {
            if let Some((w, h, px)) = capture::capture_points(s.x, s.y, s.w, s.h) {
                let img = crate::output::Image { w: w as u32, h: h as u32, px };
                let _ = std::fs::write(dir.join(name), crate::output::encode_png(&img).unwrap_or_default());
            }
        }
    };
    let (a, b) = (snap.clone(), snap);
    super::later(1.0, move || {
        a("devices-1.png");
        let act = WIN.with(|c| {
            let mut g = c.borrow_mut();
            let w = g.as_mut()?;
            Some(match what.as_str() {
                "add" => click(w, Item::Primary),
                "join" => {
                    click(w, Item::Secondary);
                    w.view.typed = super::test_env("SKYSHOT_SYNC_CODE").ok_or(()).unwrap_or_default();
                    click(w, Item::Primary)
                }
                _ => Act::None,
            })
        });
        if let Some(a) = act {
            perform(a);
        }
    });
    super::later(6.0, move || b("devices-2.png"));
    // (`SKYSHOT_DEVICES_GLIDE_AT=seconds`: then the pointer on a row, and the tile's frames)
    if let Some(at) = super::test_env("SKYSHOT_DEVICES_GLIDE_AT").ok_or(()).ok().and_then(|v| v.parse::<f64>().ok()) {
        super::later(at, test_glide);
    }
    // (`SKYSHOT_DEVICES_RENAME_AT=seconds`: then renaming by clicks and keys, as the hand
    // would: the second computer of the list gets `SKYSHOT_DEVICES_RENAME` (a letter too many
    // typed and taken back, Return keeps it), this one "Mac Studio" (its old name deleted, a
    // click on nothing keeps it), and a third try on the second is called off with Esc)
    if let Some(at) = super::test_env("SKYSHOT_DEVICES_RENAME_AT").ok_or(()).ok().and_then(|v| v.parse::<f64>().ok()) {
        let new = super::test_env("SKYSHOT_DEVICES_RENAME").ok_or(()).unwrap_or_else(|_| "Studio PC".into());
        let key = |code: u16, c: &str| Ev::Key(super::surface::KeyEv { code, chars: c.into(), plain: c.into(), cmd: false, shift: false, ctrl: false, opt: false });
        let typing = move |t: &str| {
            for c in t.chars() {
                event(key(0, &c.to_string()));
            }
        };
        let click_row = |n: usize| {
            let act = WIN.with(|c| c.borrow_mut().as_mut().map(|w| click(w, Item::Name(n))));
            if let Some(a) = act {
                perform(a);
            }
        };
        let shown = || WIN.with(|c| c.borrow().as_ref().map(|w| format!("{:?}", w.view.editing)).unwrap_or_default());
        let caret = || WIN.with(|c| c.borrow().as_ref().map(|w| crate::ui::devices::caret(&w.view)).unwrap_or(0));
        super::later(at, move || {
            let v = sync::view();
            super::log(&format!("rename test: before, this computer {:?}, the others {:?}", v.name, v.peers.iter().map(|p| &p.name).collect::<Vec<_>>()));
            click_row(1);
            super::log(&format!("rename test: editing {}", shown()));
            for _ in 0..40 {
                event(key(51, "\u{7f}"));
            }
            typing(&new);
            typing("x");
            event(key(51, "\u{7f}"));
            // (the caret: three letters back, a dash typed there and taken back; Home, a star
            // typed at the start and taken out with Fn+Delete; End)
            for _ in 0..3 {
                event(key(123, "\u{f702}"));
            }
            typing("-");
            super::log(&format!("rename test: a dash at the caret {} caret {}", shown(), caret()));
            event(key(51, "\u{7f}"));
            event(key(115, "\u{f729}"));
            typing("*");
            super::log(&format!("rename test: a star at the start {} caret {}", shown(), caret()));
            event(key(115, "\u{f729}"));
            event(key(117, "\u{f728}"));
            event(key(119, "\u{f72b}"));
            super::log(&format!("rename test: typed {} caret {}", shown(), caret()));
            // (a click near the field's left end puts the caret at the start)
            if let Some((x, y)) = at_item(Item::Name(1)) {
                let xs = WIN.with(|c| c.borrow().as_ref().map(|w| ((M + crate::ui::devices::FIELD_X + 9.0) * w.s) as i32)).unwrap_or(x);
                event(Ev::MouseUp(xs, y));
            }
            super::log(&format!("rename test: after a click at the field's start, caret {}", caret()));
            event(key(119, "\u{f72b}"));
            event(key(36, "\r"));
            super::log(&format!("rename test: after Return {}", shown()));
            click_row(0);
            for _ in 0..40 {
                event(key(51, "\u{7f}"));
            }
            typing("Mac Studio");
            event(Ev::MouseUp(1, 1));
            super::log(&format!("rename test: after a click on nothing {}", shown()));
            click_row(1);
            typing("zzz");
            event(key(53, "\u{1b}"));
            super::log(&format!("rename test: after Esc {}", shown()));
        });
        super::later(at + 2.0, || {
            let v = sync::view();
            super::log(&format!("rename test: after, this computer {:?}, the others {:?}", v.name, v.peers.iter().map(|p| &p.name).collect::<Vec<_>>()));
        });
    }
    // (`SKYSHOT_DEVICES_REMOVE_AT=seconds`: then a right click on the second computer, Esc,
    // another right click and a click on Remove, as the hand would)
    if let Some(at) = super::test_env("SKYSHOT_DEVICES_REMOVE_AT").ok_or(()).ok().and_then(|v| v.parse::<f64>().ok()) {
        super::later(at, || {
            let asks = || WIN.with(|c| c.borrow().as_ref().map(|w| format!("{:?}", w.view.removing)).unwrap_or_default());
            let v = sync::view();
            super::log(&format!("remove test: before, in a group {}, the others {:?}", v.in_group, v.peers.iter().map(|p| &p.name).collect::<Vec<_>>()));
            if let Some((x, y)) = at_item(Item::Name(1)) {
                event(Ev::RightUp(x, y));
                super::log(&format!("remove test: a right click asks {}", asks()));
                event(Ev::Key(super::surface::KeyEv { code: 53, chars: "\u{1b}".into(), plain: "\u{1b}".into(), cmd: false, shift: false, ctrl: false, opt: false }));
                super::log(&format!("remove test: after Esc {}", asks()));
                event(Ev::RightUp(x, y));
                if let Some((bx, by)) = at_item(Item::RemoveYes) {
                    event(Ev::MouseUp(bx, by));
                }
                super::log(&format!("remove test: after Remove {}", asks()));
            }
        });
        super::later(at + 2.0, || {
            let v = sync::view();
            super::log(&format!("remove test: after, in a group {}, the others {:?}", v.in_group, v.peers.iter().map(|p| &p.name).collect::<Vec<_>>()));
        });
    }
    // (`SKYSHOT_DEVICES_SWITCH_AT=seconds`: then a click on "Share copied text")
    if let Some(at) = super::test_env("SKYSHOT_DEVICES_SWITCH_AT").ok_or(()).ok().and_then(|v| v.parse::<f64>().ok()) {
        super::later(at, || {
            let act = WIN.with(|c| c.borrow_mut().as_mut().map(|w| click(w, Item::ShareClip)));
            if let Some(a) = act {
                perform(a);
            }
            super::log(&format!("devices test: share copied text is now {}", crate::config::get().share_clip));
        });
    }
    // (`SKYSHOT_DEVICES_PICTURES_AT=seconds`: then a click on "Share copied screenshots")
    if let Some(at) = super::test_env("SKYSHOT_DEVICES_PICTURES_AT").ok_or(()).ok().and_then(|v| v.parse::<f64>().ok()) {
        super::later(at, || {
            let act = WIN.with(|c| c.borrow_mut().as_mut().map(|w| click(w, Item::SharePictures)));
            if let Some(a) = act {
                perform(a);
            }
            super::log(&format!("devices test: share copied screenshots is now {}", crate::config::get().share_pictures));
        });
    }
}
