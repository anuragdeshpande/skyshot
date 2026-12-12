//! The Settings window on Windows. What it shows is the shared ui/settings.rs; what its rows
//! do is what the tray panel's rows did (flyout.rs). Here: the window, the mouse and keys, and
//! its motion: it fades in, switches slide, the highlight under the pointer fades, and a
//! tab's content slides in over the old one. And the live preview of the Appearance tab
//! (ui/setlive.rs): a second window, owned by this one, that slides out from its edge on the
//! side of the screen that has room, follows it when it is moved, and is drawn for every
//! frame of the screen while something in it moves.

use super::flyout;
use crate::glass::{self, Layer};
use crate::ui::anim;
use crate::ui::panel::{capturing, Item as PItem};
use crate::ui::setlive;
use crate::ui::settings::{draw, items, switches, Item, View, DEVICES_TAB, H, HEAD, LINKS, LOOK_TAB, M, TABS, W};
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
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_MOUSELEAVE: u32 = 0x02A3;
/// The frames of whatever is moving.
const T_FRAME: usize = 1;
/// A slow look at what may have changed outside (devices, an update check).
const T_WATCH: usize = 2;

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
    /// The picture before the tab changed, and how far the new one has come over it.
    old: Option<Vec<u8>>,
    cross: f32,
    ticking: bool,
    /// The slider for the number of history entries is being dragged.
    sliding: bool,
    /// Something of the window itself moved at the last drawing (not only the preview).
    own_moving: bool,
    /// The live preview's window, once the Appearance tab was shown where there is room.
    side: Option<Side>,
    /// Frames at the screen's own rate, while the preview moves.
    pacer: Option<super::overlay::Pacer>,
}

/// The window of the live preview beside the Settings window.
struct Side {
    hwnd: HWND,
    layer: Layer,
    bd: Option<Pixmap>,
    /// On the right of the Settings window (else on its left), and how wide the panel is
    /// (design units).
    right: bool,
    w: f32,
    /// Where the Settings window stood when this was made (it is made anew when that moves
    /// to where another side or width is called for).
    made_at: (i32, i32),
    shown: bool,
    tracking: bool,
}

impl Drop for Side {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

/// The side of the Settings window at (x, y) the preview stands on, and how wide it is there:
/// the right when it has room for all of it, else the side with more room; None when neither
/// has room for the least of it.
fn side_place(hwnd: HWND, x: i32, s: f32) -> Option<(bool, f32)> {
    unsafe {
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let (l, r) = (x as f32 + M * s, x as f32 + (M + W) * s);
        let (room_l, room_r) = ((l - wa.left as f32) / s, (wa.right as f32 - r) / s);
        let (wl, wr) = (setlive::width(room_l), setlive::width(room_r));
        match (wl, wr) {
            (_, Some(w)) if w >= setlive::WIDE || room_r >= room_l => Some((true, w)),
            (Some(w), _) => Some((false, w)),
            (None, Some(w)) => Some((true, w)),
            _ => None,
        }
    }
}

unsafe extern "system" fn side_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (mx, my) = ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32);
    match msg {
        WM_MOUSEACTIVATE => return 3, // MA_NOACTIVATE
        // The pointer tries the menu in the picture; a click there is nobody's.
        WM_MOUSEMOVE | WM_MOUSELEAVE => {
            WIN.with(|c| {
                let Ok(mut g) = c.try_borrow_mut() else { return };
                let Some(w) = g.as_mut() else { return };
                let Some(side) = w.side.as_mut().filter(|sd| sd.hwnd == hwnd) else { return };
                if msg == WM_MOUSELEAVE {
                    side.tracking = false;
                    setlive::pointer(None);
                } else {
                    if !side.tracking {
                        let mut t: TRACKMOUSEEVENT = zeroed();
                        t.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
                        t.dwFlags = TME_LEAVE;
                        t.hwndTrack = hwnd;
                        TrackMouseEvent(&mut t);
                        side.tracking = true;
                    }
                    setlive::pointer(Some((mx, my)));
                }
                w.frame();
            });
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
    /// The tab the window was on when it was last closed.
    static LAST_TAB: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn knob_targets() -> [f32; crate::ui::settings::SWITCHES] {
    switches().map(|on| if on { 1.0 } else { 0.0 })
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
        moving |= anim::approach(&mut self.view.hover_a, 1.0, dt, 0.09);
        moving |= anim::approach(&mut self.shown, 1.0, dt, 0.16);
        moving |= anim::approach(&mut self.cross, 1.0, dt, 0.18);
        self.view.slide = 10.0 * (1.0 - anim::ease_out(self.cross));
        // The panel glides to the tab's own height (fast at first, settling at the end).
        let want = crate::ui::settings::tab_height(&self.view, self.s);
        if self.view.height <= 0.0 || anim::reduced() {
            self.view.height = want;
        } else if (self.view.height - want).abs() > 0.5 {
            self.view.height += (want - self.view.height) * (dt * 16.0).min(1.0);
            moving = true;
        } else {
            self.view.height = want;
        }
        moving |= crate::update::checking();
        let (lw, lh) = (self.layer.w, self.layer.h);
        draw(self.layer.bytes(), lw, lh, self.s, &self.view, self.bd.as_ref());
        // (options of the Appearance tab are opening or shutting, or a preset's picture plays)
        moving |= crate::ui::settings::animating();
        if self.cross < 1.0 {
            if let Some(old) = &self.old {
                anim::blend_from(self.layer.bytes(), old, anim::ease_out(self.cross));
            }
        } else {
            self.old = None;
        }
        // (it rises a little as it fades in)
        let a = anim::ease_out(self.shown);
        let rise = ((1.0 - a) * 10.0 * self.s) as i32;
        self.layer.present(self.hwnd, self.x, self.y + rise, (a * 255.0) as u8);
        self.own_moving = moving;
        unsafe {
            if moving && !self.ticking {
                SetTimer(self.hwnd, T_FRAME, 15, None);
                self.ticking = true;
            } else if !moving && self.ticking {
                KillTimer(self.hwnd, T_FRAME);
                self.ticking = false;
            }
        }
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

    /// The live preview: made when the Appearance tab is first shown where the screen has
    /// room beside the window, slid out from the window's edge (and back on another tab),
    /// drawn, and given frames at the screen's rate while something in it moves.
    fn render_side(&mut self) {
        let want = setlive::LIVE_HERE && self.view.tab == LOOK_TAB;
        let out = setlive::shown(want);
        if out <= 0.0 && !want {
            if let Some(side) = self.side.as_mut().filter(|sd| sd.shown) {
                side.shown = false;
                unsafe {
                    ShowWindow(side.hwnd, SW_HIDE);
                }
                setlive::pointer(None);
            }
            self.pacer = None;
            return;
        }
        // (made anew where the window was moved to another side's room)
        let place = side_place(self.hwnd, self.x, self.s);
        if self.side.as_ref().map(|sd| sd.made_at != (self.x, self.y) && place != Some((sd.right, sd.w))).unwrap_or(false) {
            self.side = None;
        }
        if self.side.is_none() {
            let Some((right, w)) = place else { return };
            self.side = self.make_side(right, w);
        }
        let (s, hh, x, y, lw_main) = (self.s, crate::ui::settings::shown_height(&self.view, self.s), self.x, self.y, self.layer.w);
        // (what the pointer is on in the window plays in the picture)
        setlive::point(if want { self.view.hover.and_then(crate::ui::settings::opt_of) } else { None }, s);
        let Some(side) = self.side.as_mut() else { return };
        side.made_at = (x, y);
        let (lw, lh) = (side.layer.w, side.layer.h);
        setlive::draw(side.layer.bytes(), lw, lh, s, side.right, side.w, hh, side.bd.as_ref());
        // It slides out from under the window's edge: so much of it shows as has come out.
        let vis = ((anim::ease_out(out) * lw as f32).round() as i32).clamp(1, lw);
        let alpha = ((out * 3.0).min(1.0) * anim::ease_out(self.shown) * 255.0) as u8;
        let m = (M * s).round() as i32;
        if side.right {
            side.layer.present_slice(side.hwnd, x + lw_main - m, y, lw - vis, vis, alpha);
        } else {
            side.layer.present_slice(side.hwnd, x + m - vis, y, 0, vis, alpha);
        }
        if !side.shown {
            side.shown = true;
            unsafe {
                ShowWindow(side.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        if setlive::animating() {
            if self.pacer.is_none() {
                self.pacer = Some(super::overlay::Pacer::start(self.hwnd));
            }
        } else {
            self.pacer = None;
        }
    }

    /// The preview's window: owned by this one (above it, moved and hidden with it), never
    /// taking the keyboard, with the blurred screen behind it for its glass.
    fn make_side(&self, right: bool, w: f32) -> Option<Side> {
        unsafe {
            let s = self.s;
            let (lw, lh) = setlive::window(w, H, s);
            let m = (M * s).round() as i32;
            let x = if right { self.x + self.layer.w - m } else { self.x + m - lw };
            let hinst = GetModuleHandleW(null_mut());
            let class = wide("SkyshotSettingsLive");
            static REG: Once = Once::new();
            REG.call_once(|| {
                let mut wc: WNDCLASSW = zeroed();
                wc.lpfnWndProc = Some(side_proc);
                wc.hInstance = hinst;
                wc.lpszClassName = class.as_ptr();
                wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
                RegisterClassW(&wc);
            });
            let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.as_ptr(), wide("Skyshot live preview").as_ptr(), WS_POPUP, x, self.y, lw, lh, self.hwnd, null_mut(), hinst, null_mut());
            let layer = if hwnd.is_null() { None } else { Layer::new(lw, lh) }?;
            // (the panel's own place in its window: after the gap on the right, after the
            // shadow's room on the left)
            let px = x + ((if right { setlive::GAP } else { M }) * s).round() as i32;
            let (pw, ph) = ((w * s) as i32, (H * s) as i32);
            let bd = capture::capture_rect(px, self.y + m, pw, ph, false).and_then(|shot| glass::backdrop(&shot.px, shot.w as usize, shot.h as usize, 0, 0, pw, ph));
            Some(Side { hwnd, layer, bd, right, w, made_at: (self.x, self.y), shown: false, tracking: false })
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
        // (what Tab had reached belongs to the tab that goes)
        self.view.focus = None;
        // (the picture as it is now stays under the new tab while that comes in)
        self.old = Some(self.layer.bytes().to_vec());
        self.cross = 0.0;
        self.view.tab = tab;
        self.view.hover = None;
        self.render();
    }
}

pub fn is_open() -> bool {
    WIN.with(|w| w.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// Opens the window in the middle of the screen the pointer is on, on `tab` (or the one it
/// was last on). Open already, it comes to the front.
pub fn open(tab: Option<usize>) {
    if is_open() {
        WIN.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                if let Some(w) = g.as_mut() {
                    unsafe {
                        SetForegroundWindow(w.hwnd);
                    }
                    if let Some(t) = tab {
                        w.go(t);
                    }
                }
            }
        });
        return;
    }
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
        let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
        let (x, y) = ((wa.left + wa.right - ww) / 2, (wa.top + wa.bottom - wh) / 2);
        let bd = capture::capture_rect(x + m, y + m, pw, ph, false).and_then(|shot| glass::backdrop(&shot.px, shot.w as usize, shot.h as usize, 0, 0, pw, ph));

        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotSettings");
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
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_APPWINDOW, class.as_ptr(), wide("Skyshot Settings").as_ptr(), WS_POPUP, x, y, ww, wh, null_mut(), null_mut(), hinst, null_mut());
        let Some(layer) = (if hwnd.is_null() { None } else { Layer::new(ww, wh) }) else { return };
        let tab = tab.unwrap_or_else(|| LAST_TAB.with(|t| t.get())).min(TABS.len() - 1);
        let view = View { tab, hover: None, hover_a: 1.0, knobs: knob_targets(), slide: 0.0, height: 0.0, focus: None };
        let mut w = Win { hwnd, layer, bd, s, x, y, view, tracking: false, last: Instant::now(), shown: 0.0, old: None, cross: 1.0, ticking: false, sliding: false, own_moving: false, side: None, pacer: None };
        w.render();
        WIN.with(|c| *c.borrow_mut() = Some(w));
        SetTimer(hwnd, T_WATCH, 500, None);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}

pub fn close() {
    if let Some(w) = WIN.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        LAST_TAB.with(|t| t.set(w.view.tab));
        crate::ui::settings::end_slide();
        crate::ui::settings::closed();
        if capturing().is_some() {
            flyout::end_capture();
        }
        unsafe {
            KillTimer(w.hwnd, T_FRAME);
            KillTimer(w.hwnd, T_WATCH);
            DestroyWindow(w.hwnd);
        }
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

/// What a click or a key asks for; done after the window's state is let go (a folder picker
/// or the installer may open, and this window must be free to draw meanwhile).
enum Act {
    None,
    Close,
    Tab(usize),
    Do(Item),
    SetKey(config::Hotkey),
    CancelKey,
}

fn perform(act: Act) {
    match act {
        Act::None => {}
        Act::Close => close(),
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
        Act::Do(item) => {
            match item {
                Item::P(PItem::Install) | Item::P(PItem::Uninstall) => {
                    close();
                    flyout::click(match item {
                        Item::P(p) => p,
                        _ => return,
                    });
                    return;
                }
                Item::P(p) => flyout::click(p),
                Item::Guides => config::update(|c| c.guides = !c.guides),
                Item::DesktopMenu => {
                    config::update(|c| c.desktop_menu = !c.desktop_menu);
                    crate::desktop_menu(config::get().desktop_menu);
                }
                Item::HistoryKeep => crate::ui::settings::toggle_history_keep(),
                Item::Menu(_) | Item::Look(_) | Item::Focus(_) | Item::Far(_) | Item::Count(_) | Item::Grad | Item::Preset(_) => crate::ui::settings::pick_menu(item),
                Item::MenuSw(i) => crate::ui::settings::toggle_menu_switch(i),
                Item::ResetKeys => {
                    flyout::end_capture();
                    // (all together: if another app holds one of the defaults, the shortcuts
                    // that worked come back, and the note says so)
                    let old = config::hotkeys();
                    config::reset_hotkeys();
                    if !crate::register_hotkeys() {
                        for (i, h) in old.iter().enumerate() {
                            config::set_hotkey(i, *h);
                        }
                        // (said as it is: the old ones are back only if Windows took them all)
                        if crate::register_hotkeys() {
                            crate::notify("A default shortcut is taken", "Another app uses one of them. Your shortcuts stay as they were.");
                        } else {
                            crate::notify("A shortcut is taken", "Another app uses one of your shortcuts. Check them in Settings > Shortcuts.");
                        }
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
                Item::Welcome => {
                    close();
                    super::welcome::open(0);
                    return;
                }
                Item::Link(i) => unsafe {
                    ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(LINKS[i].1).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
                },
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
        match msg {
            // The slider: pressed anywhere on its track it goes there, and follows the pointer
            // until the button is let go (then the setting is written).
            WM_LBUTTONDOWN if w.item_at(mx, my).map(crate::ui::settings::is_slider).unwrap_or(false) => {
                w.sliding = true;
                SetCapture(hwnd);
                if let Some(i) = w.item_at(mx, my) {
                    crate::ui::settings::slide_start(i, &w.view, w.s, mx as f32 / w.s - M);
                }
                w.render();
                Some(Act::None)
            }
            WM_MOUSEMOVE if w.sliding => {
                crate::ui::settings::slide(&w.view, w.s, mx as f32 / w.s - M);
                w.render();
                Some(Act::None)
            }
            WM_LBUTTONUP if w.sliding => {
                w.sliding = false;
                ReleaseCapture();
                crate::ui::settings::commit_slide();
                w.render();
                Some(Act::None)
            }
            WM_CAPTURECHANGED if w.sliding => {
                w.sliding = false;
                crate::ui::settings::commit_slide();
                w.render();
                Some(Act::None)
            }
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
                // (the row of a small picture is pointed at, not clicked)
                let hand = w.view.hover.map(|h| !matches!(h, Item::Row(_))).unwrap_or(false);
                SetCursor(LoadCursorW(null_mut(), if hand { IDC_HAND } else { IDC_ARROW }));
                Some(Act::None)
            }
            WM_LBUTTONUP => Some(match w.item_at(mx, my) {
                Some(Item::Close) => Act::Close,
                Some(Item::Tab(t)) => Act::Tab(t),
                Some(i) => Act::Do(i),
                None => Act::None,
            }),
            // Waiting for a shortcut: the first key that is not a modifier, with the modifiers
            // held. Print Screen only ever sends a key-up.
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP if capturing().is_some() => {
                let vk = wp as u32;
                let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
                let modifier = matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5);
                if up != (vk == 0x2C) || modifier {
                    Some(Act::None)
                } else if vk == VK_ESCAPE as u32 {
                    Some(Act::CancelKey)
                } else {
                    let down = |k: u16| GetKeyState(k as i32) < 0;
                    let mut mods = 0;
                    if down(VK_MENU) {
                        mods |= 1;
                    }
                    if down(VK_CONTROL) {
                        mods |= 2;
                    }
                    if down(VK_SHIFT) {
                        mods |= 4;
                    }
                    if down(VK_LWIN) || down(VK_RWIN) {
                        mods |= 8;
                    }
                    Some(Act::SetKey(config::Hotkey { mods, vk }))
                }
            }
            // Esc closes; Ctrl+Tab and the arrows go through the tabs.
            WM_KEYDOWN => match wp as u16 {
                VK_ESCAPE => Some(Act::Close),
                VK_DOWN | VK_TAB if (wp as u16 == VK_DOWN) || GetKeyState(VK_CONTROL as i32) < 0 => Some(Act::Tab((w.view.tab + 1) % TABS.len())),
                VK_UP => Some(Act::Tab((w.view.tab + TABS.len() - 1) % TABS.len())),
                // Tab (Shift+Tab back) goes through the switches, choices and buttons; Space or
                // Enter works the one reached.
                VK_TAB => {
                    w.view.focus = crate::ui::settings::focus_step(&w.view, w.s, GetKeyState(VK_SHIFT as i32) < 0);
                    w.render();
                    Some(Act::None)
                }
                // (a slider that Tab has reached: Left and Right move it, Home and End to its ends)
                VK_LEFT | VK_RIGHT | VK_HOME | VK_END if w.view.focus.map(crate::ui::settings::is_slider).unwrap_or(false) => {
                    let step = match wp as u16 {
                        VK_LEFT => -1,
                        VK_RIGHT => 1,
                        VK_HOME => -2,
                        _ => 2,
                    };
                    if let Some(f) = w.view.focus {
                        crate::ui::settings::slider_key(f, step);
                    }
                    w.render();
                    Some(Act::None)
                }
                VK_SPACE | VK_RETURN => match w.view.focus {
                    Some(f) => Some(Act::Do(f)),
                    None => Some(Act::None),
                },
                _ => Some(Act::None),
            },
            WM_MOVE => {
                (w.x, w.y) = (mx, my);
                // (the preview goes with the window)
                w.render_side();
                Some(Act::None)
            }
            // A frame of the screen, while the preview moves.
            super::overlay::WM_FRAME => {
                if let Some(p) = &w.pacer {
                    p.pending.store(false, std::sync::atomic::Ordering::Release);
                }
                w.frame();
                Some(Act::None)
            }
            WM_TIMER => {
                // (the slow look only draws when the devices or an update check may show
                // something new; the frame timer draws what moves, unless the screen's own
                // frames already do)
                if (wp == T_FRAME && w.pacer.is_none()) || (wp != T_FRAME && (w.view.tab == DEVICES_TAB || w.view.knobs != knob_targets())) {
                    w.render();
                }
                Some(Act::None)
            }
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

/// Renders one tab of the window to a PNG without showing it (`skyshot --selftest-settings
/// file.png`; `SKYSHOT_SETTINGS_TAB` picks the tab, 0 to 6: General, Capture, Presets,
/// Appearance, Shortcuts, Devices, About).
///
/// `SKYSHOT_SETTINGS_REVEAL="far ring"`: the Appearance tab's two groups of options that far
/// open (0 to 1 each). `SKYSHOT_SETTINGS_HOVER=n`: the tab's nth part pointed at.
/// `SKYSHOT_SETTINGS_LIVE="option ms"`: the live preview beside the window too (the picture
/// is then wider by it), with that option of the Appearance tab pointed at (menu, look, size,
/// count, see, far, fav, order, grad, names, keys; none: nothing) `ms` into its play.
#[allow(unused_unsafe)]
pub fn selftest(path: &str) {
    use crate::ui::settings::Opt;
    let tab: usize = std::env::var("SKYSHOT_SETTINGS_TAB").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut view = View { tab: tab.min(TABS.len() - 1), hover: None, hover_a: 1.0, knobs: knob_targets(), slide: 0.0, height: 0.0, focus: None };
    if let Some((a, b)) = std::env::var("SKYSHOT_SETTINGS_REVEAL").ok().and_then(|v| v.split_once(' ').and_then(|(a, b)| Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?)))) {
        crate::ui::settings::reveal_force(Some((a, b)));
    }
    if let Some(n) = std::env::var("SKYSHOT_SETTINGS_HOVER").ok().and_then(|v| v.parse::<usize>().ok()) {
        view.hover = items(&view, 1.0).into_iter().map(|(i, _)| i).filter(|i| !matches!(i, Item::Tab(_) | Item::Close)).nth(n);
    }
    let live = std::env::var("SKYSHOT_SETTINGS_LIVE").ok().and_then(|v| {
        let (o, ms) = v.split_once(' ')?;
        let o = match o {
            "menu" => Some(Opt::Menu),
            "look" => Some(Opt::Look),
            "size" => Some(Opt::Size),
            "count" => Some(Opt::Count),
            "see" => Some(Opt::See),
            "far" => Some(Opt::Far),
            "fav" => Some(Opt::Fav),
            "order" => Some(Opt::Order),
            "grad" => Some(Opt::Grad),
            "names" => Some(Opt::Names),
            "keys" => Some(Opt::Keys),
            _ => None,
        };
        Some((o, ms.parse::<u64>().ok()?))
    });
    unsafe {
        let s = crate::selftest_scale();
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
        // (with the preview: the picture is as much wider as the preview stands out)
        let (sw, sh) = setlive::window(setlive::WIDE, H, s);
        let cw = if live.is_some() { ww - m + sw } else { ww };
        let Some(shot) = crate::selftest_behind(300, 200, cw, wh) else { return };
        let bd = glass::backdrop(&shot.px, cw as usize, wh as usize, m, m, pw, ph);
        let Some(mut layer) = Layer::new(ww, wh) else { return };
        if let Some((o, _)) = live {
            view.hover = o.and_then(|o| items(&view, 1.0).into_iter().map(|(i, _)| i).find(|i| crate::ui::settings::opt_of(*i) == Some(o)));
        }
        draw(layer.bytes(), ww, wh, s, &view, bd.as_ref());
        // (`SKYSHOT_BENCH=file`: how long the window takes to draw, on average)
        if let Some(f) = crate::test_env("SKYSHOT_BENCH") {
            let t0 = Instant::now();
            for _ in 0..40 {
                draw(layer.bytes(), ww, wh, s, &view, bd.as_ref());
            }
            let _ = std::fs::write(f, format!("{:.2} ms per frame at scale {s}", t0.elapsed().as_secs_f64() * 1000.0 / 40.0));
        }
        let Some((o, ms)) = live else {
            crate::selftest_save(path, &shot.px, layer.bytes(), ww, wh);
            return;
        };
        // The preview: its own clock, stepped a frame at a time up to the moment asked for.
        let hh = crate::ui::settings::shown_height(&view, s);
        let px0 = ww - m + (setlive::GAP * s).round() as i32;
        let sbd = glass::backdrop(&shot.px, cw as usize, wh as usize, px0, m, (setlive::WIDE * s) as i32, ph);
        let mut side = vec![0u8; (sw * sh * 4) as usize];
        anim::set_film_time(Some(0));
        setlive::draw(&mut side, sw, sh, s, true, setlive::WIDE, hh, sbd.as_ref());
        // (the menu has opened and rests before the option is pointed at)
        anim::set_film_time(Some(3_000_000));
        setlive::draw(&mut side, sw, sh, s, true, setlive::WIDE, hh, sbd.as_ref());
        setlive::point(o, s);
        let mut t = 0;
        loop {
            anim::set_film_time(Some(3_000_000 + t * 1000));
            setlive::draw(&mut side, sw, sh, s, true, setlive::WIDE, hh, sbd.as_ref());
            if t >= ms {
                break;
            }
            t = (t + 8).min(ms);
        }
        anim::set_film_time(None);
        // (both windows on one sheet, the preview where it stands beside the other)
        let mut both = vec![0u8; (cw * wh * 4) as usize];
        for y in 0..wh {
            let (a, b) = ((y * cw * 4) as usize, (y * ww * 4) as usize);
            both[a..a + (ww * 4) as usize].copy_from_slice(&layer.bytes()[b..b + (ww * 4) as usize]);
            for x in 0..sw {
                let (i, j) = (((y * cw + ww - m + x) * 4) as usize, ((y * sw + x) * 4) as usize);
                let k = 255 - side[j + 3] as u32;
                for c in 0..4 {
                    both[i + c] = (side[j + c] as u32 + (both[i + c] as u32 * k + 127) / 255).min(255) as u8;
                }
            }
        }
        crate::selftest_save(path, &shot.px, &both, cw, wh);
    }
}
