//! The first-run welcome on Windows. What it shows is the shared ui/welcome.rs; what its
//! switches, themes and folder do is what the tray panel's rows did (flyout.rs). Here: the
//! window, the mouse and keys, "Try it now" (the welcome steps aside for one capture and comes
//! back on the next step), and its motion: it fades in, a step slides in over the old one in
//! the direction of travel, the lit dot travels, switches slide, the illustrations move. The
//! keys are worked out by the shared `ui::welcome::key` (Tab, the arrows, Space, Enter, Esc).

use super::{flyout, overlay, rec, scroll, settings};
use crate::glass::{self, Layer};
use crate::ui::anim;
use crate::ui::welcome::{draw, items, key, knob_targets, pages, pick, Item, Key, Press, View, H, HEAD, M, W};
use crate::{capture, config, wide};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::Once;
use std::time::Instant;
use tiny_skia::Pixmap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_MOUSELEAVE: u32 = 0x02A3;
/// The frames of whatever is moving.
const T_FRAME: usize = 1;
/// A slow look: has the capture that "Try it now" opened ended?
const T_WATCH: usize = 2;
/// A moment after the window hid, the capture opens (so that the welcome is not in it).
const T_TRY: usize = 3;

struct Win {
    hwnd: HWND,
    layer: Layer,
    bd: Option<Pixmap>,
    s: f32,
    x: i32,
    y: i32,
    view: View,
    tracking: bool,
    last: Instant,
    /// How far the window has faded in, 0 to 1.
    shown: f32,
    /// The picture before the step changed, how far the new one has come over it, and the
    /// direction of travel (1 forward, -1 back).
    old: Option<Vec<u8>>,
    cross: f32,
    dir: f32,
    ticking: bool,
    /// "Try it now" is on: the window is hidden until the capture ends.
    trying: bool,
    /// The capture of "Try it now" has been opened (before that, no capture being open does
    /// not mean it is over).
    try_open: bool,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
}

impl Win {
    /// Moves what is moving by the time since the last frame, draws, and shows. Asks for
    /// frames while anything still moves.
    fn render(&mut self) {
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        let mut moving = false;
        for (k, t) in self.view.knobs.iter_mut().zip(knob_targets()) {
            moving |= anim::approach(k, t, dt, 0.14);
        }
        moving |= anim::approach(&mut self.view.hover_a, 1.0, dt, anim::HOVER_IN);
        moving |= anim::approach(&mut self.shown, 1.0, dt, anim::ARRIVE_S);
        moving |= anim::approach(&mut self.cross, 1.0, dt, 0.22);
        moving |= anim::approach(&mut self.view.dot, self.view.page as f32, dt, 0.2);
        self.view.slide = self.dir * 24.0 * (1.0 - anim::ease_out(self.cross));
        if anim::reduced() {
            self.view.time = 100.0;
        } else {
            self.view.time += dt;
            moving |= self.view.moving();
        }
        let (lw, lh) = (self.layer.w, self.layer.h);
        draw(self.layer.bytes(), lw, lh, self.s, &self.view, self.bd.as_ref());
        // (the menu step's small pictures begin to move while they are drawn: asked again)
        if !anim::reduced() {
            moving |= self.view.moving();
        }
        if self.cross < 1.0 {
            if let Some(old) = &self.old {
                anim::blend_from(self.layer.bytes(), old, anim::ease_out(self.cross));
            }
        } else {
            self.old = None;
        }
        // (it rises a little as it fades in)
        let a = anim::ease_out(self.shown);
        let rise = ((1.0 - a) * anim::RISE * self.s) as i32;
        self.layer.present(self.hwnd, self.x, self.y + rise, (a * 255.0) as u8);
        unsafe {
            if moving && !self.ticking {
                SetTimer(self.hwnd, T_FRAME, 15, None);
                self.ticking = true;
            } else if !moving && self.ticking {
                KillTimer(self.hwnd, T_FRAME);
                self.ticking = false;
            }
        }
    }

    fn item_at(&self, mx: i32, my: i32) -> Option<Item> {
        let (x, y) = (mx as f32 / self.s - M, my as f32 / self.s - M);
        // (the content may still be sliding: its items are where they will be)
        let mut v = self.view.clone();
        v.slide = 0.0;
        items(&v, self.s).into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }

    fn go(&mut self, page: usize) {
        if page == self.view.page || page >= pages().len() {
            return;
        }
        // (the picture as it is now stays under the new step while that comes in)
        self.old = Some(self.layer.bytes().to_vec());
        self.cross = 0.0;
        self.dir = if page > self.view.page { 1.0 } else { -1.0 };
        self.view.page = page;
        self.view.time = 0.0;
        self.view.hover = None;
        self.view.warn = false;
        // (the keyboard's place was on a part of the step that is gone)
        self.view.focus = None;
        self.render();
    }

    /// The window came onto a screen of another scale (WM_DPICHANGED): laid out, drawn and put
    /// there at that scale, as large to the eye as before, its glass taken again where it now
    /// stands. (Hidden while "Try it now" runs, it is drawn when it comes back.)
    fn rescale(&mut self, s: f32, layer: Layer, x: i32, y: i32) {
        let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
        (self.s, self.layer, self.x, self.y) = (s, layer, x, y);
        // (the picture a step slides in over was of the old size)
        (self.old, self.cross) = (None, 1.0);
        if !self.trying {
            self.bd = super::layer::glass_behind(self.hwnd, x + m, y + m, pw, ph).or(self.bd.take());
            self.render();
        }
    }

    /// The blurred screen behind the window, as it is now (the window must not be showing).
    fn take_backdrop(&mut self) {
        let (pw, ph, m) = ((W * self.s) as i32, (H * self.s) as i32, (M * self.s).round() as i32);
        self.bd = capture::capture_rect(self.x + m, self.y + m, pw, ph, false).and_then(|shot| glass::backdrop(&shot.px, shot.w as usize, shot.h as usize, 0, 0, pw, ph));
    }
}

pub fn is_open() -> bool {
    WIN.with(|w| w.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// The window's size in pixels at a scale.
fn size_at(s: f32) -> (i32, i32) {
    (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32)
}

/// Opens the welcome in the middle of the screen the pointer is on, on its first step (or on
/// `page`, for the tests). Open already, it comes to the front.
pub fn open(page: usize) {
    if is_open() {
        WIN.with(|c| {
            if let Ok(g) = c.try_borrow() {
                if let Some(w) = g.as_ref() {
                    unsafe {
                        SetForegroundWindow(w.hwnd);
                    }
                }
            }
        });
        return;
    }
    // (from here on the settings file exists: the welcome shows by itself only once)
    config::update(|_| {});
    unsafe {
        // (less motion, when Windows is set so)
        let mut on: i32 = 1;
        SystemParametersInfoW(0x1042 /* SPI_GETCLIENTAREAANIMATION */, 0, &mut on as *mut i32 as *mut _, 0);
        anim::set_reduced(on == 0);

        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let s = crate::scale_at((wa.left + wa.right) / 2, (wa.top + wa.bottom) / 2);
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let (x, y) = ((wa.left + wa.right - ww) / 2, (wa.top + wa.bottom - wh) / 2);

        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotWelcome");
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            wc.hIcon = LoadIconW(hinst, 1 as *const u16);
            RegisterClassW(&wc);
        });
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_APPWINDOW, class.as_ptr(), wide("Welcome to Skyshot").as_ptr(), WS_POPUP, x, y, ww, wh, null_mut(), null_mut(), hinst, null_mut());
        let Some(layer) = (if hwnd.is_null() { None } else { Layer::new(ww, wh) }) else { return };
        let mut view = View::new();
        view.page = page.min(pages().len() - 1);
        view.dot = view.page as f32;
        let mut w = Win { hwnd, layer, bd: None, s, x, y, view, tracking: false, last: Instant::now(), shown: 0.0, old: None, cross: 1.0, dir: 1.0, ticking: false, trying: false, try_open: false };
        w.take_backdrop();
        w.render();
        WIN.with(|c| *c.borrow_mut() = Some(w));
        SetTimer(hwnd, T_WATCH, 300, None);
        ShowWindow(hwnd, SW_SHOW);
        // (Windows may refuse the front to a program that was not just clicked: on top for a
        // moment brings it over the other windows all the same)
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        SetForegroundWindow(hwnd);
    }
}

pub fn close() {
    if let Some(w) = WIN.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        unsafe {
            KillTimer(w.hwnd, T_FRAME);
            KillTimer(w.hwnd, T_WATCH);
            KillTimer(w.hwnd, T_TRY);
        }
        // (it fades out over 110 ms, taking no clicks: win/fade.rs)
        let a = (anim::ease_out(w.shown) * 255.0) as u8;
        super::fade::fade_out(w.hwnd, w.layer, w.x, w.y, a);
    }
}

/// Draws the window again, when it is open (something outside changed).
pub fn refresh() {
    WIN.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(w) = g.as_mut().filter(|w| !w.trying) {
                w.render();
            }
        }
    });
}

/// What a click or a key asks for; done after the window's state is let go (a folder picker
/// or the capture may open, and this window must be free to draw meanwhile).
enum Act {
    None,
    Close,
    Go(usize),
    /// Done on the last step: closes, and opens the Devices tab if that was asked for.
    Finish,
    Do(Item),
    /// The window has hidden: the capture opens.
    Capture,
    /// The capture has ended: the window comes back on the next step.
    Return,
}

fn perform(act: Act) {
    match act {
        Act::None => {}
        Act::Close => close(),
        Act::Go(p) => WIN.with(|c| {
            if let Some(w) = c.borrow_mut().as_mut() {
                w.go(p);
            }
        }),
        // (Devices was opened when "Set up now" was clicked; finishing only closes)
        Act::Finish => close(),
        Act::Capture => overlay::open(false),
        Act::Return => WIN.with(|c| {
            if let Some(w) = c.borrow_mut().as_mut() {
                w.trying = false;
                w.try_open = false;
                w.take_backdrop();
                w.shown = 0.0;
                w.last = Instant::now();
                let next = (w.view.page + 1).min(pages().len() - 1);
                w.view.page = next;
                w.view.dot = next as f32;
                w.view.time = 0.0;
                w.view.focus = None;
                w.render();
                unsafe {
                    ShowWindow(w.hwnd, SW_SHOW);
                    SetForegroundWindow(w.hwnd);
                }
            }
        }),
        Act::Do(item) => {
            match item {
                Item::Try => WIN.with(|c| {
                    if let Some(w) = c.borrow_mut().as_mut() {
                        w.trying = true;
                        w.try_open = false;
                        unsafe {
                            KillTimer(w.hwnd, T_FRAME);
                            w.ticking = false;
                            ShowWindow(w.hwnd, SW_HIDE);
                            SetTimer(w.hwnd, T_TRY, 160, None);
                        }
                    }
                }),
                Item::P(p) => flyout::click(p),
                Item::Guides => config::update(|c| c.guides = !c.guides),
                // (the menu step's choices: saved at once, as Settings > Menu saves them)
                Item::Menu(_) | Item::Look(_) | Item::See(_) | Item::Fav => {
                    pick(item);
                }
                // ("Set up now" opens Devices at once, above the welcome, which stays where it
                // was to be finished afterwards)
                Item::Devices(on) => {
                    WIN.with(|c| {
                        if let Some(w) = c.borrow_mut().as_mut() {
                            w.view.devices = on;
                        }
                    });
                    if on {
                        settings::open(Some(crate::ui::settings::DEVICES_TAB));
                    }
                }
                _ => {}
            }
            refresh();
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (mx, my) = ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32);
    let act = WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return None };
        let w = g.as_mut().filter(|w| w.hwnd == hwnd)?;
        let step = |w: &Win, by: i32| -> Act {
            let p = w.view.page as i32 + by;
            if p < 0 {
                Act::None
            } else if p as usize >= pages().len() {
                Act::Finish
            } else {
                Act::Go(p as usize)
            }
        };
        match msg {
            WM_MOUSEMOVE => {
                if !w.tracking {
                    let mut t: TRACKMOUSEEVENT = zeroed();
                    t.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
                    t.dwFlags = TME_LEAVE;
                    t.hwndTrack = hwnd;
                    TrackMouseEvent(&mut t);
                    w.tracking = true;
                }
                let h = w.item_at(mx, my);
                if h != w.view.hover {
                    w.view.hover = h;
                    w.view.hover_a = 0.0;
                    w.render();
                }
                Some(Act::None)
            }
            WM_MOUSELEAVE => {
                w.tracking = false;
                if w.view.hover.take().is_some() {
                    w.render();
                }
                Some(Act::None)
            }
            WM_SETCURSOR if (lp & 0xffff) as u32 == HTCLIENT => {
                SetCursor(LoadCursorW(null_mut(), if w.view.hover.is_some() { IDC_HAND } else { IDC_ARROW }));
                Some(Act::None)
            }
            WM_LBUTTONUP => Some(match w.item_at(mx, my) {
                Some(Item::Close) => Act::Close,
                Some(Item::Next) | Some(Item::Skip) => step(w, 1),
                Some(Item::Back) => step(w, -1),
                Some(i) => Act::Do(i),
                None => Act::None,
            }),
            // Esc closes (as skipping everything would); Enter and the arrows go through the
            // steps; Tab (Shift+Tab back) goes through the parts of a step, Space or Enter works
            // the one reached, and on a row of choices the arrows take the one beside.
            WM_KEYDOWN => {
                let k = match wp as u16 {
                    VK_ESCAPE => Some(Key::Esc),
                    VK_TAB if GetKeyState(VK_SHIFT as i32) < 0 => Some(Key::BackTab),
                    VK_TAB => Some(Key::Tab),
                    VK_LEFT => Some(Key::Left),
                    VK_RIGHT => Some(Key::Right),
                    VK_RETURN => Some(Key::Enter),
                    VK_SPACE => Some(Key::Space),
                    _ => None,
                };
                let before = w.view.focus;
                let press = k.map(|k| key(&mut w.view, w.s, k)).unwrap_or(Press::Nothing);
                Some(match press {
                    Press::Close => Act::Close,
                    Press::Step(by) => step(w, by),
                    Press::Do(item) => Act::Do(item),
                    Press::Nothing => {
                        if w.view.focus != before {
                            w.render();
                        }
                        Act::None
                    }
                })
            }
            WM_MOVE => {
                (w.x, w.y) = (mx, my);
                Some(Act::None)
            }
            // Onto a screen of another scale: drawn anew at it, where Windows puts it.
            super::layer::WM_DPICHANGED | super::layer::WM_DPI_LATER => {
                if let Some((s, layer, x, y)) = super::layer::rescaled(hwnd, wp, lp, w.s, size_at) {
                    w.rescale(s, layer, x, y);
                }
                Some(Act::None)
            }
            WM_TIMER => Some(match wp {
                T_TRY => {
                    KillTimer(hwnd, T_TRY);
                    w.try_open = true;
                    Act::Capture
                }
                // (the capture has not been opened yet: nothing to wait for the end of)
                T_WATCH if w.trying && !w.try_open => Act::None,
                T_WATCH if w.trying => {
                    if overlay::is_open() || rec::active() || scroll::active() {
                        Act::None
                    } else {
                        Act::Return
                    }
                }
                T_FRAME => {
                    w.render();
                    Act::None
                }
                _ => {
                    if w.view.knobs != knob_targets() {
                        w.render();
                    }
                    Act::None
                }
            }),
            WM_CLOSE => Some(Act::Close),
            _ => None,
        }
    });
    match act {
        Some(a) => {
            perform(a);
            0
        }
        None => {
            // (it came while the window was busy: taken when it is free)
            if msg == super::layer::WM_DPICHANGED || msg == super::layer::WM_DPI_LATER {
                super::layer::dpi_later(hwnd, msg, wp);
                return 0;
            }
            if msg == WM_NCHITTEST {
                let at = WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|w| (w.x, w.y, w.s))));
                if let Some((wx, wy, s)) = at {
                    let (x, y) = ((mx - wx) as f32 / s - M, (my - wy) as f32 / s - M);
                    if (0.0..HEAD).contains(&y) && (0.0..W - 60.0).contains(&x) {
                        return HTCAPTION as LRESULT;
                    }
                }
                return HTCLIENT as LRESULT;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

/// Renders one step of the welcome to a PNG without showing it (`skyshot --selftest-welcome
/// file.png`; `SKYSHOT_WELCOME_PAGE` picks the step, `SKYSHOT_WELCOME_TIME` the moment of its
/// illustration in seconds). For the menu step, in test mode: `SKYSHOT_WELCOME_HOVER` (0 to 2)
/// is the tile the pointer is on, `SKYSHOT_WELCOME_FOCUS` (a number) how many times Tab was
/// pressed; its small pictures move on the clock, so a moment of theirs is waited for.
#[allow(unused_unsafe)]
pub fn selftest(path: &str) {
    let mut view = View::new();
    view.page = std::env::var("SKYSHOT_WELCOME_PAGE").ok().and_then(|v| v.parse().ok()).unwrap_or(0usize).min(pages().len() - 1);
    view.dot = view.page as f32;
    view.time = std::env::var("SKYSHOT_WELCOME_TIME").ok().and_then(|v| v.parse().ok()).unwrap_or(100.0);
    view.hover = crate::test_env("SKYSHOT_WELCOME_HOVER").and_then(|v| v.parse().ok()).map(Item::Menu);
    for _ in 0..crate::test_env("SKYSHOT_WELCOME_FOCUS").and_then(|v| v.parse().ok()).unwrap_or(0usize) {
        key(&mut view, 1.0, Key::Tab);
    }
    unsafe {
        let s = crate::selftest_scale();
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
        let Some(shot) = crate::selftest_behind(300, 200, ww, wh) else { return };
        let bd = glass::backdrop(&shot.px, ww as usize, wh as usize, m, m, pw, ph);
        let Some(mut layer) = Layer::new(ww, wh) else { return };
        draw(layer.bytes(), ww, wh, s, &view, bd.as_ref());
        if view.current() == crate::ui::welcome::Page::Menu && view.time < 50.0 {
            // (the first drawing started the picture's motion; this one shows that moment of it)
            std::thread::sleep(std::time::Duration::from_secs_f32(view.time.clamp(0.0, 5.0)));
            view.time += 0.001;
            draw(layer.bytes(), ww, wh, s, &view, bd.as_ref());
        }
        crate::selftest_save(path, &shot.px, layer.bytes(), ww, wh);
    }
}
