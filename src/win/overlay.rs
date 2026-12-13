//! The overlay's window on Windows: one window over every monitor that shows the picture the
//! shared overlay draws (ui/overlay.rs) and passes it the mouse and the keyboard.

use crate::capture::{self, Shot};
use crate::ui::overlay::colors::dropper_pixmap;
use crate::ui::overlay::{cross_pixmap, Action, Carried, Cursor, Key, Overlay, R, COLORS};
use crate::draw::*;
use crate::{config, output, wide};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::Once;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The overlay and the window and bitmap it is shown with.
struct Host {
    hwnd: HWND,
    memdc: HDC,
    dib: HBITMAP,
    old_bmp: HGDIOBJ,
    bits: *mut u8,
    ov: Overlay,
    /// The frame timer is on (the toolbar is gliding).
    gliding: bool,
    /// What asks for the frames while something glides: in step with the screen.
    pacer: Option<Pacer>,
    /// The first half of a character Windows sends in two (WM_CHAR, UTF-16), waiting for the second.
    half: u32,
    /// The windows of a countdown while it runs (ui/count.rs).
    count: Option<CountWin>,
    /// The capture was cancelled and its window fades away (`Host::leave`): nothing is open
    /// any more as far as anyone else can tell (`is_open`).
    leaving: bool,
    /// The window that had the keyboard before the overlay took it: it has it back as soon
    /// as the overlay leaves.
    before: HWND,
}

/// A countdown's windows: the one with its shape, which alone takes a click, and the four
/// thin ones along the area's edges; and whether the overlay's own window is hidden meanwhile.
struct CountWin {
    main: super::count::Pane,
    strips: [super::count::Pane; 4],
    hidden: bool,
}

thread_local! {
    /// A delayed capture's picture was just taken again (zero of Delay capture, or its "now"):
    /// the `Action::Save` that follows finishes the capture by itself (`finish_delayed`).
    static DELAYED: Cell<bool> = const { Cell::new(false) };
    /// The clock of a test render's countdown (`spec_step`), in microseconds.
    static SPEC_US: Cell<u64> = const { Cell::new(0) };
    /// The countdown's shape as it stood at zero, for the recording that starts from it.
    static HANDOFF: Cell<Option<crate::ui::overlay::count::Handoff>> = const { Cell::new(None) };
}

/// Brings the overlay's window back to the front with the keyboard, also when another program
/// was used meanwhile (the screen was live under a countdown).
unsafe fn take_foreground(hwnd: HWND) {
    let fg = GetForegroundWindow();
    let me = windows_sys::Win32::System::Threading::GetCurrentThreadId();
    let other = if fg.is_null() { 0 } else { GetWindowThreadProcessId(fg, null_mut()) };
    let attach = other != 0 && other != me;
    if attach {
        windows_sys::Win32::System::Threading::AttachThreadInput(other, me, 1);
    }
    BringWindowToTop(hwnd);
    SetForegroundWindow(hwnd);
    SetFocus(hwnd);
    if attach {
        windows_sys::Win32::System::Threading::AttachThreadInput(other, me, 0);
    }
}

/// Whether the overlay's window is see-through as a whole (it fades while a countdown takes
/// the frozen picture away) and lets the mouse through.
unsafe fn veil_style(hwnd: HWND, layered: bool, through: bool) {
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let mut to = ex & !(WS_EX_LAYERED | WS_EX_TRANSPARENT);
    if layered {
        to |= WS_EX_LAYERED;
    }
    if through {
        to |= WS_EX_TRANSPARENT;
    }
    if to != ex {
        SetWindowLongW(hwnd, GWL_EXSTYLE, to as i32);
        if layered && ex & WS_EX_LAYERED == 0 {
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
        }
    }
}

/// A click on the countdown's window, at a point of the screen: it cancels, and the overlay
/// is back over the old picture.
pub fn count_clicked(x: i32, y: i32) {
    OV.with(|o| {
        if let Ok(mut g) = o.try_borrow_mut() {
            if let Some(h) = g.as_mut() {
                let (ox, oy) = (h.ov.shot.x, h.ov.shot.y);
                if h.ov.count_click(x - ox, y - oy) {
                    h.count_restore();
                }
            }
        }
    });
}

impl Host {
    /// A countdown has begun: its windows are made, and the overlay's own window starts to
    /// fade away and lets the mouse through.
    fn count_open(&mut self) {
        if self.ov.count.is_none() || self.count.is_some() {
            return;
        }
        use super::count::Pane;
        self.count = Some(CountWin { main: Pane::new(true), strips: [Pane::new(true), Pane::new(true), Pane::new(true), Pane::new(true)], hidden: false });
        unsafe {
            ReleaseCapture();
            veil_style(self.hwnd, true, true);
            InvalidateRect(self.hwnd, null_mut(), 0);
        }
        self.count_show();
    }

    /// The overlay's window is back, with the keyboard: over the new picture, or the old one
    /// after a cancel.
    fn count_restore(&mut self) {
        unsafe {
            veil_style(self.hwnd, true, false);
            SetLayeredWindowAttributes(self.hwnd, 0, (self.ov.count_veil().clamp(0.0, 1.0) * 255.0) as u8, LWA_ALPHA);
            ShowWindow(self.hwnd, SW_SHOWNA);
            InvalidateRect(self.hwnd, null_mut(), 0);
            take_foreground(self.hwnd);
        }
        if let Some(c) = self.count.as_mut() {
            c.hidden = false;
            c.main.pass(true);
        }
    }

    /// The countdown is over: its windows go, and the overlay's is as it always is.
    fn count_close(&mut self) {
        if self.count.take().is_some() {
            unsafe {
                veil_style(self.hwnd, false, false);
                ShowWindow(self.hwnd, SW_SHOWNA);
                InvalidateRect(self.hwnd, null_mut(), 0);
            }
        }
    }

    /// Shows this frame of the countdown: how far the overlay's window has faded, the shape
    /// (which takes a click only while the pointer is on it) and the area's edges.
    fn count_show(&mut self) {
        let Host { ov, count, hwnd, .. } = self;
        let Some(c) = count.as_mut() else { return };
        let (veil, live) = (ov.count_veil(), ov.count_live());
        let (ox, oy) = (ov.shot.x, ov.shot.y);
        unsafe {
            SetLayeredWindowAttributes(*hwnd, 0, (veil.clamp(0.0, 1.0) * 255.0) as u8, LWA_ALPHA);
            // (gone: hidden, so that the program under it has the keyboard again)
            if live && veil <= 0.004 && !c.hidden {
                c.hidden = true;
                ShowWindow(*hwnd, SW_HIDE);
            }
            let mut pt: POINT = zeroed();
            GetCursorPos(&mut pt);
            ov.count_point(pt.x - ox, pt.y - oy);
            let hot = ov.count_hot().map(|r| r.has(pt.x - ox, pt.y - oy)).unwrap_or(false);
            c.main.pass(!hot);
        }
        match ov.count_pane() {
            Some(r) => c.main.show(ox + r.l, oy + r.t, r.w(), r.h(), 255, |buf| ov.count_paint(buf)),
            None => c.main.hide(),
        }
        match ov.count_strips() {
            Some(strips) => {
                for (i, r) in strips.into_iter().enumerate() {
                    c.strips[i].show(ox + r.l, oy + r.t, r.w(), r.h(), 255, |buf| ov.count_paint_strip(i, buf));
                }
            }
            None => c.strips.iter_mut().for_each(|s| s.hide()),
        }
    }

    /// One frame of a countdown. What it returns is done once the overlay is no longer held:
    /// at zero of a delayed recording, the recording; at zero of a delayed capture, its save
    /// and copy, while the menu grows back over the new picture.
    fn count_frame(&mut self) -> Action {
        use crate::ui::overlay::count::Step;
        if self.count.is_none() {
            return Action::None;
        }
        match self.ov.count_tick() {
            Step::Run => self.count_show(),
            Step::Idle | Step::Done => self.count_close(),
            Step::Shoot => {
                // Zero: nothing of Skyshot is on the screen, and the screen is taken again.
                if let Some(c) = self.count.as_mut() {
                    c.main.hide();
                    c.strips.iter_mut().for_each(|s| s.hide());
                }
                unsafe {
                    ShowWindow(self.hwnd, SW_HIDE);
                    windows_sys::Win32::Graphics::Dwm::DwmFlush();
                }
                let shot = screen_again();
                let wins = shot.as_ref().map(|s| wins_of(self.hwnd, s));
                if !self.ov.count_shot_with(shot, wins) {
                    // (no picture, or one of other screens: the old picture, the area and the
                    // marks are kept, the menu grows back over them, and a note says so)
                    self.count_restore();
                    self.count_show();
                    let (t, l) = crate::ui::overlay::count::RETAKE_FAILED;
                    crate::sound::play(crate::sound::Sound::Error);
                    crate::notify(t, l);
                    return Action::None;
                }
                {
                    let (ov, frame) = self.parts();
                    ov.compose(frame, ov.bounds());
                    ov.prev_ext = ov.extent();
                }
                // The menu grows back over the new picture (`Phase::Back`), as after a cancel,
                // and once the overlay is no longer held the picture is saved and copied
                // (`finish_delayed`); its card waits until the menu has settled.
                if !on_trial() {
                    self.count_restore();
                    self.count_show();
                }
                DELAYED.with(|d| d.set(true));
                return Action::Save;
            }
            Step::Start(act) => {
                HANDOFF.with(|h| h.set(self.ov.count_handoff()));
                self.count = None;
                return act;
            }
        }
        Action::None
    }
}

impl Host {
    /// The capture was cancelled: the window fades away while the overlay folds its menu back
    /// (`Overlay::leave`). From now on it lets the mouse through to what is under it, hears
    /// nothing, and the window that had the keyboard before has it back. False: nothing
    /// moves, and it closes at once.
    fn leave(&mut self) -> bool {
        if crate::oneshot() || self.count.is_some() || !self.ov.leave() {
            return false;
        }
        keep_of(&self.ov);
        self.leaving = true;
        unsafe {
            ReleaseCapture();
            veil_style(self.hwnd, true, true);
            SetLayeredWindowAttributes(self.hwnd, 0, 255, LWA_ALPHA);
            InvalidateRect(self.hwnd, null_mut(), 0);
            if !self.before.is_null() && self.before != self.hwnd && IsWindow(self.before) != 0 && IsWindowVisible(self.before) != 0 {
                SetForegroundWindow(self.before);
            }
        }
        if !self.gliding {
            self.gliding = true;
            self.pacer = Some(Pacer::start(self.hwnd));
        }
        true
    }

    /// One frame of leaving: how much of the window shows now. `Action::Close` once it has left.
    fn leave_frame(&mut self) -> Action {
        unsafe {
            SetLayeredWindowAttributes(self.hwnd, 0, (self.ov.leave_veil().clamp(0.0, 1.0) * 255.0) as u8, LWA_ALPHA);
        }
        if self.ov.left() { Action::Close } else { Action::None }
    }
}

/// The message that asks for the next frame while something glides (`Pacer`).
pub(super) const WM_FRAME: u32 = WM_APP + 0x11D;

/// Asks for a frame each time the screen is put together, as long as it lives: as many frames
/// a second as the screen shows (60, 120, 144...). A timer ran at 15 ms at best, which is 64
/// frames a second, too few for a fast screen. A frame is asked for only once the one before
/// it was taken, so a slow frame never piles up more.
pub(super) struct Pacer {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(super) pending: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Pacer {
    pub(super) fn start(hwnd: HWND) -> Pacer {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        let (stop, pending) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (s, p, h) = (stop.clone(), pending.clone(), hwnd as isize);
        std::thread::spawn(move || {
            while !s.load(Ordering::Acquire) {
                let t = std::time::Instant::now();
                // (it waits for the screen's next frame; where it cannot, as with composition
                // off, it would return at once: then no faster than 240 a second)
                let ok = unsafe { windows_sys::Win32::Graphics::Dwm::DwmFlush() } >= 0;
                if !ok || t.elapsed() < std::time::Duration::from_millis(2) {
                    std::thread::sleep(std::time::Duration::from_micros(4166));
                }
                if s.load(Ordering::Acquire) {
                    break;
                }
                if !p.swap(true, Ordering::AcqRel) {
                    unsafe {
                        windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(h as HWND, WM_FRAME, 0, 0);
                    }
                }
            }
        });
        Pacer { stop, pending }
    }
}

impl Drop for Pacer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
    }
}

impl Host {
    /// The overlay and the bitmap the window is painted from (BGRA, the size of the shot),
    /// both lent for as long as the host is held: the bitmap is freed when the host goes.
    fn parts(&mut self) -> (&mut Overlay, &mut [u8]) {
        let n = self.ov.shot.w as usize * self.ov.shot.h as usize * 4;
        unsafe {
            GdiFlush();
            (&mut self.ov, std::slice::from_raw_parts_mut(self.bits, n))
        }
    }

    /// Tells Windows which part needs painting after the overlay changed.
    fn invalidate(&mut self) {
        if let Some(d) = self.ov.take_inval() {
            unsafe {
                let rc = RECT { left: d.l, top: d.t, right: d.r, bottom: d.b };
                InvalidateRect(self.hwnd, &rc, 0);
            }
        }
    }
}

thread_local! {
    static CROSS: Cell<(f32, HCURSOR)> = const { Cell::new((0.0, null_mut())) };
    static DROPPER: Cell<(f32, HCURSOR)> = const { Cell::new((0.0, null_mut())) };
}

/// The selection cursor: a white cross with a dark outline, clear on any background.
pub(super) fn cross_cursor(scale: f32) -> HCURSOR {
    let (s0, cur) = CROSS.with(|c| c.get());
    if !cur.is_null() && (s0 - scale).abs() < 0.001 {
        return cur;
    }
    let Some(pix) = cross_pixmap(scale) else { return null_mut() };
    let cur = pixmap_cursor(&pix, pix.width() / 2, pix.height() / 2);
    CROSS.with(|c| c.set((scale, cur)));
    cur
}

/// The eyedropper of "Pick from screen" (Windows has no such pointer of its own).
fn dropper_cursor(scale: f32) -> HCURSOR {
    let (s0, cur) = DROPPER.with(|c| c.get());
    if !cur.is_null() && (s0 - scale).abs() < 0.001 {
        return cur;
    }
    let Some((pix, hx, hy)) = dropper_pixmap(scale) else { return null_mut() };
    let cur = pixmap_cursor(&pix, hx, hy);
    DROPPER.with(|c| c.set((scale, cur)));
    cur
}

/// A cursor from a square picture, with its hot spot.
fn pixmap_cursor(pix: &tiny_skia::Pixmap, hx: u32, hy: u32) -> HCURSOR {
    let n = pix.width() as i32;
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = n;
        bi.bmiHeader.biHeight = -n;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = null_mut();
        let color = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        DeleteDC(dc);
        if color.is_null() || bits.is_null() {
            return null_mut();
        }
        std::ptr::copy_nonoverlapping(pix.data().as_ptr(), bits as *mut u8, (n * n * 4) as usize);
        let mask = CreateBitmap(n, n, 1, 1, std::ptr::null());
        let ii = ICONINFO { fIcon: 0, xHotspot: hx, yHotspot: hy, hbmMask: mask, hbmColor: color };
        let cur = CreateIconIndirect(&ii);
        DeleteObject(color);
        DeleteObject(mask);
        cur
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.memdc, self.old_bmp);
            DeleteObject(self.dib);
            DeleteDC(self.memdc);
        }
    }
}

thread_local! {
    static OV: RefCell<Option<Host>> = const { RefCell::new(None) };
}

pub fn is_open() -> bool {
    // (a cancelled capture that is still fading away is not open: whoever asks is about to
    // start something, a new capture too, and it is off the screen before that begins)
    end_leave();
    OV.with(|o| o.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// Ends the fading away of a cancelled capture at once (`Host::leave`): its window goes, and
/// the screen has been put together without it before this returns, so that a picture taken
/// next has nothing of it.
fn end_leave() {
    let hwnd = OV.with(|o| o.try_borrow().ok().and_then(|g| g.as_ref().filter(|h| h.leaving).map(|h| h.hwnd)));
    if let Some(hwnd) = hwnd {
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
            DestroyWindow(hwnd);
            windows_sys::Win32::Graphics::Dwm::DwmFlush();
            windows_sys::Win32::Graphics::Dwm::DwmFlush();
        }
    }
}

/// One step of a test render's spec (`SKYSHOT_SELFTEST_MARKS`, and the film's script): the words
/// of one part, as `selftest` documents them.
fn spec_step(ov: &mut Overlay, w: &[&str]) {
    let n = |i: usize| w.get(i).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
    let col = |i: usize| COLORS[(n(i) as usize).min(COLORS.len() - 1)];
    match w.first().copied() {
        Some("sel") => ov.sel = Some(R { l: n(1) as i32, t: n(2) as i32, r: n(3) as i32, b: n(4) as i32 }),
        // (`monitor l t r b`: the screen is that box, whatever screens there are:
        // a small one shows the toolbar that keeps part of itself under "More";
        // `more`: that list open)
        Some("monitor") => ov.monitors = vec![R { l: n(1) as i32, t: n(2) as i32, r: n(3) as i32, b: n(4) as i32 }],
        Some("more") => {
            ov.refresh();
            if let Some(r) = ov.layout().and_then(|b| b.items.iter().find(|(b, _)| *b == crate::ui::overlay::Btn::More).map(|(_, r)| *r)) {
                ov.mouse_move((r.l + r.r) / 2, (r.t + r.b) / 2);
                ov.lbutton_down((r.l + r.r) / 2, (r.t + r.b) / 2);
                ov.lbutton_up((r.l + r.r) / 2, (r.t + r.b) / 2);
            }
        }
        // (`menu 1` or `menu 2`: the round menu with one or two rings, opened where the
        // next area is chosen; `move x y`, `click x y`, `rclick x y`: the mouse)
        Some("menu") => ov.ring_kind = match n(1) as i32 {
            1 => Some(crate::ui::overlay::radial::Kind::One),
            2 => Some(crate::ui::overlay::radial::Kind::Two),
            _ => None,
        },
        // (`grad`: graduated sizes, for the menu that opens next; `tick`: one frame, so that
        // what opens after the pointer has rested is open; `count delay|video|gif secs ms
        // style`: a countdown of that command, `ms` into it, in look 0 to 2; `shot ms` and
        // `cancel ms`: that long after its picture was taken again, or after it was cancelled;
        // `point x y`: the pointer during a countdown)
        Some("grad") => ov.look.grad = true,
        Some("tick") => ov.tick(),
        Some("count") => {
            use crate::ui::overlay::{count, Btn};
            let src = match w.get(1).copied() {
                Some("video") => Btn::Record,
                Some("gif") => Btn::Gif,
                _ => Btn::Delay,
            };
            crate::ui::anim::set_film_time(Some(0));
            ov.animate = true;
            if ov.count_start(src, n(2) as u8) {
                if let Some(c) = ov.count.as_mut() {
                    c.style = [count::Style::Bang, count::Style::Follow, count::Style::Edge][(n(4) as usize).min(2)];
                }
            }
            SPEC_US.with(|t| t.set((n(3) * 1000.0) as u64));
            crate::ui::anim::set_film_time(Some(SPEC_US.with(|t| t.get())));
        }
        Some(k @ ("shot" | "cancel")) => {
            if k == "shot" {
                let again = Shot { x: ov.shot.x, y: ov.shot.y, w: ov.shot.w, h: ov.shot.h, px: ov.shot.px.clone() };
                ov.count_shot(Some(again));
            } else {
                ov.count_cancel();
            }
            SPEC_US.with(|t| t.set(t.get() + (n(1) * 1000.0) as u64));
            crate::ui::anim::set_film_time(Some(SPEC_US.with(|t| t.get())));
        }
        Some("point") => ov.count_point(n(1) as i32, n(2) as i32),
        // (`frames`: from here on things move, on a clock that stands still; `wait ms`: that
        // much later, one frame; `exit ms`: the capture cancelled, `ms` into its leaving: the
        // menu as far folded back, and the whole picture as far faded over the made-up
        // screen, as it is then)
        Some("frames") => {
            ov.refresh();
            SPEC_US.with(|t| t.set(0));
            crate::ui::anim::set_film_time(Some(0));
            ov.animate = true;
        }
        Some("wait") => {
            SPEC_US.with(|t| t.set(t.get() + (n(1) * 1000.0) as u64));
            crate::ui::anim::set_film_time(Some(SPEC_US.with(|t| t.get())));
            ov.tick();
        }
        Some("exit") => {
            ov.refresh();
            crate::ui::anim::set_film_time(Some(0));
            ov.animate = true;
            ov.leave();
            crate::ui::anim::set_film_time(Some((n(1) * 1000.0) as u64));
            ov.tick();
        }
        Some("move") => ov.mouse_move(n(1) as i32, n(2) as i32),
        Some("click") => {
            ov.mouse_move(n(1) as i32, n(2) as i32);
            ov.lbutton_down(n(1) as i32, n(2) as i32);
            ov.lbutton_up(n(1) as i32, n(2) as i32);
        }
        Some("rclick") => {
            ov.rbutton_up(n(1) as i32, n(2) as i32);
        }
        // (`palette`: "More colours" open, on the round menu beside a tool's options;
        // `custom hue saturation`: with its ring of hues; `recent rrggbb ...`: the
        // colours under "Recent"; `colour rrggbb`: the colour in use; `swatch k` and
        // `part pick|custom|hue|sat|tone k`: the mouse on that part of the palette;
        // `dropper x y`: the eyedropper out, at that point)
        Some("palette") | Some("custom") => {
            ov.selftest_palette();
            if w[0] == "custom" {
                ov.palette_custom(true);
                if w.len() > 1 {
                    (ov.pal_hue, ov.pal_sat) = (n(1), if w.len() > 2 { n(2) } else { 0.9 });
                }
                ov.selftest_palette();
            }
        }
        Some("recent") => ov.recent = w[1..].iter().filter_map(|v| u32::from_str_radix(v, 16).ok()).collect(),
        Some("colour") => ov.color = w.get(1).and_then(|v| u32::from_str_radix(v, 16).ok()).unwrap_or(ov.color),
        Some("swatch") | Some("part") => {
            if let Some(p) = ov.palette_parts() {
                let r = match (w[0], w.get(1).copied()) {
                    ("swatch", _) => p.dots.get(n(1) as usize).map(|d| d.1),
                    (_, Some("pick")) => Some(p.pick),
                    (_, Some("custom")) => Some(p.custom),
                    (_, Some("sat")) => p.wheel.as_ref().map(|wh| wh.sat),
                    (_, Some("tone")) => p.wheel.as_ref().and_then(|wh| wh.tones.get(n(2) as usize).map(|t| t.1)),
                    (_, Some("hue")) => p.wheel.as_ref().map(|wh| {
                        let (x, y) = (wh.cx, wh.cy - ((wh.r0 + wh.r1) / 2.0) as i32);
                        R { l: x, t: y, r: x + 1, b: y + 1 }
                    }),
                    _ => None,
                };
                if let Some(r) = r {
                    ov.mouse_move((r.l + r.r) / 2, (r.t + r.b) / 2);
                }
            }
        }
        Some("dropper") => {
            ov.palette = false;
            ov.dropper = true;
            ov.mouse_move(n(1) as i32, n(2) as i32);
        }
        // (`carry x1 y1 x2 y2`: a press made at one point before the overlay was
        // there, the mouse now at the other and the button still held)
        Some("carry") => {
            let mut p = Carried::press(n(1) as i32, n(2) as i32, false, false, false);
            p.moved(n(3) as i32, n(4) as i32);
            ov.carry(p);
        }
        // (`drag x1 y1 x2 y2`: the mouse pressed at one point and let go at the other)
        Some("drag") => {
            let (a, z) = ((n(1) as i32, n(2) as i32), (n(3) as i32, n(4) as i32));
            ov.mouse_move(a.0, a.1);
            ov.lbutton_down(a.0, a.1);
            ov.mouse_move((a.0 + z.0) / 2, (a.1 + z.1) / 2);
            ov.mouse_move(z.0, z.1);
            ov.lbutton_up(z.0, z.1);
        }
        // (`lasso x y x y ...`: a freeform area drawn by hand through those points)
        // (`lasso-open ...`: the same, with the mouse still held down)
        Some(k @ ("lasso" | "lasso-open")) => {
            let pts: Vec<(i32, i32)> = (1..w.len()).step_by(2).map(|i| (n(i) as i32, n(i + 1) as i32)).collect();
            if let (Some(a), Some(z)) = (pts.first(), pts.last()) {
                ov.alt = true;
                ov.lbutton_down(a.0, a.1);
                ov.alt = false;
                for p in &pts[1..] {
                    ov.mouse_move(p.0, p.1);
                }
                if k == "lasso" {
                    ov.lbutton_up(z.0, z.1);
                }
            }
        }
        // (`backdrop k pad`: that ground with that margin on; `backdrop-open`: its choices
        // open, as its key opens them; `win l t r b round`: a made-up window there, its
        // corners that round, to be lit and picked)
        Some("backdrop") => {
            ov.backdrop = Some(crate::ui::overlay::backdrop::Choice { kind: (n(1) as u8).min(crate::ui::overlay::backdrop::KINDS - 1), pad: (n(2) as u8).min(2) });
            ov.inval = Some(ov.bounds());
        }
        Some("backdrop-open") => ov.backdrop_open(),
        Some("win") => {
            let r = R { l: n(1) as i32, t: n(2) as i32, r: n(3) as i32, b: n(4) as i32 };
            ov.wins.push(r);
            ov.win_round.push((r, n(5)));
        }
        Some("arrow") => ov.marks.push(Mark::Arrow(Arrow::new(n(1), n(2), n(3), n(4), col(5), n(6)))),
        // (the newer marks: a double arrow, a line, an arrow bent by its middle; a
        // pen and a marker through points; shapes; a callout; pixels; a spotlight;
        // a lens over a box that shows the place at the last two numbers)
        Some("double") | Some("line") => {
            let mut a = Arrow::new(n(1), n(2), n(3), n(4), col(5), n(6));
            a.heads = if w[0] == "double" { 2 } else { 0 };
            ov.marks.push(Mark::Arrow(a))
        }
        Some("bent") => {
            let mut a = Arrow::new(n(1), n(2), n(3), n(4), col(5), n(6));
            (a.bx, a.by) = (n(7), n(8));
            ov.marks.push(Mark::Arrow(a))
        }
        Some("pen") | Some("marker") => {
            let mut pts: Vec<(f32, f32)> = (3..w.len()).step_by(2).map(|i| (n(i), n(i + 1))).collect();
            smooth(&mut pts);
            ov.marks.push(Mark::Pen { pts, color: col(1), width: n(2), marker: w[0] == "marker" })
        }
        Some(k @ ("ellipse" | "filled" | "triangle" | "star" | "check")) => {
            let kind = match k {
                "ellipse" => ShapeKind::Ellipse,
                "filled" => ShapeKind::Filled,
                "triangle" => ShapeKind::Triangle,
                "star" => ShapeKind::Star,
                _ => ShapeKind::Check,
            };
            ov.marks.push(Mark::Shape { l: n(1), t: n(2), r: n(3), b: n(4), color: col(5), width: n(6), kind })
        }
        Some("callout") => ov.marks.push(Mark::Callout { x: n(1), y: n(2), color: col(3), px: n(4), text: w[5.min(w.len())..].join(" "), dx: 0.0, dy: 0.0 }),
        Some("label") => ov.marks.push(Mark::Label { x: n(1), y: n(2), color: col(3), px: n(4), text: w[5.min(w.len())..].join(" ") }),
        Some("pixel") => ov.marks.push(Mark::Pixel { l: n(1), t: n(2), r: n(3), b: n(4), k: if n(5) > 0.0 { n(5) } else { 1.0 } }),
        Some("spot") => ov.marks.push(Mark::Spot { l: n(1), t: n(2), r: n(3), b: n(4) }),
        Some("lens") => ov.marks.push(Mark::Lens { l: n(1), t: n(2), r: n(3), b: n(4), sx: n(5), sy: n(6) }),
        // (`tool N V`: tool N of the toolbar in use, drawing its variant V)
        Some("tool") => {
            let t = crate::ui::overlay::Tool::ALL[(n(1) as usize).min(6)];
            ov.vars[t.idx()] = (n(2) as u8).min(t.count() - 1);
            ov.tool = t;
        }
        Some("rect") => ov.marks.push(Mark::Rect { l: n(1), t: n(2), r: n(3), b: n(4), color: col(5), width: n(6) }),
        Some("blur") => ov.marks.push(Mark::Blur { l: n(1), t: n(2), r: n(3), b: n(4), k: if n(5) > 0.0 { n(5) } else { 1.0 } }),
        Some("step") => ov.marks.push(Mark::Step { x: n(1), y: n(2), n: n(3) as u32, color: col(4), r: n(5) }),
        Some("text") => ov.marks.push(Mark::Text { x: n(1), y: n(2), color: col(3), px: n(4), text: w[5.min(w.len())..].join(" ") }),
        _ => {}
    }
}

/// Checks the look without anyone at the mouse: opens the overlay, sets a selection and marks
/// and saves what would be on screen as a PNG (`skyshot --selftest file.png`).
///
/// `SKYSHOT_SELFTEST_MARKS` gives the selection and the marks instead (for pictures of the
/// program over a made-up page), as parts divided by `;`, numbers in screen pixels:
/// `sel l t r b`, `arrow x1 y1 x2 y2 colour width`, `rect l t r b colour width`,
/// `blur l t r b`, `step x y n colour radius`, `text x y colour px words...`, `lasso x y x y
/// ...` (a freeform area drawn through those points) (colour: 0 to 4,
/// one of the palette). The picture is then the selection with room for the toolbar.
pub fn selftest(path: &str) {
    // (`SKYSHOT_SELFTEST_PICTURE=file.png`: opened on that picture, to mark it up again)
    match crate::test_env("SKYSHOT_SELFTEST_PICTURE") {
        Some(f) => {
            let Some(img) = std::fs::read(f).ok().and_then(|d| output::decode_png(&d)) else { return };
            open_picture(img);
        }
        None => open(false),
    }
    let img = OV.with(|o| {
        let mut g = o.borrow_mut();
        let host = g.as_mut()?;
        let (ov, frame) = host.parts();
        if let Ok(spec) = std::env::var("SKYSHOT_SELFTEST_MARKS") {
            // (a still picture: everything at its end, nothing on its way)
            ov.animate = false;
            // (`SKYSHOT_SELFTEST_SCALE`: drawn at that size, as the other renders; set first, so
            // that the mouse below means the same at every size of screen)
            if std::env::var_os("SKYSHOT_SELFTEST_SCALE").is_some() {
                ov.set_scale(crate::selftest_scale());
            }
            for part in spec.split(';') {
                let w: Vec<&str> = part.split_whitespace().collect();
                spec_step(ov, &w);
            }
            // (`SKYSHOT_SELFTEST_SCALE`: drawn at that size, as the other renders)
            if std::env::var_os("SKYSHOT_SELFTEST_SCALE").is_some() {
                ov.set_scale(crate::selftest_scale());
            }
            let s = ov.sel?;
            // (the mouse where the spec left it, if it moved it)
            if !spec.split(';').any(|p| matches!(p.split_whitespace().next(), Some("move" | "click" | "rclick" | "swatch" | "part" | "dropper" | "more"))) {
                ov.mouse = ((s.l + s.r) / 2, (s.t + s.b) / 2);
            }
            // (the toolbar's row and the tile of the tool in use, as they are once open)
            ov.refresh();
            // (`SKYSHOT_SELFTEST_COPY=file`: what Copy would give, written there)
            // (with its see-through pixels where it has them, as Copy and Save give it)
            let clear = ov.clear();
            if let Some(d) = crate::test_env("SKYSHOT_SELFTEST_COPY").and_then(|f| Some((f, ov.picture(true).as_ref().and_then(|i| if clear { output::encode_png_clear(i) } else { output::encode_png(i) })?))) {
                let _ = std::fs::write(d.0, d.1);
            }
            // (`SKYSHOT_SELFTEST_TURN=0..1`: that moment of the toolbar turning from under the
            // selection to its right side; over 1, of gliding from under it to above it)
            if let Some(t) = std::env::var("SKYSHOT_SELFTEST_TURN").ok().and_then(|v| v.parse::<f32>().ok()) {
                ov.bar_side = Some(crate::ui::overlay::Side::Below);
                if let Some(from) = ov.layout() {
                    let (side, time, at) = if t > 1.0 { (crate::ui::overlay::Side::Above, 0.26, t - 1.0) } else { (crate::ui::overlay::Side::Right, 0.46, t) };
                    ov.bar_side = Some(side);
                    ov.bar_from = std::time::Instant::now().checked_sub(std::time::Duration::from_secs_f32(time * at)).map(|since| (from, since, time));
                }
            }
            ov.compose(frame, ov.bounds());
            let mut full = Shot { x: 0, y: 0, w: ov.shot.w, h: ov.shot.h, px: frame.to_vec() };
            // (a countdown: the overlay's picture as far as it has faded over the made-up
            // screen, which stands for the live one, and the countdown's own pictures over it)
            // (a capture that leaves: as far as its window has faded over that screen)
            if ov.leaving() {
                let veil = (ov.leave_veil().clamp(0.0, 1.0) * 256.0) as u32;
                for (d, s) in full.px.iter_mut().zip(&ov.shot.px) {
                    *d = ((*d as u32 * veil + *s as u32 * (256 - veil)) >> 8) as u8;
                }
            }
            let mut count_box: Option<R> = None;
            if ov.count.is_some() {
                let veil = (ov.count_veil().clamp(0.0, 1.0) * 256.0) as u32;
                for (d, s) in full.px.iter_mut().zip(&ov.shot.px) {
                    *d = ((*d as u32 * veil + *s as u32 * (256 - veil)) >> 8) as u8;
                }
                let mut lay = |r: R, paint: &dyn Fn(&mut [u8])| {
                    if r.w() <= 0 || r.h() <= 0 {
                        return;
                    }
                    let mut buf = vec![0u8; (r.w() * r.h() * 4) as usize];
                    paint(&mut buf);
                    for y in r.t.max(0)..r.b.min(full.h) {
                        for x in r.l.max(0)..r.r.min(full.w) {
                            let (i, j) = (((y * full.w + x) * 4) as usize, (((y - r.t) * r.w() + x - r.l) * 4) as usize);
                            let k = 255 - buf[j + 3] as u32;
                            for c in 0..3 {
                                full.px[i + c] = (buf[j + c] as u32 + (full.px[i + c] as u32 * k + 127) / 255).min(255) as u8;
                            }
                        }
                    }
                };
                if let Some(strips) = ov.count_strips() {
                    for (i, r) in strips.into_iter().enumerate() {
                        lay(r, &|buf| ov.count_paint_strip(i, buf));
                    }
                }
                if let Some(r) = ov.count_pane() {
                    lay(r, &|buf| ov.count_paint(buf));
                    count_box = Some(r);
                }
            }
            // (room around the selection for the toolbar: more while it is shown turning)
            let room = if std::env::var_os("SKYSHOT_SELFTEST_TURN").is_some() { 130 } else { 0 };
            let (l, t) = ((s.l - 60 - room).max(0), (s.t - 70 - room).max(0));
            // (`SKYSHOT_SELFTEST_BAR=file`: where each toolbar button is in the picture, and its
            // tip, one "l t r b tip" a line; for the website's picture of the toolbar)
            if let Some(f) = std::env::var_os("SKYSHOT_SELFTEST_BAR") {
                let mut out = String::new();
                for (b, r) in ov.layout().map(|bar| bar.items).unwrap_or_default().into_iter().chain(ov.row_layout().map(|row| row.items).unwrap_or_default()) {
                    out.push_str(&format!("{} {} {} {} {}
", r.l - l, r.t - t, r.r - l, r.b - t, ov.tip(b)));
                }
                let _ = std::fs::write(f, out);
            }
            let (mut l, mut t, mut rr, mut bb) = (l, t, (s.r + 60 + room).min(ov.shot.w), (s.b + if ov.row_layout().is_some() { 160 } else { 110 } + room).min(ov.shot.h));
            // (and all of the round menu, and all of the toolbar)
            for e in ov.layout().map(|b| b.rect).into_iter().chain(ov.row_layout().map(|r| r.rect)).chain(ov.palette_layout().map(|p| p.0)).chain(ov.menu_layout().map(|m| m.0)) {
                (l, t, rr, bb) = (l.min((e.l - 20).max(0)), t.min((e.t - 20).max(0)), rr.max((e.r + 20).min(ov.shot.w)), bb.max((e.b + 70).min(ov.shot.h)));
            }
            if let Some(e) = ov.ring_extent().into_iter().chain(count_box).reduce(|a, b| R { l: a.l.min(b.l), t: a.t.min(b.t), r: a.r.max(b.r), b: a.b.max(b.b) }) {
                (l, t, rr, bb) = (l.min(e.l.max(0)), t.min(e.t.max(0)), rr.max(e.r.min(ov.shot.w)), bb.max(e.b.min(ov.shot.h)));
            }
            // (`SKYSHOT_SELFTEST_ORIGIN=file`: where the picture's corner is on the screen, so a
            // check can compare it with the made-up screen it was drawn over)
            if let Some(f) = crate::test_env("SKYSHOT_SELFTEST_ORIGIN") {
                let _ = std::fs::write(f, format!("{l} {t}"));
            }
            return output::crop(&full, l, t, rr, bb, &[]);
        }
        let (w, h) = (ov.shot.w.min(1400), ov.shot.h.min(900));
        let s = R { l: w / 5, t: h / 5, r: w * 4 / 5, b: h * 7 / 10 };
        ov.sel = Some(s);
        let sc = ov.scale;
        for (i, c) in COLORS.iter().enumerate() {
            let y = (s.t + 40 + i as i32 * 45) as f32;
            ov.marks.push(Mark::Arrow(Arrow::new((s.l + 60) as f32, y, (s.l + 360 + i as i32 * 40) as f32, y + 30.0, *c, [3.0, 5.0, 8.0][i % 3] * sc)));
        }
        ov.selected = Some(2);
        ov.marks.push(Mark::Blur { l: (s.l + 40) as f32, t: (s.b - 130) as f32, r: (s.l + 400) as f32, b: (s.b - 30) as f32, k: sc });
        if let Some(bar) = ov.layout() {
            let r = bar.items[bar.items.len() - 4].1;
            ov.mouse = ((r.l + r.r) / 2, (r.t + r.b) / 2);
        }
        if std::env::var_os("SKYSHOT_SELFTEST_PALETTE").is_some() {
            ov.palette = true;
        }
        if std::env::var_os("SKYSHOT_SELFTEST_MENU").is_some() {
            ov.open_menu(s.l + 470, s.t + 150);
            ov.mouse = (s.l + 520, s.t + 150 + ov.px(55.0));
        }
        ov.compose(frame, ov.bounds());
        let full = Shot { x: 0, y: 0, w: ov.shot.w, h: ov.shot.h, px: frame.to_vec() };
        output::crop(&full, 0, 0, w, h, &[])
    });
    if let Some(d) = img.as_ref().and_then(output::encode_png) {
        let _ = std::fs::write(path, d);
    }
}

/// Makes a film of the capture overlay, for the website and the Store: every frame drawn by
/// Skyshot itself, at its own size and with its own motion, on a clock that stands still for
/// each frame (`anim::set_film_time`), so the motion is even however long a frame takes to draw.
/// Only over a made-up screen (`SKYSHOT_TESTS=1` and `SKYSHOT_SELFTEST_SCREEN`), never the real one.
///
/// `SKYSHOT_FILM`: the script, parts divided by `;`, each a time in seconds and what happens:
/// - `glide x y s`: the pointer moves to (x, y) over s seconds, easing in and out;
/// - `pull x1 y1 x2 y2 s`: pressed at the first point, drawn to the second over s seconds, let go;
/// - `down x y`, `up x y`: the left button; `key esc|enter|left|right|up|down|delete`;
/// - any word of `SKYSHOT_SELFTEST_MARKS` (`menu`, `click`, `rclick`, `tool`, `palette`...),
///   done at that moment.
///
/// It also takes `SKYSHOT_FILM_FPS` (60 if not given), `SKYSHOT_FILM_TAIL` (seconds after the
/// last thing happens, 1 if not given) and `SKYSHOT_FILM_CROP` (`l t r b` in screen pixels;
/// the whole screen if not given).
///
/// Into `dir` go:
/// - `frame-00000.png` and on;
/// - `pointer.csv`: frame, x, y and the pointer's kind, for drawing a pointer over the film;
/// - `events.csv`: frame, time and what happened, for cutting and for the music's beats.
pub fn film(dir: &str) {
    use crate::ui::anim::set_film_time;
    if crate::test_env("SKYSHOT_SELFTEST_SCREEN").is_none() {
        eprintln!("a film is made only over a made-up screen: SKYSHOT_TESTS=1 and SKYSHOT_SELFTEST_SCREEN=file.png");
        return;
    }
    let script = std::env::var("SKYSHOT_FILM").unwrap_or_default();
    let fps = std::env::var("SKYSHOT_FILM_FPS").ok().and_then(|v| v.parse::<f64>().ok()).filter(|v| *v >= 1.0).unwrap_or(60.0);
    let tail = std::env::var("SKYSHOT_FILM_TAIL").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(1.0);
    let _ = std::fs::create_dir_all(dir);
    // (the made-up screen must be readable: otherwise there is no film at all)
    let readable = crate::test_env("SKYSHOT_SELFTEST_SCREEN").and_then(|f| std::fs::read(f).ok()).and_then(|d| crate::output::decode_png(&d)).is_some();
    if !readable {
        eprintln!("SKYSHOT_SELFTEST_SCREEN is not a readable PNG: no film");
        return;
    }
    // (the clock is the film's from the very start, so the overlay opens at time 0)
    set_film_time(Some(0));
    open(false);
    // (a film has its motion whatever this computer's "Animation effects" say)
    crate::ui::anim::set_reduced(false);
    // The script: each part's time and words, in order of time.
    let mut steps: Vec<(f64, Vec<String>)> = script
        .split(';')
        .filter_map(|p| {
            let mut w = p.split_whitespace();
            let t = w.next()?.parse::<f64>().ok()?;
            Some((t, w.map(str::to_string).collect::<Vec<_>>()))
        })
        .filter(|(_, w)| !w.is_empty())
        .collect();
    steps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let num = |w: &[String], i: usize| w.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    let ends = steps.iter().map(|(t, w)| t + match w[0].as_str() {
        "glide" => num(w, 3),
        "pull" => num(w, 5),
        _ => 0.0,
    });
    let length = ends.fold(0.0f64, f64::max) + tail;
    let frames = (length * fps).ceil() as usize;
    let crop = std::env::var("SKYSHOT_FILM_CROP").ok().map(|v| v.split_whitespace().filter_map(|n| n.parse::<i32>().ok()).collect::<Vec<_>>()).filter(|v| v.len() == 4);
    let (mut pointer, mut events) = (String::from("frame,x,y,cursor\n"), String::from("frame,time,event\n"));
    // (a pointer on its way: when it set out, how long it takes, from where to where, and whether
    // the button is let go when it arrives)
    let mut glides: Vec<(f64, f64, (i32, i32), (i32, i32), bool)> = Vec::new();
    let mut next = 0;
    OV.with(|o| {
        let mut g = o.borrow_mut();
        let Some(host) = g.as_mut() else { return };
        let (ov, frame) = host.parts();
        ov.animate = true;
        if std::env::var_os("SKYSHOT_SELFTEST_SCALE").is_some() {
            ov.set_scale(crate::selftest_scale());
        }
        for k in 0..frames {
            let t = k as f64 / fps;
            set_film_time(Some((t * 1_000_000.0) as u64));
            // What happens by this frame.
            while next < steps.len() && steps[next].0 <= t + 1e-9 {
                let (at, w) = &steps[next];
                events.push_str(&format!("{k},{at:.3},{}\n", w.join(" ")));
                let n = |i: usize| num(w, i) as i32;
                match w[0].as_str() {
                    "glide" => glides.push((*at, num(w, 3), ov.mouse, (n(1), n(2)), false)),
                    "pull" => {
                        ov.mouse_move(n(1), n(2));
                        ov.lbutton_down(n(1), n(2));
                        glides.push((*at, num(w, 5), (n(1), n(2)), (n(3), n(4)), true));
                    }
                    "down" => {
                        ov.mouse_move(n(1), n(2));
                        ov.lbutton_down(n(1), n(2));
                    }
                    "up" => {
                        ov.mouse_move(n(1), n(2));
                        let a = ov.lbutton_up(n(1), n(2));
                        let _ = a;
                    }
                    "key" => {
                        let key = match w.get(1).map(String::as_str) {
                            Some("esc") => Key::Esc,
                            Some("enter") => Key::Enter,
                            Some("left") => Key::Left,
                            Some("right") => Key::Right,
                            Some("up") => Key::Up,
                            Some("down") => Key::Down,
                            Some("delete") => Key::Delete,
                            _ => Key::Other,
                        };
                        ov.key_down(key, false, false);
                    }
                    _ => {
                        let words: Vec<&str> = w.iter().map(String::as_str).collect();
                        spec_step(ov, &words);
                    }
                }
                next += 1;
            }
            // The pointers on their way, eased in and out.
            glides.retain(|(at, dur, from, to, release)| {
                let q = if *dur <= 0.0 { 1.0 } else { ((t - at) / dur).clamp(0.0, 1.0) };
                let e = q * q * (3.0 - 2.0 * q);
                let p = ((from.0 as f64 + (to.0 - from.0) as f64 * e).round() as i32, (from.1 as f64 + (to.1 - from.1) as f64 * e).round() as i32);
                if p != ov.mouse {
                    ov.mouse_move(p.0, p.1);
                }
                if q >= 1.0 {
                    if *release {
                        let _ = ov.lbutton_up(to.0, to.1);
                    }
                    return false;
                }
                true
            });
            ov.tick();
            ov.compose(frame, ov.bounds());
            pointer.push_str(&format!("{k},{},{},{:?}\n", ov.mouse.0, ov.mouse.1, ov.cursor()));
            let full = Shot { x: 0, y: 0, w: ov.shot.w, h: ov.shot.h, px: frame.to_vec() };
            let (l, t_, r, b) = match &crop {
                Some(c) => (c[0], c[1], c[2], c[3]),
                None => (0, 0, ov.shot.w, ov.shot.h),
            };
            if let Some(d) = output::crop(&full, l, t_, r, b, &[]).as_ref().and_then(output::encode_png) {
                let _ = std::fs::write(format!("{dir}/frame-{k:05}.png"), d);
            }
        }
    });
    let _ = std::fs::write(format!("{dir}/pointer.csv"), pointer);
    let _ = std::fs::write(format!("{dir}/events.csv"), events);
    set_film_time(None);
}

thread_local! {
    /// The next overlay is opened by a click on the tray icon (see `Overlay::opened_at`).
    static FROM_ICON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Opens the overlay from a click on the tray icon: the same spot clicked again closes it.
pub fn open_from_icon() {
    FROM_ICON.with(|f| f.set(true));
    open(false);
    FROM_ICON.with(|f| f.set(false));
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
    let _ = open_with(video, false, None, None);
}

/// Why the overlay did not open on a picture (`try_open_picture`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// The picture has no pixels.
    Empty,
    /// The overlay is open already, or a recording or a page is being taken.
    Busy,
    /// The screen could not be captured.
    Screen,
    /// Its window could not be made.
    Window,
}

impl Refused {
    /// What is said when Mark up did not open (one note, from whoever asked: the overlay
    /// itself says nothing for a picture).
    pub fn words(self) -> &'static str {
        match self {
            Refused::Busy => "Finish the capture in progress first, then try again.",
            _ => "That screenshot could not be opened. Try again.",
        }
    }
}

/// Opens the overlay on a picture captured earlier, to mark it up again (ui/laid.rs): it lies
/// over the screen, in the middle of the free part of the monitor the pointer is on, selected,
/// with the menu open on it. False when the overlay did not open (one is open already, or the
/// screen could not be captured); nothing is said then (`try_open_picture` says why).
pub fn open_picture(img: output::Image) -> bool {
    try_open_picture(img).is_ok()
}

/// The same, and when it did not open: why, and the picture back, untouched, for whatever it
/// came from to keep (a card, the history: they stay for another try). Says nothing itself:
/// the one who asked says it, once (`Refused::words`). Ok once the overlay is open on it.
pub fn try_open_picture(img: output::Image) -> Result<(), (Refused, output::Image)> {
    if img.w == 0 || img.h == 0 {
        return Err((Refused::Empty, img));
    }
    if !can_open() {
        return Err((Refused::Busy, img));
    }
    open_with(false, false, None, Some(img)).map_err(|(why, img)| (why, img.unwrap_or(output::Image { w: 0, h: 0, px: Vec::new() })))
}

/// Whether the overlay can open now: not while it is open, nor while a recording or a page is
/// being taken (asked before what opens it steps aside, so that a refusal changes nothing).
pub fn can_open() -> bool {
    !(is_open() || crate::rec::active() || crate::scroll::active())
}

/// Opens the overlay from the right-click menu of the desktop or a folder, once that menu is off
/// the screen (menucap.rs). `press`: what the left button did meanwhile, in screen pixels; the
/// overlay goes on with it, so that an area begun too early is still the area dragged.
pub fn open_from_menu(press: Option<Carried>) {
    let _ = open_with(false, true, press, None);
}

/// Opens the overlay; on a picture marked up again when `picture` is given. When it does not
/// open: why, and the picture back.
fn open_with(video: bool, menu: bool, press: Option<Carried>, picture: Option<output::Image>) -> Result<(), (Refused, Option<output::Image>)> {
    if !can_open() {
        return Err((Refused::Busy, picture));
    }
    let cfg = config::get();
    let t0 = std::time::Instant::now();
    // (a capture card that could not be kept out of captures steps aside while the screen is
    // taken: thumb.rs)
    let aside = super::thumb::step_aside();
    // (from the menu, the pointer is not drawn into the picture: while waiting it was the
    // selection cross of the window that listened, not the pointer the user had)
    // (nor over a picture that is marked up again: the pointer was on the history's window)
    let shot = capture::capture(cfg.capture_cursor && !video && !menu && picture.is_none());
    if aside {
        super::thumb::step_back();
    }
    let Some(shot) = shot else {
        // (said, as the Mac says it: the shortcut used to do nothing at all. Not in a test,
        // where a made-up screen that cannot be read only means no picture; nor for a picture
        // marked up again, whose card or history says it)
        if crate::test_env("SKYSHOT_SELFTEST_SCREEN").is_none() && picture.is_none() {
            crate::sound::play(crate::sound::Sound::Error);
            crate::notify("Skyshot", "The screen could not be captured.");
        }
        return Err((Refused::Screen, picture));
    };
    let t_capture = t0.elapsed();
    unsafe {
        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotOverlay");
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_CROSS);
            RegisterClassW(&wc);
        });


        let title = wide("Skyshot");
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            shot.x,
            shot.y,
            shot.w,
            shot.h,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        if hwnd.is_null() {
            return Err((Refused::Window, picture));
        }

        let screen = GetDC(null_mut());
        let memdc = CreateCompatibleDC(screen);
        ReleaseDC(null_mut(), screen);
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = shot.w;
        bi.bmiHeader.biHeight = -shot.h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = null_mut();
        let dib = CreateDIBSection(memdc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if dib.is_null() || bits.is_null() {
            DeleteDC(memdc);
            DestroyWindow(hwnd);
            return Err((Refused::Window, picture));
        }
        let old_bmp = SelectObject(memdc, dib);
        // Sized for the monitor the mouse is on (the tests render at the system's scaling).
        let mut at: POINT = zeroed();
        GetCursorPos(&mut at);
        let scale = if crate::oneshot() { GetDpiForSystem() as f32 / 96.0 } else { crate::scale_at(at.x, at.y) };

        let mut sel = None;
        if cfg.keep_selection && picture.is_none() {
            if let Some([l, t, r, b]) = cfg.last_rect {
                let rc = R { l: l - shot.x, t: t - shot.y, r: r - shot.x, b: b - shot.y };
                if rc.l >= 0 && rc.t >= 0 && rc.r <= shot.w && rc.b <= shot.h && rc.w() > 2 && rc.h() > 2 {
                    sel = Some(rc);
                }
            }
        }

        let t_window = t0.elapsed();
        let (wins, win_round) = wins_of(hwnd, &shot);
        let t_wins = t0.elapsed();
        let mons = monitors(&shot);
        let width = cfg.arrow_width.clamp(1.0, crate::ui::overlay::SIZE_MAX);
        let mut ov = match picture {
            Some(img) => {
                // (the part of that monitor the taskbar leaves free, in the shot's coordinates)
                let mut mi: MONITORINFO = zeroed();
                mi.cbSize = size_of::<MONITORINFO>() as u32;
                GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut mi);
                let area = R { l: mi.rcWork.left - shot.x, t: mi.rcWork.top - shot.y, r: mi.rcWork.right - shot.x, b: mi.rcWork.bottom - shot.y };
                Overlay::with_picture(shot, img, area, scale, wins, mons, cfg.arrow_color, width)
            }
            None => Overlay::new(shot, scale, video, sel, wins, mons, cfg.arrow_color, width),
        };
        ov.win_round = win_round;
        if FROM_ICON.with(|f| f.replace(false)) {
            ov.opened_at = Some((at.x - ov.shot.x, at.y - ov.shot.y));
        }
        // (a test says where the icon's click was: `SKYSHOT_OPENED_AT=x,y` on the screen)
        if let Some((x, y)) = crate::test_env("SKYSHOT_OPENED_AT").and_then(|v| v.split_once(',').and_then(|(x, y)| Some((x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?)))) {
            ov.opened_at = Some((x - ov.shot.x, y - ov.shot.y));
        }
        // A press made before the overlay was there: taken over before the first frame, so
        // that the area being dragged is in it.
        let carried = press.map(|mut p| {
            p.down = (p.down.0 - ov.shot.x, p.down.1 - ov.shot.y);
            p.now = (p.now.0 - ov.shot.x, p.now.1 - ov.shot.y);
            (p.held, ov.carry(p))
        });
        let mut host = Host { hwnd, memdc, dib, old_bmp, bits: bits as *mut u8, ov, gliding: false, pacer: None, half: 0, count: None, leaving: false, before: GetForegroundWindow() };
        super::fade::sample_motion();
        host.ov.animate = true;
        {
            let (ov, frame) = host.parts();
            ov.compose(frame, ov.bounds());
        }
        let t_compose = t0.elapsed();
        host.ov.prev_ext = host.ov.extent();
        let size = (host.ov.shot.w, host.ov.shot.h);
        OV.with(|o| *o.borrow_mut() = Some(host));

        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        match carried {
            // The button is still down: the rest of the drag, and its end, come to this window
            // wherever the mouse goes (as after a press of its own).
            Some((true, _)) => {
                SetCapture(hwnd);
            }
            // Let go already: what the click or the drag asked for.
            Some((false, act)) => perform(hwnd, act),
            None => {}
        }
        // `SKYSHOT_BENCH=file` appends how long each step of opening took.
        if let Some(f) = std::env::var_os("SKYSHOT_BENCH") {
            use std::io::Write;
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
            if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
                let _ = writeln!(
                    out,
                    "{}x{}  capture {:.1}  window+buffers {:.1}  windows list {:.1}  first frame {:.1}  shown {:.1}  (ms, running total)",
                    size.0, size.1, ms(t_capture), ms(t_window), ms(t_wins), ms(t_compose), ms(t0.elapsed())
                );
            }
        }
    }
    Ok(())
}

/// How round Windows draws the corners of a window, in pixels of its screen: 8 units from
/// Windows 11 on (build 22000), 4 where the window asks for small ones, none where it asks
/// for none, fills its screen, or on Windows 10.
pub fn corner_radius(build: u32, zoomed: bool, preference: u32, dpi: u32) -> f32 {
    // (DWM_WINDOW_CORNER_PREFERENCE: 0 the system's choice, 1 not round, 2 round, 3 small)
    if build < 22000 || zoomed || preference == 1 {
        return 0.0;
    }
    (if preference == 3 { 4.0 } else { 8.0 }) * dpi.max(96) as f32 / 96.0
}

/// The windows on the screen, front to back (`Overlay::wins`), and how round each one's corners
/// are (`Overlay::win_round`).
fn wins_of(own: HWND, shot: &Shot) -> (Vec<R>, Vec<(R, f32)>) {
    let all = windows_on_screen(own, shot);
    (all.iter().map(|w| w.0).collect(), all)
}

/// The visible top-level windows, front to back, as rectangles in overlay coordinates, each
/// with how round its corners are.
fn windows_on_screen(own: HWND, shot: &Shot) -> Vec<(R, f32)> {
    // (over a made-up screen the real windows are not there: none, so that a pointer gliding
    // over it lights none of them, and nothing of the real desktop shows in a test picture)
    if crate::test_env("SKYSHOT_SELFTEST_SCREEN").is_some() {
        return Vec::new();
    }
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
    struct Ctx {
        own: HWND,
        build: u32,
        out: Vec<(RECT, f32)>,
    }
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp as *mut Ctx);
        if hwnd == ctx.own || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return 1;
        }
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, &mut cloaked as *mut _ as *mut _, 4);
        if cloaked != 0 {
            return 1;
        }
        // Only real app windows: no tool or click-through helpers, nothing without a title
        // (those are mostly invisible layers that would light up odd rectangles).
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE) != 0 || GetWindowTextLengthW(hwnd) == 0 {
            return 1;
        }
        // The desktop itself is not a window anyone wants to pick.
        let mut name = [0u16; 32];
        let n = GetClassNameW(hwnd, name.as_mut_ptr(), 32) as usize;
        let class = String::from_utf16_lossy(&name[..n]);
        if class == "Progman" || class == "WorkerW" {
            return 1;
        }
        let mut rc: RECT = zeroed();
        // (the frame bounds leave out the invisible resize border around a window)
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS as u32, &mut rc as *mut _ as *mut _, size_of::<RECT>() as u32) != 0 {
            GetWindowRect(hwnd, &mut rc);
        }
        if rc.right - rc.left >= 40 && rc.bottom - rc.top >= 40 {
            // (33: DWMWA_WINDOW_CORNER_PREFERENCE; a window that never set one, or a system
            // that does not tell, leaves the system's choice)
            let mut pref = 0u32;
            if DwmGetWindowAttribute(hwnd, 33, &mut pref as *mut _ as *mut _, 4) != 0 {
                pref = 0;
            }
            // (a window that covers its whole screen, as a film or a game does, is square too)
            let mut mi: MONITORINFO = zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            let full = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi) != 0 && rc.left <= mi.rcMonitor.left && rc.top <= mi.rcMonitor.top && rc.right >= mi.rcMonitor.right && rc.bottom >= mi.rcMonitor.bottom;
            let round = corner_radius(ctx.build, IsZoomed(hwnd) != 0 || full, pref, windows_sys::Win32::UI::HiDpi::GetDpiForWindow(hwnd));
            ctx.out.push((rc, round));
        }
        1
    }
    let mut ctx = Ctx { own, build: super::menucap::windows_build(), out: Vec::new() };
    unsafe {
        EnumWindows(Some(each), &mut ctx as *mut _ as LPARAM);
    }
    ctx.out
        .iter()
        .map(|(rc, round)| {
            let r = R { l: (rc.left - shot.x).clamp(0, shot.w), t: (rc.top - shot.y).clamp(0, shot.h), r: (rc.right - shot.x).clamp(0, shot.w), b: (rc.bottom - shot.y).clamp(0, shot.h) };
            // (a window that reaches past the screen is cut there: its corners are not all in
            // the picture, and it goes out square)
            let whole = rc.left - shot.x >= 0 && rc.top - shot.y >= 0 && rc.right - shot.x <= shot.w && rc.bottom - shot.y <= shot.h;
            (r, if whole { *round } else { 0.0 })
        })
        .filter(|(r, _)| r.w() >= 40 && r.h() >= 40)
        .collect()
}

/// Every monitor as a rectangle in overlay coordinates.
fn monitors(shot: &Shot) -> Vec<R> {
    unsafe extern "system" fn each(_: HMONITOR, _: HDC, rc: *mut RECT, lp: LPARAM) -> BOOL {
        (*(lp as *mut Vec<RECT>)).push(*rc);
        1
    }
    let mut out: Vec<RECT> = Vec::new();
    unsafe {
        EnumDisplayMonitors(null_mut(), std::ptr::null(), Some(each), &mut out as *mut _ as LPARAM);
    }
    out.iter().map(|rc| R { l: rc.left - shot.x, t: rc.top - shot.y, r: rc.right - shot.x, b: rc.bottom - shot.y }).collect()
}

fn xy(lp: LPARAM) -> (i32, i32) {
    ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        let taken = OV.with(|o| o.try_borrow_mut().ok().and_then(|mut g| g.take()));
        drop(taken);
        if crate::oneshot() {
            // The one-shot run ends once nothing is left on screen (see main's timer).
            SetTimer(crate::tray_hwnd(), 99, 200, None);
        }
        return 0;
    }
    let res = OV.with(|o| match o.try_borrow_mut() {
        Ok(mut g) => g.as_mut().filter(|h| h.hwnd == hwnd).map(|h| h.handle(msg, wp, lp)),
        Err(_) => None,
    });
    match res {
        Some((Some(r), act)) => {
            perform(hwnd, act);
            r
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Closes the overlay: what the next capture starts from is kept (`keep`), and the window goes.
fn close(hwnd: HWND) {
    keep();
    unsafe {
        DestroyWindow(hwnd);
    }
}

/// A capture was cancelled (`Action::Close`): its window fades away while the menu folds back
/// (`Overlay::leave`, `Host::leave`), and goes when that is done; at once where nothing moves
/// (less motion asked for, a one-shot run, a countdown).
fn cancel(hwnd: HWND) {
    // (how it stands: not leaving and cannot, just begun or still on its way, or gone)
    let state = OV.with(|o| o.borrow_mut().as_mut().filter(|h| h.hwnd == hwnd).map(|h| if h.leaving { Some(h.ov.left()) } else { h.leave().then_some(false) }));
    match state {
        // (leaving: the frames go on until it has left)
        Some(Some(false)) => {}
        // (left: what was to be kept was kept when it began to leave)
        Some(Some(true)) => unsafe {
            DestroyWindow(hwnd);
        },
        _ => close(hwnd),
    }
}

/// Keeps what the next capture starts from: the colour, the size and the area.
fn keep() {
    OV.with(|o| {
        if let Some(h) = o.borrow().as_ref() {
            keep_of(&h.ov);
        }
    });
}

fn keep_of(ov: &Overlay) {
    let (color, width) = (ov.color, ov.width);
    // (the place of a picture marked up again is not an area the user chose)
    let rect = ov.sel.filter(|_| ov.laid.is_none()).map(|s| [s.l + ov.shot.x, s.t + ov.shot.y, s.r + ov.shot.x, s.b + ov.shot.y]);
    config::update(|c| {
        c.arrow_color = color;
        c.arrow_width = width;
        if rect.is_some() {
            c.last_rect = rect;
        }
    });
}

fn perform(hwnd: HWND, act: Action) {
    let delayed = DELAYED.with(|d| d.take()) && act == Action::Save;
    match act {
        Action::None => return,
        Action::Close => {
            cancel(hwnd);
            return;
        }
        Action::Count => {
            OV.with(|o| {
                if let Some(h) = o.borrow_mut().as_mut() {
                    h.count_open();
                }
            });
            return;
        }
        Action::Retake => {
            // "Now" under Delay capture: the overlay's window is not on the screen for the
            // moment the screen is taken again; the area and the marks stay as they are, the
            // menu is back over the new picture, and it is saved and copied, as at zero of a
            // countdown (`finish_delayed`).
            unsafe {
                veil_style(hwnd, true, false);
                SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA);
                windows_sys::Win32::Graphics::Dwm::DwmFlush();
                windows_sys::Win32::Graphics::Dwm::DwmFlush();
            }
            // (and a capture card that could not be kept out of captures steps aside: thumb.rs)
            let aside = super::thumb::step_aside();
            let shot = screen_again();
            // (the windows as they are on it: a picked window that is still exactly there keeps
            // its shadow and round corners)
            let wins = shot.as_ref().map(|s| wins_of(hwnd, s));
            if aside {
                super::thumb::step_back();
            }
            let taken = OV.with(|o| {
                let mut g = o.borrow_mut();
                let Some(h) = g.as_mut() else { return false };
                if shot.map(|s| h.ov.retake_with(s, wins)).unwrap_or(false) {
                    let (ov, frame) = h.parts();
                    ov.compose(frame, ov.bounds());
                    ov.prev_ext = ov.extent();
                    true
                } else {
                    // (the old picture, the area and the marks stay; a note says so)
                    let (t, l) = crate::ui::overlay::count::RETAKE_FAILED;
                    crate::sound::play(crate::sound::Sound::Error);
                    crate::notify(t, l);
                    false
                }
            });
            unsafe {
                SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
                veil_style(hwnd, false, false);
                InvalidateRect(hwnd, null_mut(), 0);
            }
            if taken {
                DELAYED.with(|d| d.set(true));
                perform(hwnd, Action::Save);
            }
            return;
        }
        Action::Record | Action::Gif | Action::Scroll | Action::ScrollHand => {
            let from = HANDOFF.with(|h| h.take());
            let rect = OV.with(|o| {
                o.borrow().as_ref().map(|h| &h.ov).and_then(|ov| {
                    ov.sel.map(|s| (s.l + ov.shot.x, s.t + ov.shot.y, s.r + ov.shot.x, s.b + ov.shot.y))
                })
            });
            let Some((l, t, r, b)) = rect else { return };
            close(hwnd);
            if act == Action::Scroll {
                crate::scroll::start(l, t, r, b);
            } else if act == Action::ScrollHand {
                crate::scroll::start_hand(l, t, r, b);
            } else {
                crate::rec::start_from(l, t, r, b, act == Action::Gif, from);
            }
            return;
        }
        _ => {}
    }
    // The selection as a picture without its marks, for its text to be read: a freeform area
    // (and a see-through backdrop, a window with its shadow, a see-through picture marked up
    // again: `clear`) comes laid on white, as reading has no use for see-through pixels.
    let bare = || {
        OV.with(|o| {
            o.borrow().as_ref().map(|h| &h.ov).and_then(|ov| {
                let img = ov.picture(false)?;
                Some(if ov.clear() { output::on_white(&img) } else { img })
            })
        })
    };
    // What goes out, made once (`picture_out`): the picture with its marks, wearing its
    // backdrop or a window's shadow, its see-through pixels kept (`clear`: copied and saved
    // as a PNG with alpha, pinned so, laid on white only for what has no use for them); where
    // it lies on the screen; and where it shows there, for its card to fly in from.
    let made = || {
        OV.with(|o| {
            o.borrow().as_ref().map(|h| &h.ov).and_then(|ov| {
                let s = ov.sel?;
                let img = ov.picture_out()?;
                // (a freeform edge makes the picture larger on every side: it stands that much
                // further out)
                // (only that: a picture marked up again may be larger than it is shown)
                // (a backdrop's margin and the room for a window's shadow do the same)
                let pad = if ov.backdrop.is_none() && ov.shaped() { ((img.w as i32 - (s.r.min(ov.shot.w) - s.l.max(0))) / 2).max(0) } else { ov.outset() };
                let (x, y) = (s.l.max(0) + ov.shot.x - pad, s.t.max(0) + ov.shot.y - pad);
                // (a picture shown smaller flies from where it was seen, at the size it was
                // seen; what goes out keeps its full size)
                let from = ov.shown_out().map(|r| (r.l + ov.shot.x, r.t + ov.shot.y, r.w(), r.h())).unwrap_or((x, y, img.w as i32, img.h as i32));
                Some(Made { clear: ov.clear(), img, x, y, from })
            })
        })
    };
    // Nothing made: there is no picture, or its backdrop is too large to be made. Then the
    // picture stays open as it is, and the second is said.
    let not_made = || {
        if OV.with(|o| o.borrow().as_ref().is_some_and(|h| h.ov.backdrop.is_some() && h.ov.sel.is_some())) {
            let (t, l) = crate::ui::overlay::backdrop::TOO_LARGE;
            crate::sound::play(crate::sound::Sound::Error);
            crate::notify(t, l);
        }
    };
    // The area of a capture that was completed (copied, saved, pinned): what "Repeat last
    // area" takes again. An area that was only selected and then closed is not one.
    let completed = || {
        let rect = OV.with(|o| o.borrow().as_ref().and_then(|h| h.ov.sel.filter(|_| h.ov.laid.is_none()).map(|s| [s.l + h.ov.shot.x, s.t + h.ov.shot.y, s.r + h.ov.shot.x, s.b + h.ov.shot.y])));
        if let Some(rect) = rect {
            config::update(|c| c.last_shot = Some(rect));
        }
    };
    let notify = config::get().toasts;
    match act {
        Action::Ocr => {
            // The text is read from the screen as it was, without the marks drawn over it; the
            // words found are shown on the picture, to be picked with the mouse.
            let Some(img) = bare() else { return };
            unsafe {
                SetCursor(LoadCursorW(null_mut(), IDC_WAIT));
            }
            match crate::ocr::read(img) {
                crate::ocr::Read::Words(words) => {
                    let shown = OV.with(|o| o.borrow_mut().as_mut().map(|h| h.ov.set_words(words)).unwrap_or(false));
                    if shown {
                        unsafe {
                            InvalidateRect(hwnd, null_mut(), 0);
                        }
                    } else {
                        crate::sound::play(crate::sound::Sound::Error);
                        crate::notify("No text found", "Nothing in the selection could be read as text.");
                    }
                }
                crate::ocr::Read::Nothing => {
                    crate::sound::play(crate::sound::Sound::Error);
                    crate::notify("No text found", "Nothing in the selection could be read as text.");
                }
                crate::ocr::Read::Unavailable => {
                    crate::sound::play(crate::sound::Sound::Error);
                    crate::notify("Text cannot be read here", "Windows has no text recognition installed for your languages (Settings, Time & language, Language).");
                }
            }
            return;
        }
        Action::Private => {
            // The text is read from the screen as it was (as for copying text); the private
            // details found get a blur each, and the overlay stays open to be checked.
            let Some(img) = bare() else { return };
            unsafe {
                SetCursor(LoadCursorW(null_mut(), IDC_WAIT));
            }
            match crate::ocr::read(img) {
                crate::ocr::Read::Words(words) => {
                    let n = OV.with(|o| o.borrow_mut().as_mut().map(|h| h.ov.hide_private(&words)).unwrap_or(0));
                    if n > 0 {
                        unsafe {
                            InvalidateRect(hwnd, null_mut(), 0);
                        }
                        crate::notify(&if n == 1 { "Hid 1 private detail".to_string() } else { format!("Hid {n} private details") }, "Check them. The same button (Ctrl+H) shows them again.");
                    } else {
                        crate::notify("Nothing private found", "No e-mail address, phone number, card number or IBAN was found in the selection.");
                    }
                }
                crate::ocr::Read::Nothing => crate::notify("Nothing private found", "No text could be read in the selection."),
                crate::ocr::Read::Unavailable => {
                    crate::sound::play(crate::sound::Sound::Error);
                    crate::notify("Text cannot be read here", "Windows has no text recognition installed for your languages (Settings, Time & language, Language).");
                }
            }
            return;
        }
        Action::CopyColor => {
            let Some(hex) = OV.with(|o| o.borrow().as_ref().map(|h| h.ov.picked.clone())).filter(|t| !t.is_empty()) else { return };
            // (a test writes the colour to a file and leaves the clipboard alone)
            if let Some(f) = crate::test_env("SKYSHOT_COLOR_OUT") {
                let _ = std::fs::write(f, &hex);
                close(hwnd);
                return;
            }
            if !crate::clip::copy_again(&hex) {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The colour could not be copied. Try again.");
                return;
            }
            close(hwnd);
            crate::sound::play(crate::sound::Sound::TextCopied);
            crate::notify("Copied the colour", &hex);
            return;
        }
        Action::TextPicked => {
            let Some(t) = OV.with(|o| o.borrow().as_ref().map(|h| h.ov.picked.clone())).filter(|t| !t.is_empty()) else { return };
            // (a test writes the text to a file and leaves the clipboard alone)
            if let Some(f) = crate::test_env("SKYSHOT_OCR_OUT") {
                let _ = std::fs::write(f, &t);
                close(hwnd);
                return;
            }
            // (the picture stays open until the text is on the clipboard)
            if !crate::clip::copy_again(&t) {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The text could not be copied. The screenshot is still open: try again.");
                return;
            }
            close(hwnd);
            crate::sound::play(crate::sound::Sound::TextCopied);
            // (the note shows how the text begins)
            let first: String = t.lines().next().unwrap_or("").chars().take(46).collect();
            let more = t.chars().count() > first.chars().count();
            crate::notify("Copied the text", &format!("{}{}", first, if more { "…" } else { "" }));
            return;
        }
        Action::Pin => {
            let Some(Made { img, clear, x, y, .. }) = made() else { return not_made() };
            if crate::pin::count() >= crate::ui::pin::MAX {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "Pin limit reached. Close a pinned picture and try again.");
                return;
            }
            // (pinned first, then the overlay goes: a picture that could not be pinned is
            // still open) (a freeform area is pinned with its outside see-through)
            if !crate::pin::open_with(img, x, y, clear) {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The picture could not be pinned. It is still open.");
                return;
            }
            completed();
            close(hwnd);
            crate::sound::play(crate::sound::Sound::Shutter);
            return;
        }
        Action::Print => {
            // The selection as it would be copied, with its marks; the overlay goes and
            // Skyshot's print window opens on it (print.rs). (laid on white: paper has no
            // see-through pixels)
            let Some(Made { img, clear, .. }) = made() else { return not_made() };
            let img = if clear { output::on_white(&img) } else { img };
            completed();
            close(hwnd);
            config::count(config::Counted::Shot);
            crate::sound::play(crate::sound::Sound::Shutter);
            if !super::print::open(img) {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The print window could not be opened.");
            }
            return;
        }
        _ => {}
    }
    let Some(made) = made() else { return not_made() };
    if delayed {
        return finish_delayed(hwnd, made, notify, &completed);
    }
    let Made { img, clear, from, .. } = made;
    match act {
        Action::Copy => {
            // (the picture stays open until it is on the clipboard: a copy that fails loses
            // nothing, and can be tried again)
            // (the same picture is the thumbnail's that says it was copied: a see-through one
            // is copied from where it is, and then goes to the card)
            let (copied, card) = if clear {
                let ok = copy_clear(&img);
                (ok, notify.then_some(img))
            } else {
                let card = notify.then(|| img.clone());
                (copy_out(img), card)
            };
            if !copied {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The screenshot could not be copied. It is still open: try again.");
            } else {
                completed();
                close(hwnd);
                config::count(config::Counted::Shot);
                crate::sound::play(crate::sound::Sound::Shutter);
                super::thumb::fly_from(from.0, from.1, from.2, from.3);
                match card {
                    Some(img) if clear => super::thumb::show_clear("Copied", img),
                    Some(img) => crate::shot_done("Copied", img),
                    None => {}
                }
            }
        }
        Action::Save | Action::SavePdf => {
            // Straight into the folder chosen in the panel, under the next free number; or
            // where the save dialog says. (Cancelled there: back to the picture, nothing lost.)
            let ext = if act == Action::SavePdf { "pdf" } else { "png" };
            let Some(path) = output::target(false, "Screenshot", ext, hwnd as isize) else { return };
            // Written beside its place and put there whole (a write that fails halfway leaves
            // no half file); and the picture stays open until it is saved, so that a save that
            // fails loses nothing.
            if !write_out(&img, clear, ext, &path) {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The screenshot could not be saved. It is still open: try again, or copy it.");
                return;
            }
            completed();
            close(hwnd);
            config::count(config::Counted::Shot);
            crate::sound::play(crate::sound::Sound::Shutter);
            super::thumb::fly_from(from.0, from.1, from.2, from.3);
            if notify && ext == "png" && clear {
                super::thumb::show_clear("Saved", img);
            } else if notify && ext == "png" {
                crate::shot_done("Saved", img);
            } else if notify {
                // (a PDF: the same card in the corner, its buttons for the file; laid on white,
                // as the PDF has it)
                super::thumb::show_pdf(if clear { output::on_white(&img) } else { img }, &path);
            }
        }
        _ => {}
    }
}

/// Writes the picture to its file, whole or not at all; false when it could not be written
/// (the empty file that held the name, if this save made it, is taken away again).
fn write_out(img: &output::Image, clear: bool, ext: &str, path: &std::path::Path) -> bool {
    let ok = if clear { output::encode_cut(img, ext, true) } else { output::encode_as(img, ext) }.map(|d| config::write_safely(path, &d)).unwrap_or(false);
    if !ok && std::fs::metadata(path).map(|m| m.len() == 0).unwrap_or(false) {
        let _ = std::fs::remove_file(path);
    }
    ok
}

/// The screen as it is now, for an area that is taken again.
fn screen_again() -> Option<Shot> {
    #[cfg(test)]
    if on_trial() {
        return TRIAL.with(|t| t.borrow().as_ref().and_then(|t| t.screen.as_ref().map(|s| Shot { x: s.x, y: s.y, w: s.w, h: s.h, px: s.px.clone() })));
    }
    capture::capture(config::get().capture_cursor)
}

/// What a delayed capture says when only one of its two went well, and whether it went out
/// (the picture is somewhere: in its file or on the clipboard).
pub fn delayed_outcome(saved: bool, copied: bool) -> (bool, Option<&'static str>) {
    match (saved, copied) {
        (true, true) => (true, None),
        (true, false) => (true, Some("Saved, but the screenshot could not be copied.")),
        (false, true) => (true, Some("Copied, but the screenshot could not be saved.")),
        (false, false) => (false, Some("The screenshot could not be saved or copied. It is still open: try again.")),
    }
}

/// A delayed capture goes out (zero of Delay capture, and its "now"): the picture just taken
/// again is saved as Save saves it (the same folder, name and format, the same question where
/// to) and copied as Copy copies it; the shutter is heard once, and its card flies in from the
/// area once the menu growing back over the new picture has settled. The overlay stays open
/// for more. One of the two failing does not stop the other, and one note says which.
fn finish_delayed(hwnd: HWND, made: Made, cards: bool, completed: &dyn Fn()) {
    let Made { img, clear, from, .. } = made;
    let trial = on_trial();
    let say = |note: &'static str| {
        #[cfg(test)]
        if trial {
            return TRIAL.with(|t| t.borrow_mut().as_mut().unwrap().notes.push(note));
        }
        crate::notify("Skyshot", note);
    };
    // (asked where each file goes, and "Cancel" there: nothing goes out, as after Save)
    let path = delayed_place(hwnd);
    if path.is_none() && !trial && config::get().ask_save {
        return;
    }
    let saved = path.as_ref().is_some_and(|p| write_out(&img, clear, "png", p));
    let copied = delayed_copy(&img, clear);
    let (went, note) = delayed_outcome(saved, copied);
    if !went {
        crate::sound::play(crate::sound::Sound::Error);
        return say(note.unwrap_or_default());
    }
    completed();
    config::count(config::Counted::Shot);
    crate::sound::play(crate::sound::Sound::Shutter);
    if let Some(note) = note {
        say(note);
    }
    let label = if saved { "Saved" } else { "Copied" };
    // (the card never covers the menu as it grows back)
    let wait = OV.with(|o| o.borrow().as_ref().map(|h| h.ov.count_settles_in()).unwrap_or(0));
    #[cfg(test)]
    if trial {
        return TRIAL.with(|t| t.borrow_mut().as_mut().unwrap().done.push(Done { saved: path.filter(|_| saved), label, from, wait }));
    }
    if cards {
        card_later((label, img, clear, from), wait);
    }
}

type Card = (&'static str, output::Image, bool, (i32, i32, i32, i32));

thread_local! {
    /// A delayed capture's card while it waits for the menu to settle, and its timer.
    static CARD: RefCell<Option<(usize, Card)>> = const { RefCell::new(None) };
}

/// Shows a delayed capture's card, flying in from its area, `wait` ms from now (one still
/// waiting is shown first).
fn card_later(card: Card, wait: u32) {
    card_now();
    let id = if wait == 0 { 0 } else { unsafe { SetTimer(null_mut(), 0, wait, Some(card_tick)) } };
    CARD.with(|c| *c.borrow_mut() = Some((id, card)));
    if id == 0 {
        card_now();
    }
}

unsafe extern "system" fn card_tick(_: HWND, _: u32, _: usize, _: u32) {
    card_now();
}

fn card_now() {
    let Some((id, (label, img, clear, from))) = CARD.with(|c| c.borrow_mut().take()) else { return };
    if id != 0 {
        unsafe {
            KillTimer(null_mut(), id);
        }
    }
    super::thumb::fly_from(from.0, from.1, from.2, from.3);
    if clear {
        super::thumb::show_clear(label, img);
    } else {
        crate::shot_done(label, img);
    }
}

/// Where a delayed capture's file goes: where Save's goes.
fn delayed_place(hwnd: HWND) -> Option<std::path::PathBuf> {
    #[cfg(test)]
    if on_trial() {
        return TRIAL.with(|t| t.borrow().as_ref().and_then(|t| t.dir.clone())).map(|d| output::reserve(&d, "Screenshot", "png"));
    }
    output::target(false, "Screenshot", "png", hwnd as isize)
}

/// Puts a delayed capture on the clipboard, as Copy does.
fn delayed_copy(img: &output::Image, clear: bool) -> bool {
    #[cfg(test)]
    if on_trial() {
        return TRIAL.with(|t| {
            let mut t = t.borrow_mut();
            let t = t.as_mut().unwrap();
            if t.copies {
                t.copied.push(img.clone());
            }
            t.copies
        });
    }
    if clear {
        copy_clear(img)
    } else {
        copy_out(img.clone())
    }
}

/// Whether a test stands in for the world a delayed capture goes out to (`Trial`).
fn on_trial() -> bool {
    #[cfg(test)]
    return TRIAL.with(|t| t.borrow().is_some());
    #[cfg(not(test))]
    false
}

/// A test in place of the world a delayed capture goes out to: the screen it is given when
/// it takes the area again, where its file goes, whether the clipboard takes it; and what
/// was done. Nothing of the real screen, clipboard or folders is touched while one is set,
/// no note or card is shown, and the overlay's window is never put on the screen.
#[cfg(test)]
#[derive(Default)]
struct Trial {
    screen: Option<Shot>,
    dir: Option<std::path::PathBuf>,
    copies: bool,
    copied: Vec<output::Image>,
    notes: Vec<&'static str>,
    done: Vec<Done>,
}

/// One capture that went out in a test: its file, what its card says, where the card flies
/// from, and how long it waits for the menu to settle (ms).
#[cfg(test)]
struct Done {
    saved: Option<std::path::PathBuf>,
    label: &'static str,
    from: (i32, i32, i32, i32),
    wait: u32,
}

#[cfg(test)]
thread_local! {
    static TRIAL: RefCell<Option<Trial>> = const { RefCell::new(None) };
}

/// What goes out of the overlay, made once (`perform`): the picture, whether it keeps
/// see-through pixels, where it lies on the screen, and where its card flies in from (x, y,
/// w, h).
struct Made {
    img: output::Image,
    clear: bool,
    x: i32,
    y: i32,
    from: (i32, i32, i32, i32),
}

/// Puts a picture on the clipboard; and, when that worked, into the clipboard history and out
/// to the other computers when sharing is on (packed on a thread of its own).
pub fn copy_out(img: output::Image) -> bool {
    if !output::copy_to_clipboard(crate::tray_hwnd(), &img) {
        return false;
    }
    let share = config::get().share_pictures && crate::sync::active();
    std::thread::spawn(move || {
        if let Some(png) = output::encode_png(&img) {
            crate::history::add_image(&img, &png, None);
            if share {
                crate::sync::send_picture(png);
            }
        }
    });
    true
}

/// Puts a freeform area on the clipboard: as a PNG with its see-through pixels (what programs
/// that take PNG paste), and laid on white as the plain bitmap every program can paste. The
/// same PNG goes into the clipboard history and out to the other computers when sharing is on.
pub fn copy_clear(img: &output::Image) -> bool {
    let Some(png) = output::encode_png_clear(img) else { return false };
    let flat = output::on_white(img);
    if !output::copy_with_png(crate::tray_hwnd(), &flat, Some(&png)) {
        return false;
    }
    let share = config::get().share_pictures && crate::sync::active();
    std::thread::spawn(move || {
        crate::history::add_image(&flat, &png, None);
        if share {
            crate::sync::send_picture(png);
        }
    });
    true
}

/// The Windows cursor for what the overlay asks for.
fn cursor_id(c: Cursor) -> *const u16 {
    match c {
        Cursor::Arrow => IDC_ARROW,
        Cursor::Hand => IDC_HAND,
        // (the eyedropper is made here, `dropper_cursor`; the cross stands in if it cannot be)
        Cursor::Cross | Cursor::Dropper => IDC_CROSS,
        Cursor::Move => IDC_SIZEALL,
        Cursor::IBeam => IDC_IBEAM,
        Cursor::SizeWE => IDC_SIZEWE,
        Cursor::SizeNS => IDC_SIZENS,
        Cursor::SizeNWSE => IDC_SIZENWSE,
        Cursor::SizeNESW => IDC_SIZENESW,
    }
}

impl Host {
    fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> (Option<LRESULT>, Action) {
        // (leaving: it only paints its frames; the mouse goes through it, and no key is its own)
        if self.leaving && !matches!(msg, WM_ERASEBKGND | WM_PAINT | WM_FRAME) {
            return (None, Action::None);
        }
        unsafe {
            let res = match msg {
                WM_ERASEBKGND => (Some(1), Action::None),
                WM_PAINT => {
                    let t0 = std::time::Instant::now();
                    {
                        let (ov, frame) = self.parts();
                        ov.update_frame(frame);
                    }
                    // (`SKYSHOT_BENCH=file`: how long each frame took to draw)
                    if let Some(f) = crate::test_env("SKYSHOT_BENCH") {
                        use std::io::Write;
                        if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
                            let _ = writeln!(out, "frame {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0);
                        }
                    }
                    let mut ps: PAINTSTRUCT = zeroed();
                    let hdc = BeginPaint(self.hwnd, &mut ps);
                    let r = ps.rcPaint;
                    BitBlt(hdc, r.left, r.top, r.right - r.left, r.bottom - r.top, self.memdc, r.left, r.top, SRCCOPY);
                    EndPaint(self.hwnd, &ps);
                    (Some(0), Action::None)
                }
                WM_SETCURSOR => {
                    let c = self.ov.cursor();
                    let id = cursor_id(c);
                    let mut cur = if c == Cursor::Dropper {
                        dropper_cursor(self.ov.scale)
                    } else if id == IDC_CROSS {
                        cross_cursor(self.ov.scale)
                    } else {
                        null_mut()
                    };
                    if cur.is_null() {
                        cur = LoadCursorW(null_mut(), id);
                    }
                    SetCursor(cur);
                    (Some(1), Action::None)
                }
                WM_LBUTTONDOWN => {
                    let (x, y) = xy(lp);
                    SetCapture(self.hwnd);
                    self.ov.shift = wp & 0x4 != 0;
                    // (MK_CONTROL: an area dragged with Ctrl held is copied at once)
                    self.ov.cmd = wp & 0x8 != 0;
                    // (Alt: a new area is drawn by hand around what is wanted)
                    self.ov.alt = GetKeyState(VK_MENU as i32) < 0;
                    self.ov.lbutton_down(x, y);
                    (Some(0), Action::None)
                }
                // Another window took the mouse in the middle of a drag: its end never comes.
                WM_CAPTURECHANGED if lp as HWND != self.hwnd => {
                    self.ov.drag_lost();
                    (Some(0), Action::None)
                }
                // The middle button: the area dragged with it is copied at once.
                WM_MBUTTONDOWN => {
                    let (x, y) = xy(lp);
                    SetCapture(self.hwnd);
                    self.ov.shift = wp & 0x4 != 0;
                    self.ov.mbutton_down(x, y);
                    (Some(0), Action::None)
                }
                WM_MBUTTONUP => {
                    let (x, y) = xy(lp);
                    let a = self.ov.mbutton_up(x, y);
                    // (MK_LBUTTON: the left button is still dragging something of its own)
                    if wp & 0x1 == 0 {
                        ReleaseCapture();
                    }
                    (Some(0), a)
                }
                WM_MOUSEMOVE => {
                    let (x, y) = xy(lp);
                    self.ov.shift = wp & 0x4 != 0;
                    self.ov.mouse_move(x, y);
                    (Some(0), Action::None)
                }
                WM_LBUTTONUP => {
                    let (x, y) = xy(lp);
                    self.ov.shift = wp & 0x4 != 0;
                    let a = self.ov.lbutton_up(x, y);
                    // (MK_MBUTTON: the middle button is still dragging an area of its own)
                    if wp & 0x10 == 0 {
                        ReleaseCapture();
                    }
                    // The selection may now lie on a monitor with another scaling: the toolbar
                    // and the handles are sized for the monitor it is on. (A test renders at
                    // the system's scaling throughout.)
                    if let (false, Some(s)) = (crate::oneshot(), self.ov.sel) {
                        let scale = crate::scale_at(self.ov.shot.x + (s.l + s.r) / 2, self.ov.shot.y + (s.t + s.b) / 2);
                        self.ov.set_scale(scale);
                    }
                    // (a test reads where the toolbar's buttons and the shapes menu are:
                    // `SKYSHOT_BAR_OUT=file`, one "name x y" a line, the middle of each)
                    if let Some(f) = crate::test_env("SKYSHOT_BAR_OUT") {
                        let mut out = String::new();
                        if let Some(bar) = self.ov.layout() {
                            for (b, r) in &bar.items {
                                out.push_str(&format!("{} {} {}
", self.ov.btn_name(*b), (r.l + r.r) / 2, (r.t + r.b) / 2));
                            }
                        }
                        if let Some(row) = self.ov.row_layout() {
                            for (b, r) in &row.items {
                                out.push_str(&format!("{} {} {}
", self.ov.btn_name(*b), (r.l + r.r) / 2, (r.t + r.b) / 2));
                            }
                        }
                        let _ = std::fs::write(f, out);
                    }
                    (Some(0), a)
                }
                WM_RBUTTONUP => {
                    let (x, y) = xy(lp);
                    (Some(0), self.ov.rbutton_up(x, y))
                }
                WM_MOUSEWHEEL => {
                    let d = ((wp >> 16) & 0xffff) as i16;
                    self.ov.wheel(d > 0);
                    (Some(0), Action::None)
                }
                // Shift pressed or let go in the middle of a drag: what is being drawn is
                // straightened (or freed) at once, not only at the next move of the mouse.
                // Alt alone does nothing here (it draws a freeform area with the mouse): let go,
                // it would otherwise put the window in menu mode and eat the next key.
                WM_SYSKEYDOWN | WM_SYSKEYUP if wp as u16 == VK_MENU => (Some(0), Action::None),
                WM_KEYDOWN | WM_KEYUP if wp as u16 == VK_SHIFT => {
                    self.ov.shift = msg == WM_KEYDOWN;
                    let (x, y) = self.ov.mouse;
                    self.ov.mouse_move(x, y);
                    (Some(0), Action::None)
                }
                WM_KEYDOWN => {
                    let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
                    let shift = GetKeyState(VK_SHIFT as i32) < 0;
                    let k = match wp as u16 {
                        VK_ESCAPE => Key::Esc,
                        VK_RETURN => Key::Enter,
                        VK_LEFT => Key::Left,
                        VK_RIGHT => Key::Right,
                        VK_UP => Key::Up,
                        VK_DOWN => Key::Down,
                        VK_DELETE => Key::Delete,
                        k @ 0x41..=0x5A => Key::Letter(k as u8),
                        _ => Key::Other,
                    };
                    (Some(0), self.ov.key_down(k, ctrl, shift))
                }
                WM_CHAR => {
                    let c = wp as u32;
                    match c {
                        0xD800..=0xDBFF => self.half = c,
                        0xDC00..=0xDFFF => {
                            if self.half != 0 {
                                self.ov.type_char(0x10000 + ((self.half - 0xD800) << 10) + (c - 0xDC00));
                            }
                            self.half = 0;
                        }
                        _ => {
                            self.half = 0;
                            self.ov.type_char(c);
                        }
                    }
                    (Some(0), Action::None)
                }
                WM_FRAME => {
                    if let Some(p) = &self.pacer {
                        p.pending.store(false, std::sync::atomic::Ordering::Release);
                    }
                    self.ov.tick();
                    (Some(0), if self.leaving { self.leave_frame() } else { self.count_frame() })
                }
                _ => (None, Action::None),
            };
            // (frames only while the toolbar is gliding)
            if self.ov.animating() != self.gliding {
                self.gliding = !self.gliding;
                if self.gliding {
                    self.pacer = Some(Pacer::start(self.hwnd));
                } else {
                    self.pacer = None;
                    self.ov.tick();
                }
            }
            self.invalidate();
            res
        }
    }
}

#[cfg(test)]
mod tests {
    use super::corner_radius;

    /// Mark up while the overlay is busy: refused before the screen is taken, the picture
    /// given back as it was, and nothing said (the card or the history says it, once).
    #[test]
    fn a_picture_that_cannot_open_comes_back() {
        use super::*;
        let img = output::Image { w: 30, h: 20, px: [9u8, 80, 160, 255].repeat(600) };
        let back = OV.with(|o| {
            let _held = o.borrow_mut();
            assert!(!can_open());
            try_open_picture(img.clone())
        });
        let Err((why, back)) = back else { panic!("it opened") };
        assert!(why == Refused::Busy && back.px == img.px && (back.w, back.h) == (30, 20));
        let Err((why, back)) = try_open_picture(output::Image { w: 0, h: 0, px: Vec::new() }) else { panic!() };
        assert!(why == Refused::Empty && back.w == 0);
    }

    /// An overlay over a made-up screen (grey `v`), with an area chosen and a mark drawn, in a
    /// window that is never shown; and the world it goes out to a test's (`Trial`), with a
    /// made-up screen (grey `now`) to take again and a folder of its own.
    fn on_a_made_up_screen(v: u8, now: Option<u8>, dir: Option<&std::path::Path>, copies: bool) -> super::HWND {
        use super::*;
        let (w, h) = (640, 400);
        let grey = |v: u8| Shot { x: 0, y: 0, w, h, px: [v, v, v, 255].repeat((w * h) as usize) };
        unsafe {
            let hinst = GetModuleHandleW(null_mut());
            let class = wide("SkyshotOverlayTrial");
            static REG: Once = Once::new();
            REG.call_once(|| {
                let mut wc: WNDCLASSW = zeroed();
                wc.lpfnWndProc = Some(wndproc);
                wc.hInstance = hinst;
                wc.lpszClassName = class.as_ptr();
                RegisterClassW(&wc);
            });
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.as_ptr(), std::ptr::null(), WS_POPUP, -32000, -32000, w, h, null_mut(), null_mut(), hinst, null_mut());
            assert!(!hwnd.is_null());
            let screen = GetDC(null_mut());
            let memdc = CreateCompatibleDC(screen);
            ReleaseDC(null_mut(), screen);
            let mut bi: BITMAPINFO = zeroed();
            bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            (bi.bmiHeader.biWidth, bi.bmiHeader.biHeight, bi.bmiHeader.biPlanes, bi.bmiHeader.biBitCount) = (w, -h, 1, 32);
            let mut bits: *mut c_void = null_mut();
            let dib = CreateDIBSection(memdc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            assert!(!dib.is_null() && !bits.is_null());
            let old_bmp = SelectObject(memdc, dib);
            let mut ov = Overlay::new(grey(v), 1.0, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
            ov.animate = true;
            ov.lbutton_down(100, 60);
            ov.mouse_move(300, 200);
            ov.mouse_move(500, 300);
            ov.lbutton_up(500, 300);
            assert_eq!(ov.sel, Some(R { l: 100, t: 60, r: 500, b: 300 }));
            ov.marks.push(Mark::Rect { l: 150.0, t: 100.0, r: 300.0, b: 200.0, color: COLORS[0], width: 6.0 });
            OV.with(|o| *o.borrow_mut() = Some(Host { hwnd, memdc, dib, old_bmp, bits: bits as *mut u8, ov, gliding: false, pacer: None, half: 0, count: None, leaving: false, before: std::ptr::null_mut() }));
            TRIAL.with(|t| *t.borrow_mut() = Some(Trial { screen: now.map(grey), dir: dir.map(|d| d.to_path_buf()), copies, ..Default::default() }));
            hwnd
        }
    }

    /// Delay capture saves and copies, and the menu stays for more. At zero of its countdown,
    /// and at once by its "now", the area is taken again with its marks, saved once and copied
    /// once (the same picture), the shutter is heard once, and the overlay stays open on the
    /// new picture with the menu growing back (after a countdown) or there; the card flies in
    /// from the area once that menu has settled. One of the two failing does not stop the
    /// other, and one note says which; when neither works nothing went out; when the screen
    /// cannot be taken again all is as it was: the old picture, the menu back, nothing saved
    /// or copied.
    #[test]
    fn a_delayed_capture_saves_copies_and_brings_the_menu_back() {
        use super::*;
        use crate::sound::{asked, Sound};
        use crate::ui::overlay::count::{Phase, Style};
        use crate::ui::overlay::Btn;
        let _held = config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("skyshot-delayed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let files = || std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).collect::<Vec<_>>();
        // (how it is set off: the countdown run to zero, or the "now" chip)
        let zero = |hwnd: HWND, style: Style| {
            let act = OV.with(|o| {
                let mut g = o.borrow_mut();
                let h = g.as_mut().unwrap();
                assert!(h.ov.count_start(Btn::Delay, 3));
                h.ov.count.as_mut().unwrap().style = style;
                // (its windows are made, and never shown)
                use crate::win::count::Pane;
                h.count = Some(CountWin { main: Pane::new(true), strips: [Pane::new(true), Pane::new(true), Pane::new(true), Pane::new(true)], hidden: true });
                h.ov.count_age(3001.0);
                h.count_frame()
            });
            assert_eq!(act, Action::Save, "zero hands the capture on");
            perform(hwnd, act);
        };
        // (closed after each, as Esc or × would)
        let shut = |hwnd: HWND| {
            TRIAL.with(|t| *t.borrow_mut() = Some(Trial::default()));
            close(hwnd);
            assert!(OV.with(|o| o.borrow().is_none()));
        };
        let shots = config::get().stats.shots;
        let mut took = 0;
        for (how, style) in [("zero", Style::Bang), ("zero", Style::Follow), ("zero", Style::Edge), ("now", Style::Bang)] {
            let what = format!("{how}, {style:?}");
            let before = files().len();
            let hwnd = on_a_made_up_screen(90, Some(200), Some(&dir), true);
            asked();
            if how == "zero" {
                zero(hwnd, style);
            } else {
                perform(hwnd, Action::Retake);
            }
            took += 1;
            assert!(!DELAYED.with(|d| d.get()), "{what}");
            // (open on the new picture with the mark, the menu growing back after a countdown)
            let back = OV.with(|o| o.borrow().as_ref().map(|h| (h.ov.shot.px[0], h.ov.marks.len(), h.ov.count.as_ref().map(|c| c.phase))));
            let phase = if how == "zero" { Some(Phase::Back) } else { None };
            assert_eq!(back, Some((200, 1, phase)), "{what}: not open on the new picture");
            let t = TRIAL.with(|t| t.borrow_mut().take()).unwrap();
            assert_eq!((t.done.len(), t.copied.len(), t.notes.len()), (1, 1, 0), "{what}");
            assert_eq!(asked().iter().filter(|s| !matches!(s, Sound::Tick | Sound::LastTick)).copied().collect::<Vec<_>>(), vec![Sound::Shutter], "{what}: one shutter");
            // (one new file, the area of the new screen with the mark on it; the same picture copied)
            let now = files();
            assert_eq!(now.len(), before + 1, "{what}");
            let done = &t.done[0];
            let path = done.saved.clone().expect("saved");
            assert!(now.contains(&path) && path.extension().is_some_and(|e| e == "png"), "{what}: {path:?}");
            let img = output::decode_png(&std::fs::read(&path).unwrap()).expect("a PNG");
            assert_eq!((img.w, img.h), (400, 240), "{what}");
            let at = |x: usize, y: usize| img.px[(y * 400 + x) * 4..][..4].to_vec();
            assert_eq!(at(300, 200), vec![200, 200, 200, 255], "{what}: not the screen as it is now");
            let edge = at(50, 80);
            assert!(edge[0] != edge[1] || edge[1] != edge[2], "{what}: the mark is not on it ({edge:?})");
            assert_eq!((t.copied[0].w, t.copied[0].h), (400, 240), "{what}");
            assert_eq!((done.label, done.from), ("Saved", (100, 60, 400, 240)), "{what}");
            // (the card waits for the menu that grows back, and only for it)
            assert!(if how == "zero" { (150..=700).contains(&done.wait) } else { done.wait == 0 }, "{what}: waits {} ms", done.wait);
            assert_eq!(config::get().last_shot, Some([100, 60, 500, 300]), "{what}");
            shut(hwnd);
        }
        assert_eq!(config::get().stats.shots, shots + took, "each counted once");
        // One of the two fails: the other still happens, the overlay stays, one note says which.
        for (saves, copies, label, note) in [(true, false, "Saved", "Saved, but the screenshot could not be copied."), (false, true, "Copied", "Copied, but the screenshot could not be saved.")] {
            let before = files().len();
            let hwnd = on_a_made_up_screen(90, Some(200), saves.then_some(dir.as_path()), copies);
            asked();
            perform(hwnd, Action::Retake);
            assert!(OV.with(|o| o.borrow().is_some()));
            let t = TRIAL.with(|t| t.borrow_mut().take()).unwrap();
            assert_eq!((t.done.len(), t.done[0].label, t.copied.len(), t.notes.clone()), (1, label, copies as usize, vec![note]));
            assert_eq!((files().len(), asked()), (before + saves as usize, vec![Sound::Shutter]));
            shut(hwnd);
        }
        // Neither: nothing went out, the picture stays open on the new screen, and can be
        // tried again.
        let before = files().len();
        let hwnd = on_a_made_up_screen(90, Some(200), None, false);
        asked();
        perform(hwnd, Action::Retake);
        let t = TRIAL.with(|t| t.borrow_mut().take()).unwrap();
        assert_eq!((t.done.len(), t.copied.len(), t.notes.len(), files().len()), (0, 0, 1, before));
        assert_eq!(asked(), vec![Sound::Error]);
        assert!(OV.with(|o| o.borrow().as_ref().is_some_and(|h| h.ov.shot.px[0] == 200 && h.ov.marks.len() == 1)));
        shut(hwnd);
        // The screen cannot be taken again at zero: nothing is saved or copied, and the menu
        // comes back over the old picture (the system's note says so; neither is shown here).
        let hwnd = on_a_made_up_screen(90, None, Some(&dir), true);
        let failed = OV.with(|o| {
            let mut g = o.borrow_mut();
            let h = g.as_mut().unwrap();
            assert!(h.ov.count_start(Btn::Delay, 3));
            h.ov.count_age(3001.0);
            // (as `count_frame` asks at zero, without its windows)
            let shot = screen_again();
            !h.ov.count_shot_with(shot, None) && h.ov.count.as_ref().map(|c| c.phase) == Some(Phase::Cancel) && h.ov.shot.px[0] == 90
        });
        assert!(failed && !DELAYED.with(|d| d.get()));
        let t = TRIAL.with(|t| t.borrow_mut().take()).unwrap();
        assert_eq!((t.done.len(), t.copied.len(), files().len()), (0, 0, before));
        TRIAL.with(|t| *t.borrow_mut() = Some(Trial::default()));
        close(hwnd);
        TRIAL.with(|t| *t.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&dir);
        // (what is said, and when the overlay goes)
        assert_eq!(delayed_outcome(true, true), (true, None));
        assert!(!delayed_outcome(false, false).0 && delayed_outcome(false, false).1.is_some());
    }

    #[test]
    fn a_windows_corners_are_as_round_as_windows_draws_them() {
        // (Windows 11: 8 units, more pixels on a denser screen; 4 where the window asks for small)
        assert_eq!(corner_radius(22631, false, 0, 96), 8.0);
        assert_eq!(corner_radius(22000, false, 2, 144), 12.0);
        assert_eq!(corner_radius(26100, false, 0, 192), 16.0);
        assert_eq!(corner_radius(22631, false, 3, 96), 4.0);
        // (square: Windows 10, a window that fills its screen, one that asks for no rounding)
        assert_eq!(corner_radius(19045, false, 0, 96), 0.0);
        assert_eq!(corner_radius(22631, true, 0, 96), 0.0);
        assert_eq!(corner_radius(22631, false, 1, 96), 0.0);
    }
}
