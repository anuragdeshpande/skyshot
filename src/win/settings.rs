//! The Settings window on Windows. What it shows is the shared ui/settings.rs; what its rows
//! do is what the tray panel's rows did (flyout.rs). Here: the window, the mouse and keys, and
//! its motion: it fades in, switches slide, the highlight under the pointer fades, and a
//! tab's content slides in over the old one. And the live preview of the Appearance tab
//! (ui/setlive.rs): a second window, owned by this one, that slides out from its edge on the
//! side of the screen that has room, follows it when it is moved, and is drawn for every
//! frame of the screen while something in it moves.
//!
//! Frames come at the screen's own rate (`Pacer`) for as long as either window has something
//! moving, and not at all otherwise (`Pace`). Each window is drawn and shown only when its
//! own picture changed: the preview playing does not draw the Settings window again, a knob
//! gliding in the Settings window does not show the preview again.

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
/// The window is being dragged by its title (Windows' own move loop), and let go.
const ENTER_MOVE: u32 = 0x0231;
const EXIT_MOVE: u32 = 0x0232;
/// A slow look at what may have changed outside (devices, an update check).
const T_WATCH: usize = 2;
/// A frame now and then while something is made ahead (`ui::settings::warming`).
const T_WARM: usize = 3;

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
    /// The slider for the number of history entries is being dragged.
    sliding: bool,
    /// Something of the window itself moved at the last drawing (not only the preview).
    own_moving: bool,
    /// The live preview's window, once the Appearance tab was shown where there is room.
    side: Option<Side>,
    /// The window is being dragged: the preview keeps its side and width and only goes with
    /// it (worked out anew, for every pixel, it was made anew each time and flickered).
    dragging: bool,
    /// Let go where the preview belongs on the other side or at another width: it slides
    /// back first, and comes out again there.
    resit: bool,
    /// Frames at the screen's own rate, while something of either window moves.
    pace: Pace<super::overlay::Pacer>,
    /// Where and how solid the window was last shown: (x, y, alpha).
    put: Option<(i32, i32, u8)>,
    /// Something is still to be made ahead (`ui::settings::warming`, `setlive::warm`), and
    /// the timer that asks for frames for it runs.
    warm: bool,
    warm_timer: bool,
    /// The first frame is being drawn, before the window shows (`render_first`).
    first: bool,
}

/// Who asks for frames: the Settings window (`own`: something of it moves) and its preview
/// (`side`). The source of frames lives exactly as long as one of them asks: when neither
/// does it is let go, and no frame comes any more.
struct Pace<P> {
    src: Option<P>,
    own: bool,
    side: bool,
}

impl<P> Pace<P> {
    fn new() -> Pace<P> {
        Pace { src: None, own: false, side: false }
    }

    /// Starts the source (`make`) when frames are asked for and there is none; lets it go
    /// when nobody asks.
    fn keep(&mut self, make: impl FnOnce() -> P) {
        if !(self.own || self.side) {
            self.src = None;
        } else if self.src.is_none() {
            self.src = Some(make());
        }
    }
}

/// One frame of the live preview. `want`: the Appearance tab is open; `place`: the side of
/// the Settings window the preview has room on and how wide it is there (None: no room);
/// `hover`: the option the pointer is on in the Settings window. `show(right, width, out)`
/// draws and shows the preview's window, that far slid out, and is false when there is no
/// window to show it in; `hide` hides it. True while the preview wants more frames.
///
/// Whenever the preview is not there (another tab once it has slid back, no room beside the
/// window after it was moved, no window for it) nothing of it plays or is pointed at any
/// more, and it asks for no frames: it used to leave its frames running with nothing to draw.
fn side_frame(want: bool, place: Option<(bool, f32)>, hover: Option<crate::ui::settings::Opt>, s: f32, mut show: impl FnMut(bool, f32, f32) -> bool, mut hide: impl FnMut()) -> bool {
    let out = setlive::shown(want && place.is_some());
    let there = match place {
        Some((right, w)) if want || out > 0.0 => {
            // (what the pointer is on in the window plays in the picture)
            setlive::point(if want { hover } else { None }, s);
            show(right, w, out)
        }
        _ => false,
    };
    if !there {
        setlive::rest();
        hide();
        return false;
    }
    setlive::animating()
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
    /// Where, how much of it and how solid it was last shown.
    put: Option<(i32, i32, i32, u8)>,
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
        // (its scale is the Settings window's: it is made anew when that one's changes)
        super::layer::WM_DPICHANGED => return 0,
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

/// `dst` as far (`t`, 0 to 1) on its way from `old` to what it holds: the rows shared out
/// over the cores (all of the window at 200 % is 8 million numbers a frame).
fn blend_from(dst: &mut [u8], old: &[u8], w: i32, h: i32, t: f32) {
    let k = (t.clamp(0.0, 1.0) * 256.0) as u32;
    if k >= 256 || dst.len() != old.len() || dst.len() != (w * h) as usize * 4 {
        return;
    }
    let row = w as usize * 4;
    glass::rows_par(dst, w, [0, 0, w, h], |i, line| {
        for (d, o) in line.iter_mut().zip(&old[i * row..(i + 1) * row]) {
            *d = ((*d as u32 * k + *o as u32 * (256 - k)) >> 8) as u8;
        }
    });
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
        moving |= anim::approach(&mut self.view.hover_a, 1.0, dt, anim::HOVER_IN);
        moving |= anim::approach(&mut self.shown, 1.0, dt, anim::ARRIVE_S);
        moving |= anim::approach(&mut self.cross, 1.0, dt, anim::SWAP_S);
        self.view.slide = anim::RISE * (1.0 - anim::ease_out(self.cross));
        // The panel glides to the tab's own height on the clock (fast at first, settling at
        // the end), in step with the rows that open with it.
        moving |= crate::ui::settings::glide_height(&mut self.view, self.s);
        moving |= crate::update::checking();
        let (lw, lh) = (self.layer.w, self.layer.h);
        draw(self.layer.bytes(), lw, lh, self.s, &self.view, self.bd.as_ref());
        let mut drew = crate::ui::settings::drew();
        // (the rows that changed: only they are handed to the screen)
        let mut rows = crate::ui::settings::drew_rows();
        // (options of the Appearance tab are opening or shutting, or a preset's picture plays)
        moving |= crate::ui::settings::animating();
        if self.cross < 1.0 {
            if let Some(old) = &self.old {
                blend_from(self.layer.bytes(), old, lw, lh, anim::ease_out(self.cross));
                drew = true;
                rows = Some((0, lh));
            }
        } else {
            self.old = None;
        }
        // (it rises a little as it fades in)
        let a = anim::ease_out(self.shown);
        let rise = ((1.0 - a) * anim::RISE * self.s) as i32;
        // (shown again only when its picture, its place or how solid it is changed)
        let put = (self.x, self.y + rise, (a * 255.0) as u8);
        if self.put == Some(put) {
            if let Some((a, b)) = rows.filter(|_| drew) {
                self.layer.present_dirty(self.hwnd, put.0, put.1, put.2, [0, a, lw, b]);
            }
        } else {
            self.layer.present(self.hwnd, put.0, put.1, put.2);
            self.put = Some(put);
        }
        self.own_moving = moving;
        self.pace.own = moving;
        if self.first {
            // (the preview comes with the next frame: see `render_first`)
            let hwnd = self.hwnd;
            self.pace.keep(|| super::overlay::Pacer::start(hwnd));
        } else {
            self.render_side();
        }
        // (while something is still to be made ahead: a frame now and then for it, which
        // makes a piece when nothing else is drawn)
        let warm = crate::ui::settings::warming() || self.warm;
        if warm != self.warm_timer {
            unsafe {
                if warm {
                    SetTimer(self.hwnd, T_WARM, 40, None);
                } else {
                    KillTimer(self.hwnd, T_WARM);
                }
            }
            self.warm_timer = warm;
        }
    }

    /// The window's first frame, drawn before it shows. It fades in from nothing, so nothing of
    /// that frame is seen yet, the live preview beside it least of all: the preview (10 ms to make
    /// the first time) is drawn from the next frame on, the first in which any of it shows, and
    /// the window is on the screen that much sooner. (With less motion the window is there whole
    /// at once, and so is the preview, in the same frame as before.)
    fn render_first(&mut self) {
        self.first = !anim::reduced();
        self.render();
        self.first = false;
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
    /// drawn, and given frames at the screen's rate while something in it moves (`side_frame`).
    /// Where it has no room, or no window, it is looked for again each time this is called
    /// for another tab or another place of the window.
    fn render_side(&mut self) {
        let mut want = setlive::LIVE_HERE && self.view.tab == LOOK_TAB;
        let mut place = side_place(self.hwnd, self.x, self.s);
        if let Some(sd) = self.side.as_ref() {
            let kept = Some((sd.right, sd.w));
            if self.dragging || self.resit {
                // (while dragged it goes with the window as it is; once let go somewhere it
                // belongs elsewhere, it slides back on its own side before that)
                place = kept;
            } else if place != kept && sd.shown {
                self.resit = true;
                place = kept;
            } else if place != kept {
                self.side = None;
            }
        }
        if self.resit {
            want = false;
        }
        let hover = self.view.hover.and_then(crate::ui::settings::opt_of);
        let (s, hh, x, y, lw_main, fade) = (self.s, crate::ui::settings::shown_height(&self.view, self.s), self.x, self.y, self.layer.w, anim::ease_out(self.shown));
        // (taken out while it is drawn: making it asks this window for its place)
        let mut side = self.side.take();
        let this: &Win = self;
        let more = side_frame(
            want,
            place,
            hover,
            s,
            |right, w, out| {
                if side.is_none() {
                    side = this.make_side(right, w);
                }
                let Some(side) = side.as_mut() else { return false };
                side.made_at = (x, y);
                let (lw, lh) = (side.layer.w, side.layer.h);
                let drew = setlive::draw(side.layer.bytes(), lw, lh, s, side.right, side.w, hh, side.bd.as_ref());
                // (the part that changed, when only the picture did)
                let part = setlive::drew_part();
                // It slides out from under the window's edge: so much of it shows as has come out.
                let vis = ((anim::ease_out(out) * lw as f32).round() as i32).clamp(1, lw);
                let alpha = ((out * 3.0).min(1.0) * fade * 255.0) as u8;
                let m = (M * s).round() as i32;
                let (px, from) = if side.right { (x + lw_main - m, lw - vis) } else { (x + m - vis, 0) };
                // (shown again only when its picture, its place or how much of it shows changed)
                let put = (px, y, vis, alpha);
                if side.put == Some(put) && from == 0 && vis == lw {
                    if drew {
                        match part {
                            Some(r) => side.layer.present_dirty(side.hwnd, px, y, alpha, r),
                            None => side.layer.present(side.hwnd, px, y, alpha),
                        }
                    }
                } else if drew || side.put != Some(put) {
                    side.layer.present_slice(side.hwnd, px, y, from, vis, alpha);
                    side.put = Some(put);
                }
                if !side.shown {
                    side.shown = true;
                    unsafe {
                        ShowWindow(side.hwnd, SW_SHOWNOACTIVATE);
                    }
                }
                true
            },
            || {},
        );
        if !more {
            if let Some(side) = side.as_mut().filter(|sd| sd.shown && !(want && place.is_some())) {
                side.shown = false;
                side.put = None;
                unsafe {
                    ShowWindow(side.hwnd, SW_HIDE);
                }
            }
        }
        // (slid back for a new place: it is made there and slides out again at once)
        if self.resit && !more {
            self.resit = false;
            self.side = None;
            self.pace.side = false;
            self.render_side();
            return;
        }
        // (the preview at rest, and nothing left for the window to make ahead: its glass for
        // the other themes)
        self.warm = !more && !self.own_moving && !crate::ui::settings::warming() && side.as_ref().filter(|sd| sd.shown).map(|sd| setlive::warm(sd.layer.w, sd.layer.h, s, sd.right, sd.w, sd.bd.as_ref())).unwrap_or(false);
        self.side = side;
        self.pace.side = more;
        let hwnd = self.hwnd;
        self.pace.keep(|| super::overlay::Pacer::start(hwnd));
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
            Some(Side { hwnd, layer, bd, right, w, made_at: (self.x, self.y), shown: false, tracking: false, put: None })
        }
    }

    /// The window came onto a screen of another scale (WM_DPICHANGED): laid out, drawn and put
    /// there at that scale, as large to the eye as before, its glass taken again where it now
    /// stands. The preview beside it is made anew for that scale.
    fn rescale(&mut self, s: f32, layer: Layer, x: i32, y: i32) {
        let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
        (self.s, self.layer, self.x, self.y) = (s, layer, x, y);
        self.bd = super::layer::glass_behind(self.hwnd, x + m, y + m, pw, ph).or(self.bd.take());
        // (what was in pixels of the old scale: the height, the picture a tab slides in over)
        self.view.height = 0.0;
        (self.old, self.cross, self.put, self.side) = (None, 1.0, None, None);
        self.render();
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
        let mut old = self.old.take().unwrap_or_default();
        old.clear();
        old.extend_from_slice(self.layer.bytes());
        self.old = Some(old);
        self.cross = 0.0;
        self.view.tab = tab;
        self.view.hover = None;
        self.render();
    }
}

pub fn is_open() -> bool {
    WIN.with(|w| w.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// The window's size in pixels at a scale.
fn size_at(s: f32) -> (i32, i32) {
    (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32)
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
        let (ww, wh) = size_at(s);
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
        let mut w = Win { hwnd, layer, bd, s, x, y, view, tracking: false, last: Instant::now(), shown: 0.0, old: None, cross: 1.0, sliding: false, own_moving: false, side: None, dragging: false, resit: false, pace: Pace::new(), put: None, warm: false, warm_timer: false, first: false };
        w.render_first();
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
            KillTimer(w.hwnd, T_WATCH);
        }
        // (it fades out over 110 ms, taking no clicks, and its preview with it when the
        // preview stands out whole: win/fade.rs; a preview half out goes at once)
        let mut w = w;
        if let Some(mut side) = w.side.take() {
            if let Some((px, py, _, a)) = side.put.filter(|p| p.2 == side.layer.w) {
                if let Some(spare) = Layer::new(1, 1) {
                    let layer = std::mem::replace(&mut side.layer, spare);
                    let hwnd = std::mem::replace(&mut side.hwnd, null_mut());
                    super::fade::fade_out(hwnd, layer, px, py, a);
                }
            }
        }
        let (x, y, a) = w.put.unwrap_or((w.x, w.y, 255));
        super::fade::fade_out(w.hwnd, w.layer, x, y, a);
    }
    // (what was changed in it is in the settings file once it is gone: `config::update`
    // writes on a thread of its own, soon after each change)
    config::flush();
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
                Item::WinShadow => crate::ui::settings::toggle_win_shadow(),
                Item::RecSound(i) => crate::ui::settings::toggle_rec_sound(i),
                Item::Sharper => crate::ui::settings::toggle_sharper(),
                Item::Sounds => crate::ui::settings::toggle_sounds(),
                Item::DesktopMenu => crate::toggle_desktop_menu(),
                Item::HistoryOn => crate::ui::settings::toggle_history_on(),
                Item::HistoryKeep => crate::ui::settings::toggle_history_keep(),
                Item::Menu(_) | Item::Look(_) | Item::Focus(_) | Item::Far(_) | Item::Count(_) | Item::Grad | Item::Preset(_) => crate::ui::settings::pick_menu(item),
                Item::MenuSw(i) => crate::ui::settings::toggle_menu_switch(i),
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
            // Waiting for an annotation tool shortcut: Esc cancels, Backspace/Delete clears,
            // unmodified A-Z or Space sets the shortcut.
            WM_KEYDOWN if crate::ui::settings::capturing_tool().is_some() => {
                let vk = wp as u16;
                let mods = GetKeyState(VK_CONTROL as i32) < 0 || GetKeyState(VK_MENU as i32) < 0 || GetKeyState(VK_LWIN as i32) < 0 || GetKeyState(VK_RWIN as i32) < 0;
                if vk == VK_ESCAPE {
                    Some(Act::CancelToolKey)
                } else if vk == VK_BACK || vk == VK_DELETE {
                    Some(Act::SetToolKey(0))
                } else if vk == VK_SPACE && !mods {
                    Some(Act::SetToolKey(b' '))
                } else if (0x41..=0x5A).contains(&vk) && !mods {
                    Some(Act::SetToolKey(vk as u8))
                } else {
                    Some(Act::None)
                }
            }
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
                } else if vk == VK_BACK as u32 || vk == VK_DELETE as u32 {
                    // (Backspace or Delete: the shortcut is cleared and takes no key)
                    Some(Act::SetKey(config::Hotkey::NONE))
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
            ENTER_MOVE => {
                w.dragging = true;
                None
            }
            // (let go: the preview finds its place for where the window now stands)
            EXIT_MOVE => {
                w.dragging = false;
                w.render_side();
                None
            }
            // Onto a screen of another scale: drawn anew at it, where Windows puts it.
            super::layer::WM_DPICHANGED | super::layer::WM_DPI_LATER => {
                if let Some((s, layer, x, y)) = super::layer::rescaled(hwnd, wp, lp, w.s, size_at) {
                    w.rescale(s, layer, x, y);
                }
                Some(Act::None)
            }
            // A frame of the screen, while something of either window moves.
            super::overlay::WM_FRAME => {
                if let Some(p) = &w.pace.src {
                    p.pending.store(false, std::sync::atomic::Ordering::Release);
                }
                w.frame();
                Some(Act::None)
            }
            WM_TIMER => {
                // (the slow look only draws when the devices or an update check may show
                // something new; the other is for what is made ahead)
                if wp == T_WARM || w.view.tab == DEVICES_TAB || w.view.knobs != knob_targets() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    /// The window, hidden (never shown), as `open` makes it at scale `s` at (x, y), with glass
    /// from a made-up picture.
    pub(crate) fn hidden(s: f32, x: i32, y: i32) -> HWND {
        unsafe {
            let hinst = GetModuleHandleW(null_mut());
            let class = wide("SkyshotSettings");
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            let (ww, wh) = size_at(s);
            let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW, class.as_ptr(), null_mut(), WS_POPUP, x, y, ww, wh, null_mut(), null_mut(), hinst, null_mut());
            assert!(!hwnd.is_null());
            let layer = Layer::new(ww, wh).expect("a surface");
            let m = (M * s).round() as i32;
            let bd = super::super::layer::glass_behind(hwnd, x + m, y + m, (W * s) as i32, (H * s) as i32);
            let view = View { tab: 0, hover: None, hover_a: 1.0, knobs: knob_targets(), slide: 0.0, height: 0.0, focus: None };
            let mut w = Win { hwnd, layer, bd, s, x, y, view, tracking: false, last: Instant::now(), shown: 1.0, old: None, cross: 1.0, sliding: false, own_moving: false, side: None, dragging: false, resit: false, pace: Pace::new(), put: None, warm: false, warm_timer: false, first: false };
            w.render();
            WIN.with(|c| *c.borrow_mut() = Some(w));
            hwnd
        }
    }

    /// Dragged onto a screen of another scale, the window is drawn anew at it: as large to the
    /// eye (its size in pixels follows the scale), where Windows puts it, its glass taken again
    /// for its new size, and its picture what that scale draws. Back, it is as it was.
    #[test]
    fn the_window_is_drawn_anew_on_a_screen_of_another_scale() {
        use super::super::layer::{dpi_place, on_dpi, WM_DPICHANGED, WM_DPI_LATER};
        let _one = config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let hwnd = hidden(1.0, 200, 100);
        let (w1, h1) = size_at(1.0);
        let state = || WIN.with(|c| c.borrow().as_ref().map(|w| (w.s, w.layer.w, w.layer.h, w.x, w.y, w.bd.as_ref().map(|b| (b.width(), b.height())))).unwrap());
        assert_eq!(state().1, w1);
        unsafe {
            let mut old: RECT = zeroed();
            GetWindowRect(hwnd, &mut old);
            let sug = RECT { left: 150, top: 80, right: 150 + 2 * w1, bottom: 80 + 2 * h1 };
            SendMessageW(hwnd, WM_DPICHANGED, 192 | (192 << 16), &sug as *const RECT as LPARAM);
            let (s, lw, lh, x, y, bd) = state();
            assert_eq!((s, lw, lh), (2.0, size_at(2.0).0, size_at(2.0).1));
            assert!((lw - 2 * w1).abs() <= 1 && (lh - 2 * h1).abs() <= 1, "not as large to the eye");
            assert_eq!((x, y), dpi_place(Some(sug), old, lw, lh, |r| on_dpi(r, 192)));
            // (the glass, a quarter of the panel's size, for the new size)
            assert_eq!(bd, Some((((W * 2.0) as u32).div_ceil(4), ((H * 2.0) as u32).div_ceil(4))));
            // (what it shows is what the new scale draws)
            WIN.with(|c| {
                let mut g = c.borrow_mut();
                let w = g.as_mut().unwrap();
                let mut want = vec![0u8; (lw * lh * 4) as usize];
                draw(&mut want, lw, lh, 2.0, &w.view, w.bd.as_ref());
                assert!(want == w.layer.bytes(), "the picture is not the one of the new scale");
            });
            // The same scale again changes nothing.
            SendMessageW(hwnd, WM_DPICHANGED, 192 | (192 << 16), &sug as *const RECT as LPARAM);
            assert_eq!(state().1, lw);
            // Back at 100 %: the size it had.
            let back = RECT { left: 200, top: 100, right: 200 + w1, bottom: 100 + h1 };
            SendMessageW(hwnd, WM_DPICHANGED, 96 | (96 << 16), &back as *const RECT as LPARAM);
            assert_eq!(state().0, 1.0);
            assert_eq!((state().1, state().2), (w1, h1));
            // (a message that came while the window was busy is taken later, once)
            WIN.with(|c| {
                let _busy = c.borrow_mut();
                SendMessageW(hwnd, WM_DPICHANGED, 144 | (144 << 16), &back as *const RECT as LPARAM);
            });
            assert_eq!(state().0, 1.0);
            let mut msg: MSG = zeroed();
            while PeekMessageW(&mut msg, hwnd, WM_DPI_LATER, WM_DPI_LATER, PM_REMOVE) != 0 {
                assert_eq!(msg.lParam, 0);
                DispatchMessageW(&msg);
            }
            assert_eq!(state().0, 1.5);
        }
        close();
    }

    /// A made-up source of frames: it runs from when it is made until it is let go.
    struct Frames(Rc<Cell<bool>>);

    impl Drop for Frames {
        fn drop(&mut self) {
            self.0.set(false);
        }
    }

    /// The preview asks for frames only while it is there. Once it is gone (the window moved
    /// to where there is no room beside it, no window could be made for it, another tab) the
    /// source of frames is let go, nothing of the preview is drawn any more, and nothing in
    /// it plays or is pointed at; it is looked for again when the place or the tab changes.
    #[test]
    fn no_frame_comes_for_a_preview_that_is_gone() {
        let _one = config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = config::get();
        config::update(|c| (c.capture_menu, c.menu_focus) = (1, 1));
        setlive::reset();
        let s = 1.0;
        let running = Rc::new(Cell::new(false));
        let mut pace: Pace<Frames> = Pace::new();
        let (lw, lh) = setlive::window(420.0, H, s);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        let (drawn, hidden) = (Cell::new(0), Cell::new(0));
        // One frame, as `render_side` has it: with a window (`made`) or none.
        let mut frame = |pace: &mut Pace<Frames>, want: bool, place: Option<(bool, f32)>, made: bool| {
            let more = side_frame(
                want,
                place,
                Some(crate::ui::settings::Opt::See),
                s,
                |right, w, _| {
                    if !made {
                        return false;
                    }
                    setlive::draw(&mut buf, lw, lh, s, right, w, H, None);
                    drawn.set(drawn.get() + 1);
                    true
                },
                || hidden.set(hidden.get() + 1),
            );
            pace.side = more;
            pace.keep(|| {
                running.set(true);
                Frames(running.clone())
            });
        };
        let room = Some((true, 420.0));
        // The Appearance tab with room beside the window: the preview plays, frames come.
        frame(&mut pace, true, room, true);
        assert!(running.get() && drawn.get() == 1 && setlive::animating(), "the preview plays and asks for frames");
        // (as many frames as the source gives while it runs)
        type Frame<'a> = &'a mut dyn FnMut(&mut Pace<Frames>, bool, Option<(bool, f32)>, bool);
        let run = |frame: Frame, pace: &mut Pace<Frames>, want: bool, place: Option<(bool, f32)>, made: bool| {
            let (mut n, from) = (0, drawn.get());
            while running.get() && n < 40 {
                frame(pace, want, place, made);
                n += 1;
            }
            (n, drawn.get() - from)
        };
        // The window is moved to where there is no room: gone at the next frame, and for good.
        frame(&mut pace, true, None, true);
        assert!(!running.get(), "the frames go on with no room for the preview");
        assert!(!setlive::animating(), "something of the preview still plays");
        assert_eq!(run(&mut frame, &mut pace, true, None, true), (0, 0), "frames come for a preview that is gone");
        // (moved back: it is there again, and plays)
        frame(&mut pace, true, room, true);
        assert!(running.get(), "the preview is not looked for again when the window has room again");
        // No window could be made for it: the same.
        frame(&mut pace, true, room, false);
        assert!(!running.get() && !setlive::animating(), "the frames go on with no window for the preview");
        assert_eq!(run(&mut frame, &mut pace, true, room, false), (0, 0));
        frame(&mut pace, true, room, true);
        assert!(running.get());
        // Another tab: it slides back (frames come meanwhile), is hidden, and then none come.
        std::thread::sleep(std::time::Duration::from_millis(400));
        frame(&mut pace, true, room, true);
        frame(&mut pace, false, room, true);
        let t0 = Instant::now();
        while running.get() && t0.elapsed().as_secs_f32() < 5.0 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            frame(&mut pace, false, room, true);
        }
        assert!(!running.get(), "the frames go on after the preview slid back");
        let n = hidden.get();
        assert!(n > 0, "the preview was never hidden");
        assert_eq!(run(&mut frame, &mut pace, false, room, true), (0, 0));
        // (the Settings window's own motion keeps the source, and the preview is still not drawn)
        pace.own = true;
        frame(&mut pace, false, room, true);
        let from = drawn.get();
        assert!(running.get());
        frame(&mut pace, false, room, true);
        assert_eq!(drawn.get(), from, "a preview that is hidden is drawn for the window's own frames");
        pace.own = false;
        frame(&mut pace, false, room, true);
        assert!(!running.get());
        setlive::reset();
        config::update(|c| *c = before.clone());
    }
}
