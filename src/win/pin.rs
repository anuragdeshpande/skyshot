//! The windows of pinned screenshots (how one is drawn: ui/pin.rs). A pinned picture stays above
//! the other windows, where it was taken, and never takes the keyboard. Dragged, it moves; the
//! wheel makes it larger or smaller; a double click or the middle button closes it; its buttons
//! copy it, save it and close it.

use crate::glass::Layer;
use crate::output::{self, Image};
use crate::ui::pin::{self, Item, View, M};
use crate::{config, wide};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::Once;
use tiny_skia::Pixmap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_MOUSELEAVE: u32 = 0x02A3;
/// The timer that fades the pin between whole and `pin::REST`.
const FADE_TIMER: usize = 7;
/// The timer that draws the picture properly once a zoom has come to rest.
const SETTLE_TIMER: usize = 8;
/// The frames of the sign of what was just done (`sign`).
const SIGN_TIMER: usize = 9;
/// The frames of the buttons while they fade in or out, or a hover or press eases (`tools_frame`).
const TOOLS_TIMER: usize = 10;

struct Pin {
    hwnd: HWND,
    img: Image,
    pm: Pixmap,
    zoom: f32,
    /// Where the picture's top-left corner is on the screen.
    x: i32,
    y: i32,
    s: f32,
    layer: Option<Layer>,
    over: bool,
    hover: Option<Item>,
    /// The button the mouse went down on.
    press: Option<Item>,
    /// Being dragged: where the mouse holds the picture.
    drag: Option<(i32, i32)>,
    /// Being resized by this corner; the picture as it was when the drag began (x, y, width,
    /// height), from which the corner across is kept in place.
    /// and how far from that corner the pointer took hold of it.
    resize: Option<(pin::Corner, i32, i32, i32, i32, (i32, i32))>,
    /// There is another computer the picture can be pinned on (looked at when the pointer
    /// comes onto the picture): the button for it shows.
    send: bool,
    /// The computers this picture was sent to be pinned on (as `sync::pin_targets` names them).
    sent: Vec<String>,
    /// A freeform area: what lies outside its shape is see-through, on the screen and when it
    /// is copied, saved or sent (`ui::pin::prepare_clear`).
    clear: bool,
    /// How much of the pin shows now (1 under the pointer, `pin::REST` elsewhere).
    alpha: f32,
    /// A fade under way: from, to, and when it begins (a new pin's waits a moment).
    fade: Option<(f32, f32, std::time::Instant)>,
    /// The picture's size in `layer` as it was drawn last (a zoom stretches that drawing).
    drawn: (i32, i32),
    /// While a zoom goes on: the last drawing stretched, and where its window stands.
    quick: Option<(Layer, i32, i32)>,
    /// The sign of what was just done (ui/signal.rs: the picture pulses, a chip with the word
    /// on it), and since when; with the drawing under it, which each of its frames starts from.
    sign: Option<(&'static str, std::time::Instant)>,
    base: Option<Vec<u8>>,
    /// How lit the buttons are, eased (ui/pin.rs `Lit`), and the parts of the drawing under
    /// them as they were before the buttons were drawn (`pin::tools_rects`), for their frames.
    lit: pin::Lit<Item>,
    bare: Vec<([i32; 4], Vec<u8>)>,
}

enum Act {
    None,
    Copy,
    Save,
    Close,
    /// Pin the picture on another computer of the group too.
    Send,
    /// Print the picture.
    Print,
    /// Open the picture in the overlay, to be marked up.
    MarkUp,
}

thread_local! {
    static PINS: RefCell<Vec<Pin>> = const { RefCell::new(Vec::new()) };
}

impl Pin {
    fn size(&self) -> (i32, i32) {
        pin::size(self.img.w, self.img.h, self.zoom)
    }

    fn m(&self) -> i32 {
        (M * self.s).round() as i32
    }

    /// The pointer is on the picture now (asked of the system, not told by a message).
    fn pointer_on(&self) -> bool {
        let (pw, ph) = self.size();
        let mut at: POINT = unsafe { zeroed() };
        unsafe { GetCursorPos(&mut at) };
        at.x >= self.x && at.x < self.x + pw && at.y >= self.y && at.y < self.y + ph
    }

    /// The pointer is on the picture: it shows whole, and Windows is asked to say when the
    /// pointer leaves.
    fn pointer_came(&mut self) {
        if !self.over {
            self.send = !crate::sync::pin_targets().is_empty();
            self.over = true;
            self.fade_to(1.0, 0.0);
        }
        unsafe {
            let mut t: TRACKMOUSEEVENT = zeroed();
            t.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
            t.dwFlags = TME_LEAVE;
            t.hwndTrack = self.hwnd;
            TrackMouseEvent(&mut t);
        }
    }

    /// Draws the picture and puts it on the screen where it stands.
    fn show(&mut self) {
        let (pw, ph) = self.size();
        let m = self.m();
        let (lw, lh) = (pw + 2 * m, ph + 2 * m);
        if self.layer.as_ref().map(|l| (l.w, l.h)) != Some((lw, lh)) {
            self.layer = Layer::new(lw, lh);
        }
        let Some(layer) = self.layer.as_mut() else { return };
        let moving = self.lit.step(self.over, self.hover);
        let v = View { pm: &self.pm, zoom: self.zoom, over: self.over, hover: self.hover, send: self.send };
        pin::draw_bare(layer.bytes(), lw, lh, self.s, pw, ph, &v, self.clear);
        // (what lies under the buttons is kept: their frames start from it)
        self.bare = pin::tools_rects(lw, lh, self.s, pw, ph, self.send).into_iter().map(|r| (r, pin::part_of(layer.bytes(), lw, r))).collect();
        pin::draw_tools(layer.bytes(), lw, lh, self.s, pw, ph, &v, &self.lit);
        if moving {
            unsafe { SetTimer(self.hwnd, TOOLS_TIMER, 15, None) };
        }
        self.drawn = (pw, ph);
        self.quick = None;
        // (the sign over it: the drawing is kept, for its next frames to start from)
        self.base = None;
        if let Some((word, at)) = self.sign {
            self.base = Some(layer.bytes().to_vec());
            pin::draw_signal(layer.bytes(), lw, lh, self.s, pw, ph, word, crate::ui::anim::since(at).as_secs_f32());
        }
        self.present();
    }

    /// A frame of the buttons alone (they fade in or out, a hover or a press eases): only the
    /// parts of the drawing they lie in are drawn again, from what lay under them, and shown;
    /// the picture is not drawn again. (Under a sign its kept drawing is changed, which the
    /// sign's next frame shows.)
    fn tools_frame(&mut self) {
        let moving = self.lit.step(self.over, self.hover);
        if !moving {
            unsafe { KillTimer(self.hwnd, TOOLS_TIMER) };
        } else {
            unsafe { SetTimer(self.hwnd, TOOLS_TIMER, 15, None) };
        }
        // (while a zoom goes on, its stretched drawing shows: the proper one comes after it)
        if self.quick.is_some() {
            return;
        }
        let (pw, ph) = self.drawn;
        let s = self.s;
        let (m, a) = (self.m(), (self.alpha * 255.0).round() as u8);
        let Some((lw, lh)) = self.layer.as_ref().map(|l| (l.w, l.h)) else { return };
        // (nothing kept to start from, or the buttons are not where they were: drawn whole)
        let same = self.bare.iter().map(|(r, _)| *r).eq(pin::tools_rects(lw, lh, s, pw, ph, self.send));
        if self.bare.is_empty() || !same {
            return self.show();
        }
        let Some(layer) = self.layer.as_mut() else { return };
        let v = View { pm: &self.pm, zoom: self.zoom, over: self.over, hover: self.hover, send: self.send };
        let signed = self.base.is_some();
        let buf: &mut [u8] = match self.base.as_mut() {
            Some(b) if b.len() == layer.bytes().len() => b,
            _ => layer.bytes(),
        };
        for (r, part) in &self.bare {
            pin::put_part(buf, lw, *r, part);
        }
        pin::draw_tools(buf, lw, lh, s, pw, ph, &v, &self.lit);
        if signed {
            return;
        }
        // (only the rows of the buttons and the grip are handed to the screen)
        let (top, bottom) = self.bare.iter().fold((lh, 0), |(t, b), (r, _)| (t.min(r[1]), b.max(r[3])));
        layer.present_dirty(self.hwnd, self.x - m, self.y - m, a, [0, top, lw, bottom]);
    }

    /// Shows the sign of what was just done (`word`: "Copied") on the picture: its pulse (the
    /// word is in a chip by the pointer). Nothing with less motion: there is no pulse then.
    fn sign(&mut self, word: &'static str) {
        if crate::ui::anim::reduced() {
            return;
        }
        self.sign = Some((word, crate::ui::anim::now()));
        self.show();
        unsafe {
            SetTimer(self.hwnd, SIGN_TIMER, 15, None);
        }
    }

    /// A frame of the sign: the drawing under it, and the sign as it is now; once over, the
    /// drawing alone. (The picture itself is not drawn again: a large one would be slow.)
    fn sign_frame(&mut self) {
        let Some((word, at)) = self.sign else {
            unsafe { KillTimer(self.hwnd, SIGN_TIMER) };
            return;
        };
        let t = crate::ui::anim::since(at).as_secs_f32();
        // (over with its pulse: the chip that says the word has a window of its own)
        let over = t >= crate::ui::signal::PULSE_S;
        if over {
            self.sign = None;
            unsafe { KillTimer(self.hwnd, SIGN_TIMER) };
        }
        // (while a zoom goes on, its stretched drawing shows: the proper one comes after it)
        if self.quick.is_some() {
            return;
        }
        let (pw, ph) = self.drawn;
        let s = self.s;
        let (Some(layer), Some(base)) = (self.layer.as_mut(), self.base.as_ref()) else { return self.show() };
        if base.len() != layer.bytes().len() {
            return self.show();
        }
        let (lw, lh) = (layer.w, layer.h);
        layer.bytes().copy_from_slice(base);
        if over {
            self.base = None;
        } else {
            pin::draw_signal(layer.bytes(), lw, lh, s, pw, ph, word, t);
        }
        self.present();
    }

    /// Puts what was drawn last on the screen: the drawing, or while a zoom goes on, it stretched.
    fn present(&self) {
        let a = (self.alpha * 255.0).round() as u8;
        if let Some((q, qx, qy)) = &self.quick {
            q.present(self.hwnd, *qx, *qy, a);
        } else if let Some(layer) = self.layer.as_ref() {
            let m = self.m();
            layer.present(self.hwnd, self.x - m, self.y - m, a);
        }
    }

    /// A step of a zoom: the last drawing, all of it with its room around the picture,
    /// stretched to the new size (cheap), and the proper drawing a moment after the last step.
    fn zoom_quick(&mut self) {
        let (pw, ph) = self.size();
        let (dw, dh) = self.drawn;
        // (at a zoom's first step the drawing loses its buttons and grip, so that they are not
        // stretched with the picture; they come back with the proper drawing after it)
        if self.quick.is_none() && self.over && dw > 0 && dh > 0 {
            if let Some(layer) = self.layer.as_mut() {
                let v = View { pm: &self.pm, zoom: self.zoom, over: false, hover: None, send: self.send };
                let (lw, lh) = (layer.w, layer.h);
                pin::draw_with(layer.bytes(), lw, lh, self.s, dw, dh, &v, self.clear);
                // (they come back with the proper drawing, as they were: no fading in then)
                self.lit = pin::Lit::still(self.over, self.hover);
                self.bare.clear();
            }
        }
        let Some(layer) = self.layer.as_mut() else { return self.show() };
        if dw <= 0 || dh <= 0 {
            return self.show();
        }
        let (rx, ry) = (pw as f32 / dw as f32, ph as f32 / dh as f32);
        let m = (M * self.s).round();
        let (qw, qh) = (((layer.w as f32) * rx).round() as i32, ((layer.h as f32) * ry).round() as i32);
        let Some(mut q) = self.quick.take().map(|q| q.0).filter(|q| q.w == qw && q.h == qh).or_else(|| Layer::new(qw, qh)) else { return self.show() };
        let (lw, lh) = (layer.w, layer.h);
        pin::stretch(layer.bytes(), lw, lh, q.bytes(), qw, qh);
        let (qx, qy) = (self.x - (m * rx).round() as i32, self.y - (m * ry).round() as i32);
        self.quick = Some((q, qx, qy));
        self.present();
        unsafe {
            SetTimer(self.hwnd, SETTLE_TIMER, pin::SETTLE_MS, None);
        }
    }

    /// Fades the pin to `to` (1 whole, `pin::REST` a little see-through), after `wait` ms.
    fn fade_to(&mut self, to: f32, wait: f32) {
        if self.fade.map(|f| f.1) == Some(to) || (self.fade.is_none() && (self.alpha - to).abs() < 0.001) {
            return;
        }
        // (with less motion, at once when there is no wait: no frames for it)
        if crate::ui::anim::reduced() && wait <= 0.0 {
            self.fade = None;
            self.alpha = to;
            unsafe { KillTimer(self.hwnd, FADE_TIMER) };
            self.present();
            return;
        }
        let at = std::time::Instant::now() + std::time::Duration::from_millis(wait as u64);
        self.fade = Some((self.alpha, to, at));
        unsafe {
            SetTimer(self.hwnd, FADE_TIMER, 16, None);
        }
    }

    /// A step of the fade: only the window's whole alpha changes, the picture is not drawn again.
    fn fade_step(&mut self) {
        let Some((from, to, at)) = self.fade else {
            unsafe { KillTimer(self.hwnd, FADE_TIMER) };
            return;
        };
        let now = std::time::Instant::now();
        if now < at {
            return;
        }
        let ms = (now - at).as_secs_f32() * 1000.0;
        self.alpha = pin::faded(from, to, ms);
        // (with less motion it changes in one step, after its wait)
        if ms >= pin::FADE_MS || crate::ui::anim::reduced() {
            self.alpha = to;
            self.fade = None;
            unsafe { KillTimer(self.hwnd, FADE_TIMER) };
        }
        self.present();
    }

    /// The picture came onto a screen of another scale `s`: as large to the eye as it was (its
    /// size in pixels follows the scale, its own zoom stays on top of that), its buttons and
    /// shadow drawn at that scale. Dragged, the same point of it stays under the pointer (not
    /// while most of it would then stand on a screen of another scale: tried again as it moves
    /// on, and where it is let go: false); else it goes where Windows suggests (`sug`), or
    /// stays centred where it was.
    fn rescale(&mut self, s: f32, sug: Option<RECT>) -> bool {
        let (iw, ih) = (self.img.w, self.img.h);
        let zoom = rescaled_zoom(self.zoom, self.s, s, iw, ih);
        let ((ow, oh), (nw, nh)) = (self.size(), pin::size(iw, ih, zoom));
        let (om, m) = (self.m(), (M * s).round() as i32);
        let old = RECT { left: self.x - om, top: self.y - om, right: self.x + ow + om, bottom: self.y + oh + om };
        // (held by the pointer: from the picture's corner, the window's being the margin further)
        let hold = self.drag.map(|(dx, dy)| ((dx + om, dy + om), nw as f32 / ow.max(1) as f32));
        let Some(((wx, wy), hold)) = super::layer::rescale_place(old, sug, nw + 2 * m, nh + 2 * m, (s * 96.0).round() as u32, hold) else { return false };
        (self.s, self.zoom, self.x, self.y) = (s, zoom, wx + m, wy + m);
        if let Some((hx, hy)) = hold {
            self.drag = Some((hx - m, hy - m));
        }
        self.quick = None;
        self.show();
        true
    }

    /// The corner at a point of the window, when no button lies there.
    fn corner_at(&self, cx: i32, cy: i32) -> Option<pin::Corner> {
        if self.item_at(cx, cy).is_some() {
            return None;
        }
        let (pw, ph) = self.size();
        pin::corner_at((cx - self.m()) as f32, (cy - self.m()) as f32, pw, ph, self.s)
    }

    /// The button at a point of the window.
    fn item_at(&self, cx: i32, cy: i32) -> Option<Item> {
        let (pw, ph) = self.size();
        let (x, y) = ((cx - self.m()) as f32, (cy - self.m()) as f32);
        pin::items_with(pw, ph, self.s, self.send).into_iter().find(|(_, [bx, by, bw, bh])| x >= *bx && x < bx + bw && y >= *by && y < by + bh).map(|(it, _)| it)
    }
}

/// The zoom of a picture that goes from a screen of scale `from` to one of `to`: as large to
/// the eye there, within the zoom it can have.
fn rescaled_zoom(zoom: f32, from: f32, to: f32, w: u32, h: u32) -> f32 {
    (zoom * to / from).clamp(pin::least_zoom(w, h), pin::most_zoom(w, h))
}

/// How many pictures are pinned.
pub fn count() -> usize {
    PINS.with(|p| p.try_borrow().map(|p| p.len()).unwrap_or(0))
}

/// (main thread) Pins a picture with its top-left corner at (x, y) on the screen. False when
/// it could not be (too many are pinned already, or Windows made no window).
pub fn open(img: Image, x: i32, y: i32) -> bool {
    open_with(img, x, y, false)
}

/// The same; `clear` for a freeform area, whose outside stays see-through.
pub fn open_with(img: Image, x: i32, y: i32, clear: bool) -> bool {
    if count() >= pin::MAX {
        return false;
    }
    let Some(pm) = (if clear { pin::prepare_clear(&img) } else { pin::prepare(&img) }) else { return false };
    unsafe {
        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotPin");
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.style = CS_DBLCLKS;
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            RegisterClassW(&wc);
        });
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            std::ptr::null(),
            WS_POPUP,
            x,
            y,
            img.w as i32,
            img.h as i32,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        if hwnd.is_null() {
            return false;
        }
        let s = crate::scale_at(x + img.w as i32 / 2, y + img.h as i32 / 2);
        // A picture larger than the screen it opens on (a long page from a scrolling capture,
        // say) is pinned at a size that fits about 80 % of that screen, and on it: drawn 1:1 it
        // was a window of many thousands of pixels, slow to draw at every move.
        let (zoom, x, y) = {
            use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
            let mut mi: MONITORINFO = zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST), &mut mi);
            let wa = mi.rcWork;
            let (ww, wh) = ((wa.right - wa.left) as f32, (wa.bottom - wa.top) as f32);
            let fit = (0.8 * ww / img.w.max(1) as f32).min(0.8 * wh / img.h.max(1) as f32);
            if fit < 1.0 {
                let z = fit.max(pin::least_zoom(img.w, img.h));
                let (pw, ph) = pin::size(img.w, img.h, z);
                (z, x.min(wa.right - pw).max(wa.left), y.min(wa.bottom - ph).max(wa.top))
            } else {
                (1.0, x, y)
            }
        };
        let mut p = Pin { hwnd, img, pm, zoom, x, y, s, layer: None, over: false, hover: None, press: None, drag: None, resize: None, send: false, sent: Vec::new(), clear, alpha: 1.0, fade: None, drawn: (0, 0), quick: None, sign: None, base: None, lit: pin::Lit::still(false, None), bare: Vec::new() };
        p.show();
        if p.layer.is_none() {
            DestroyWindow(hwnd);
            return false;
        }
        // (pinned, it stays whole a moment; then, with the pointer elsewhere, it fades a little)
        let mut at: POINT = zeroed();
        GetCursorPos(&mut at);
        let (pw, ph) = p.size();
        if !(at.x >= x && at.x < x + pw && at.y >= y && at.y < y + ph) {
            p.fade_to(pin::REST, pin::REST_AFTER_MS);
        }
        PINS.with(|pins| pins.borrow_mut().push(p));
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    true
}

/// Does `f` with the pin of that window, when it is there and free.
fn with_pin(hwnd: HWND, f: impl FnOnce(&mut Pin)) {
    PINS.with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            if let Some(x) = p.iter_mut().find(|x| x.hwnd == hwnd) {
                f(x);
            }
        }
    });
}

/// The picture pinned last shows the sign of what was done (`word`: "Pinned"): it pulses, so
/// that the new one is told from the others. `by_pointer`: the word in a chip by the pointer
/// too (a pin made with a click: from the card, from the capture overlay); `click`: with the
/// quiet click (not where another sound was played for it already).
pub fn sign_newest(word: &'static str, by_pointer: bool, click: bool) {
    if click {
        crate::sound::play(crate::sound::Sound::TextCopied);
    }
    if !super::signal::may_show() {
        return;
    }
    PINS.with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            if let Some(x) = p.last_mut() {
                x.sign(word);
            }
        }
    });
    if by_pointer {
        chip_by_pointer(word);
    }
}

/// The chip of what was done, by the pointer (win/signal.rs `chip_at`).
fn chip_by_pointer(word: &str) {
    let mut at: POINT = unsafe { zeroed() };
    if unsafe { GetCursorPos(&mut at) } != 0 {
        super::signal::chip_at(word, at.x, at.y);
    }
}

/// (before the screen is taken) Every sign on a pinned picture goes at once: it is never in
/// a screenshot. True when there was one.
pub fn hush() -> bool {
    PINS.with(|p| {
        let Ok(mut p) = p.try_borrow_mut() else { return false };
        let mut any = false;
        for x in p.iter_mut().filter(|x| x.sign.is_some()) {
            x.sign = None;
            unsafe { KillTimer(x.hwnd, SIGN_TIMER) };
            x.show();
            any = true;
        }
        any
    })
}

/// For the measuring test (repeat.rs): every pin closed, as its × closes it.
#[cfg(feature = "measure")]
pub fn test_close_all() {
    for hwnd in PINS.with(|p| p.borrow().iter().map(|x| x.hwnd).collect::<Vec<_>>()) {
        close_by_user(hwnd);
    }
}

/// The pin goes at once (Mark up opened on it: it is hidden already).
fn close(hwnd: HWND) {
    let gone = PINS.with(|p| {
        let mut p = p.try_borrow_mut().ok()?;
        let i = p.iter().position(|x| x.hwnd == hwnd)?;
        Some(p.remove(i))
    });
    if gone.is_some() {
        unsafe {
            DestroyWindow(hwnd);
        }
    }
}

/// The user closed the pin (its ×, a double click, the middle button): it takes no clicks
/// from now on and fades from as it shows now to nothing in 110 ms (win/fade.rs `fade_out`:
/// never in a screenshot, taken away before one); at once with less motion (audit P08).
fn close_by_user(hwnd: HWND) {
    let gone = PINS.with(|p| {
        let mut p = p.try_borrow_mut().ok()?;
        let i = p.iter().position(|x| x.hwnd == hwnd)?;
        Some(p.remove(i))
    });
    let Some(mut p) = gone else { return };
    unsafe {
        for t in [FADE_TIMER, SETTLE_TIMER, SIGN_TIMER, TOOLS_TIMER] {
            KillTimer(hwnd, t);
        }
    }
    let a = (p.alpha * 255.0).round() as u8;
    let m = p.m();
    // (its last picture: the stretched one while a zoom goes on)
    match (p.quick.take(), p.layer.take()) {
        (Some((q, qx, qy)), _) => super::fade::fade_out(hwnd, q, qx, qy, a),
        (None, Some(layer)) => super::fade::fade_out(hwnd, layer, p.x - m, p.y - m, a),
        (None, None) => unsafe {
            DestroyWindow(hwnd);
        },
    }
}

fn perform(hwnd: HWND, act: Act) {
    let copy = || PINS.with(|p| p.try_borrow().ok()?.iter().find(|x| x.hwnd == hwnd).map(|x| Image { w: x.img.w, h: x.img.h, px: x.img.px.clone() }));
    let clear = PINS.with(|p| p.try_borrow().ok().and_then(|p| p.iter().find(|x| x.hwnd == hwnd).map(|x| x.clear))).unwrap_or(false);
    match act {
        Act::None => {}
        Act::Close => close_by_user(hwnd),
        Act::MarkUp => {
            // The overlay opens on the picture, as "Mark up" on the card and in the history
            // does, and the pin goes; or it stays, as it was, with one note why.
            if let Err(why) = mark_up(hwnd, super::overlay::can_open(), super::overlay::try_open_picture) {
                crate::notify("Skyshot", why.words());
            }
        }
        Act::Print => {
            // (the picture stays pinned; Skyshot's print window opens on it, a freeform area
            // on white)
            let Some(img) = copy() else { return };
            let img = if clear { output::on_white(&img) } else { img };
            if !super::print::open(img) {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The print window could not be opened.");
            }
        }
        Act::Send => {
            let Some(img) = copy() else { return };
            let targets = crate::sync::pin_targets();
            let sent = PINS.with(|p| p.try_borrow().ok().and_then(|p| p.iter().find(|x| x.hwnd == hwnd).map(|x| x.sent.clone()))).unwrap_or_default();
            match targets.len() {
                0 => crate::notify("No computer to pin on", "Another computer of your group has to be connected, with a Skyshot that knows this."),
                1 => send_to(hwnd, img, clear, targets[0].clone()),
                _ => {
                    // (more than one: a short list at the pointer, to pick the computer from;
                    // a tick stands beside each one the picture went to already)
                    // ("All computers" first: one click pins it on every one)
                    let names: Vec<String> = std::iter::once("All computers".to_string()).chain(targets.iter().map(|t| t.1.clone())).collect();
                    let all = targets.iter().all(|t| sent.contains(&t.0));
                    let marks: Vec<bool> = std::iter::once(all).chain(targets.iter().map(|t| sent.contains(&t.0))).collect();
                    super::pick::open("Pin on", &names, &marks, move |i| {
                        if i == 0 {
                            send_all(hwnd, img, clear, targets);
                        } else if let Some(t) = targets.get(i - 1) {
                            send_to(hwnd, img, clear, t.clone());
                        }
                    });
                }
            }
        }
        Act::Copy => {
            let Some(img) = copy() else { return };
            let copied = if clear { crate::overlay::copy_clear(&img) } else { crate::overlay::copy_out(img) };
            if copied {
                // (said on the picture itself: it pulses, "Copied" on it, and the quiet click)
                crate::sound::play(crate::sound::Sound::TextCopied);
                if super::signal::may_show() {
                    with_pin(hwnd, |p| p.sign("Copied"));
                    // (the word by the pointer, as everywhere)
                    chip_by_pointer("Copied");
                }
            } else {
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The picture could not be copied. It is still pinned: try again.");
            }
        }
        Act::Save => {
            let Some(img) = copy() else { return };
            let Some(path) = output::target(false, "Screenshot", "png", hwnd as isize) else { return };
            let ok = output::encode_cut(&img, "png", clear).map(|d| config::write_safely(&path, &d)).unwrap_or(false);
            if !ok {
                if std::fs::metadata(&path).map(|m| m.len() == 0).unwrap_or(false) {
                    let _ = std::fs::remove_file(&path);
                }
                crate::sound::play(crate::sound::Sound::Error);
                crate::notify("Skyshot", "The picture could not be saved. It is still pinned: try again, or copy it.");
                return;
            }
            config::count(config::Counted::Shot);
            crate::sound::play(crate::sound::Sound::Shutter);
            // (said as Copy says it: the picture pulses, "Saved" by the pointer; the note with
            // the file's place as well, when notes are on)
            if super::signal::may_show() {
                with_pin(hwnd, |p| p.sign("Saved"));
                chip_by_pointer("Saved");
            }
            if config::get().toasts {
                crate::notify("Screenshot saved", &path.to_string_lossy());
            }
        }
    }
}

/// Mark up from a pin: `open` opens the overlay on its picture (`overlay::try_open_picture`)
/// while the pin is hidden, out of the screen that is taken; once it is open the pin goes.
/// When it does not open (or cannot now: `can`, asked before anything is hidden), the pin is
/// back exactly as it was (its picture, place and size were never let go), and what is to be
/// said comes back (said once, by the caller).
fn mark_up(hwnd: HWND, can: bool, open: impl FnOnce(Image) -> Result<(), (super::overlay::Refused, Image)>) -> Result<(), super::overlay::Refused> {
    use super::overlay::Refused;
    if !can {
        return Err(Refused::Busy);
    }
    let img = PINS.with(|p| p.try_borrow().ok()?.iter().find(|x| x.hwnd == hwnd).map(|x| x.img.clone()));
    let Some(img) = img else { return Err(Refused::Empty) };
    // (off the screen before the screen is taken)
    unsafe {
        ShowWindow(hwnd, SW_HIDE);
        windows_sys::Win32::Graphics::Dwm::DwmFlush();
        windows_sys::Win32::Graphics::Dwm::DwmFlush();
    }
    match open(img) {
        Ok(()) => {
            close(hwnd);
            Ok(())
        }
        Err((why, _)) => {
            unsafe {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            Err(why)
        }
    }
}

/// Sends the picture to be pinned on every computer it can be pinned on, and says how it went.
fn send_all(hwnd: HWND, img: Image, clear: bool, targets: Vec<(String, String)>) {
    let Some(png) = output::encode_cut(&img, "png", clear) else { return };
    let went: Vec<String> = targets.iter().filter(|(id, _)| crate::sync::send_pin(id, png.clone())).map(|(id, _)| id.clone()).collect();
    PINS.with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            if let Some(x) = p.iter_mut().find(|x| x.hwnd == hwnd) {
                for id in &went {
                    if !x.sent.contains(id) {
                        x.sent.push(id.clone());
                    }
                }
            }
        }
    });
    match went.len() {
        0 => crate::notify("Skyshot", "The picture could not be sent. Are the other computers still connected?"),
        n if n == targets.len() => crate::notify(&format!("Pinned on {n} computers"), ""),
        n => crate::notify(&format!("Pinned on {n} of {} computers", targets.len()), "Not every computer could be reached."),
    }
}

/// Sends the picture to be pinned on that computer, and says how it went. (Sent there a
/// second time it is not pinned twice: that computer keeps the one it has, see `arrived`.)
fn send_to(hwnd: HWND, img: Image, clear: bool, (id, name): (String, String)) {
    let sent = output::encode_cut(&img, "png", clear).map(|png| crate::sync::send_pin(&id, png)).unwrap_or(false);
    if sent {
        // (remembered: the list shows a tick beside this computer from now on)
        PINS.with(|p| {
            if let Ok(mut p) = p.try_borrow_mut() {
                if let Some(x) = p.iter_mut().find(|x| x.hwnd == hwnd) {
                    if !x.sent.contains(&id) {
                        x.sent.push(id.clone());
                    }
                }
            }
        });
        crate::notify(&format!("Pinned on {name}"), "");
    } else {
        crate::notify("Skyshot", "The picture could not be sent. Is that computer still connected?");
    }
}

/// (main thread) A picture another computer of the group asked this one to pin: at its own
/// size in the middle of the screen the pointer is on, with a note that says where it is from.
pub fn arrived(png: &[u8], from: &str) {
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    // (a freeform area keeps its see-through outside here too)
    let Some((img, clear)) = output::decode_png_clear(png) else { return };
    unsafe {
        let mut at: POINT = zeroed();
        GetCursorPos(&mut at);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let x = ((wa.left + wa.right - img.w as i32) / 2).max(wa.left + 20);
        let y = ((wa.top + wa.bottom - img.h as i32) / 2).max(wa.top + 20);
        let name = if from.is_empty() { "another computer" } else { from };
        // (the very picture is pinned here already: it is not pinned a second time)
        let here = PINS.with(|p| p.try_borrow().map(|p| p.iter().any(|x| x.img.w == img.w && x.img.h == img.h && x.img.px == img.px)).unwrap_or(false));
        if here {
            crate::notify(&format!("Already pinned here, from {name}"), "");
            return;
        }
        if open_with(img, x, y, clear) {
            // (the new picture pulses, to be told from the others; the note says whence)
            sign_newest("Pinned", false, false);
            crate::notify(&format!("Pinned from {name}"), "");
        } else {
            crate::notify("Skyshot", &format!("A picture came from {name} to be pinned, but too many are pinned here already."));
        }
    }
}

fn point(lp: LPARAM) -> (i32, i32) {
    ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return 3; // MA_NOACTIVATE
    }
    let handled = PINS.with(|pins| {
        let mut pins = pins.try_borrow_mut().ok()?;
        let p = pins.iter_mut().find(|p| p.hwnd == hwnd)?;
        let (pw, ph) = p.size();
        match msg {
            // Onto a screen of another scale: as large to the eye there (`rescale`). (Being
            // resized, it keeps the size it is given.)
            super::layer::WM_DPICHANGED | super::layer::WM_DPI_LATER => {
                let s = super::layer::scale_of(hwnd, msg, wp);
                if p.resize.is_none() && !super::layer::same_scale(s, p.s) {
                    p.rescale(s, super::layer::suggested(msg, lp));
                }
                Some((0, Act::None))
            }
            WM_TIMER if wp == SETTLE_TIMER => {
                KillTimer(hwnd, SETTLE_TIMER);
                // (the zoom came to rest: where the pointer really is decides whether the pin
                // shows whole, not a leave that the window's change of size brought)
                if p.pointer_on() {
                    p.pointer_came();
                }
                if p.quick.is_some() || p.over {
                    p.show();
                }
                Some((0, Act::None))
            }
            WM_TIMER if wp == SIGN_TIMER => {
                p.sign_frame();
                Some((0, Act::None))
            }
            WM_TIMER if wp == FADE_TIMER => {
                p.fade_step();
                Some((0, Act::None))
            }
            WM_TIMER if wp == TOOLS_TIMER => {
                p.tools_frame();
                Some((0, Act::None))
            }
            WM_NCHITTEST => {
                // Only the picture itself takes the mouse: its shadow lets clicks through.
                let (sx, sy) = point(lp);
                let inside = sx >= p.x && sx < p.x + pw && sy >= p.y && sy < p.y + ph;
                Some((if inside { HTCLIENT as isize } else { HTTRANSPARENT as isize }, Act::None))
            }
            // Over a corner the pointer shows which way it resizes.
            WM_SETCURSOR if (lp & 0xffff) as u32 == HTCLIENT => {
                let mut at: POINT = zeroed();
                GetCursorPos(&mut at);
                let m = p.m();
                let corner = p.resize.map(|r| r.0).or_else(|| p.corner_at(at.x - (p.x - m), at.y - (p.y - m)));
                let id = match corner {
                    Some(pin::Corner::TopLeft | pin::Corner::BottomRight) => IDC_SIZENWSE,
                    Some(pin::Corner::TopRight | pin::Corner::BottomLeft) => IDC_SIZENESW,
                    None => IDC_ARROW,
                };
                SetCursor(LoadCursorW(null_mut(), id));
                Some((1, Act::None))
            }
            WM_MOUSEMOVE => {
                let (cx, cy) = point(lp);
                if let Some((corner, ox, oy, ow, oh, hold)) = p.resize {
                    // The box from the corner across to the pointer; the picture keeps its
                    // shape and that corner its place.
                    let mut at: POINT = zeroed();
                    GetCursorPos(&mut at);
                    let (ax, ay) = match corner {
                        pin::Corner::BottomRight => (ox, oy),
                        pin::Corner::BottomLeft => (ox + ow, oy),
                        pin::Corner::TopRight => (ox, oy + oh),
                        pin::Corner::TopLeft => (ox + ow, oy + oh),
                    };
                    // (the corner follows the pointer from where it was taken hold of: taken a
                    // little inside, the picture does not jump smaller at the first move)
                    let zoom = pin::zoom_for((at.x - hold.0 - ax).abs() as f32, (at.y - hold.1 - ay).abs() as f32, p.img.w, p.img.h);
                    // (the pointer has moved on since: that later move is the one drawn, so
                    // that the picture keeps up with the pointer and does not run behind it)
                    let mut later: MSG = zeroed();
                    let behind = PeekMessageW(&mut later, hwnd, WM_MOUSEMOVE, WM_MOUSEMOVE, PM_NOREMOVE) != 0;
                    if zoom != p.zoom && !behind {
                        p.zoom = zoom;
                        let (nw, nh) = p.size();
                        (p.x, p.y) = pin::anchored(corner, ox, oy, ow, oh, nw, nh);
                        p.show();
                    }
                    return Some((0, Act::None));
                }
                if let Some((dx, dy)) = p.drag {
                    let mut at: POINT = zeroed();
                    GetCursorPos(&mut at);
                    (p.x, p.y) = (at.x - dx, at.y - dy);
                    // (the picture is as it was: only its window moves, which costs nothing)
                    let m = p.m();
                    SetWindowPos(hwnd, null_mut(), p.x - m, p.y - m, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                    // (onto a screen of another scale)
                    let s = super::layer::window_scale(hwnd);
                    if !super::layer::same_scale(s, p.s) {
                        p.rescale(s, None);
                    }
                    return Some((0, Act::None));
                }
                if !p.over {
                    p.send = !crate::sync::pin_targets().is_empty();
                }
                let hover = p.item_at(cx, cy);
                if !p.over {
                    p.fade_to(1.0, 0.0);
                }
                if !p.over || hover != p.hover {
                    let came = !p.over;
                    p.over = true;
                    p.hover = hover;
                    let mut t: TRACKMOUSEEVENT = zeroed();
                    t.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
                    t.dwFlags = TME_LEAVE;
                    t.hwndTrack = hwnd;
                    TrackMouseEvent(&mut t);
                    // (onto the picture: drawn whole, its hairline lit; from button to button
                    // only the buttons are drawn again, as their hover eases)
                    if came {
                        p.show();
                    } else {
                        p.tools_frame();
                    }
                }
                Some((0, Act::None))
            }
            WM_MOUSELEAVE => {
                // (zooming changes the window's size under a pointer that has not moved, and
                // Windows may say it left: it did not, and the pin stays whole)
                if p.pointer_on() {
                    p.pointer_came();
                    return Some((0, Act::None));
                }
                if p.drag.is_none() && p.resize.is_none() {
                    p.over = false;
                    p.hover = None;
                    p.press = None;
                    p.lit.press.release();
                    p.show();
                    p.fade_to(pin::REST, 0.0);
                }
                Some((0, Act::None))
            }
            WM_LBUTTONDOWN => {
                let (cx, cy) = point(lp);
                p.press = p.item_at(cx, cy);
                // (a button held down shows it at once: firmer than its hover)
                if p.press.is_some() {
                    p.lit.press.down(p.press);
                    p.tools_frame();
                }
                if let Some(corner) = p.corner_at(cx, cy) {
                    // (a corner: the picture is resized from the corner across)
                    let mut at: POINT = zeroed();
                    GetCursorPos(&mut at);
                    let (gx, gy) = match corner {
                        pin::Corner::BottomRight => (p.x + pw, p.y + ph),
                        pin::Corner::BottomLeft => (p.x, p.y + ph),
                        pin::Corner::TopRight => (p.x + pw, p.y),
                        pin::Corner::TopLeft => (p.x, p.y),
                    };
                    p.resize = Some((corner, p.x, p.y, pw, ph, (at.x - gx, at.y - gy)));
                    SetCapture(hwnd);
                } else if p.press.is_none() {
                    let mut at: POINT = zeroed();
                    GetCursorPos(&mut at);
                    p.drag = Some((at.x - p.x, at.y - p.y));
                    SetCapture(hwnd);
                }
                Some((0, Act::None))
            }
            WM_LBUTTONUP => {
                let (cx, cy) = point(lp);
                let resized = p.resize.take().is_some();
                if resized || p.drag.take().is_some() {
                    ReleaseCapture();
                    // (it may have been dropped on a screen with another scaling: dragged there,
                    // it is as large to the eye as it was; resized there, as large as it was made)
                    let s = super::layer::window_scale(hwnd);
                    if resized || super::layer::same_scale(s, p.s) || !p.rescale(s, None) {
                        p.s = s;
                        p.show();
                    }
                    return Some((0, Act::None));
                }
                if p.lit.press.held().is_some() {
                    p.lit.press.release();
                    p.tools_frame();
                }
                let act = match p.press.take().filter(|it| p.item_at(cx, cy) == Some(*it)) {
                    Some(Item::Copy) => Act::Copy,
                    Some(Item::Save) => Act::Save,
                    Some(Item::Close) => Act::Close,
                    Some(Item::Send) => Act::Send,
                    Some(Item::Print) => Act::Print,
                    Some(Item::MarkUp) => Act::MarkUp,
                    None => Act::None,
                };
                Some((0, act))
            }
            WM_CAPTURECHANGED => {
                p.drag = None;
                p.resize = None;
                Some((0, Act::None))
            }
            WM_LBUTTONDBLCLK => {
                let (cx, cy) = point(lp);
                p.drag = None;
                p.resize = None;
                ReleaseCapture();
                // (on a button or a corner a second click is not a wish to close)
                Some((0, if p.item_at(cx, cy).is_none() && p.corner_at(cx, cy).is_none() { Act::Close } else { Act::None }))
            }
            WM_MBUTTONUP => Some((0, Act::Close)),
            WM_MOUSEWHEEL => {
                // Larger or smaller, about the point under the mouse. A touchpad (its pinch comes
                // as the wheel with Ctrl) sends parts of a notch: each zooms by its part. The steps that
                // are waiting already are taken together, and the picture is drawn again
                // properly only when the zoom has come to rest (`zoom_quick`).
                let mut delta = ((wp >> 16) & 0xffff) as i16 as i32;
                let mut later: MSG = zeroed();
                while PeekMessageW(&mut later, hwnd, WM_MOUSEWHEEL, WM_MOUSEWHEEL, PM_REMOVE) != 0 {
                    delta += ((later.wParam >> 16) & 0xffff) as i16 as i32;
                }
                let notches = delta as f32 / 120.0;
                let (sx, sy) = point(lp);
                // (the wheel turns over the picture: the pointer is on it, whatever was said)
                p.pointer_came();
                let zoom = pin::zoomed_by(p.zoom, notches, p.img.w, p.img.h);
                if zoom != p.zoom {
                    let (fx, fy) = ((sx - p.x) as f32 / pw as f32, (sy - p.y) as f32 / ph as f32);
                    p.zoom = zoom;
                    let (nw, nh) = p.size();
                    p.x = sx - (fx * nw as f32).round() as i32;
                    p.y = sy - (fy * nh as f32).round() as i32;
                    p.zoom_quick();
                }
                Some((0, Act::None))
            }
            _ => None,
        }
    });
    match handled {
        Some((res, act)) => {
            perform(hwnd, act);
            res
        }
        // (it came while the pictures were busy: taken when they are free)
        None if msg == super::layer::WM_DPICHANGED || msg == super::layer::WM_DPI_LATER => {
            super::layer::dpi_later(hwnd, msg, wp);
            0
        }
        None => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Renders a picture as it looks pinned, with the pointer on its copy button (for checking the
/// look; `SKYSHOT_PIN_HOVER=close`: on its close button, `=markup`: on its pen);
/// `SKYSHOT_SELFTEST_ZOOM` shows it larger or smaller.
pub fn selftest(picture: &str, out: &str) {
    let Some(img) = std::fs::read(picture).ok().and_then(|d| output::decode_png(&d)) else { return };
    let Some(pm) = pin::prepare(&img) else { return };
    let s = crate::selftest_scale();
    let zoom = std::env::var("SKYSHOT_SELFTEST_ZOOM").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
    let (pw, ph) = pin::size(img.w, img.h, zoom);
    let m = (M * s).round() as i32;
    let (lw, lh) = (pw + 2 * m, ph + 2 * m);
    let Some(mut layer) = Layer::new(lw, lh) else { return };
    pin::draw(layer.bytes(), lw, lh, s, pw, ph, &View { pm: &pm, zoom, over: true, hover: Some(match std::env::var("SKYSHOT_PIN_HOVER").as_deref() { Ok("close") => Item::Close, Ok("markup") => Item::MarkUp, _ => Item::Copy }), send: std::env::var("SKYSHOT_PIN_SEND").is_ok() });
    let behind: Vec<u8> = [0x3a, 0x34, 0x2e, 0xff].repeat((lw * lh) as usize);
    crate::selftest_save(out, &behind, layer.bytes(), lw, lh);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::overlay::Refused;

    fn pinned(hwnd: HWND) {
        let img = Image { w: 6, h: 4, px: [9u8, 8, 7, 255].repeat(24) };
        let pm = pin::prepare(&img).unwrap();
        PINS.with(|p| p.borrow_mut().push(Pin { hwnd, img, pm, zoom: 1.5, x: 30, y: 40, s: 1.0, layer: None, over: true, hover: Some(Item::MarkUp), press: None, drag: None, resize: None, send: false, sent: vec!["a".into()], clear: false, alpha: 1.0, fade: None, drawn: (0, 0), quick: None, sign: None, base: None, lit: pin::Lit::still(true, Some(Item::MarkUp)), bare: Vec::new() }));
    }

    /// What of a pin must be the same after a Mark up that did not open.
    fn state() -> Vec<(usize, Vec<u8>, f32, i32, i32, bool, Vec<String>)> {
        PINS.with(|p| p.borrow().iter().map(|x| (x.hwnd as usize, x.img.px.clone(), x.zoom, x.x, x.y, x.over, x.sent.clone())).collect())
    }

    #[test]
    fn mark_up_takes_the_pin_only_once_the_overlay_is_open() {
        // (windows that do not exist: nothing is shown, hidden or closed on the real screen)
        let (a, b) = (0x7fff_fff1usize as HWND, 0x7fff_fff3usize as HWND);
        pinned(a);
        pinned(b);
        let was = state();
        // a capture is in progress: nothing is tried, the pin stays
        assert_eq!(mark_up(a, false, |_| panic!("tried while busy")), Err(Refused::Busy));
        assert_eq!(state(), was);
        // it did not open: the pin is still there while it is tried, and after, as it was
        for why in [Refused::Screen, Refused::Window, Refused::Busy] {
            let got = mark_up(a, true, |img| {
                assert_eq!((img.w, img.h, img.px.len()), (6, 4, 96));
                assert_eq!(state(), was);
                Err((why, Image { w: 0, h: 0, px: Vec::new() }))
            });
            assert_eq!(got, Err(why));
            assert_eq!(state(), was);
        }
        // it opened on the pin's very picture: that pin goes, the other stays
        assert_eq!(mark_up(a, true, |img| {
            assert_eq!(img.px, [9u8, 8, 7, 255].repeat(24));
            Ok(())
        }), Ok(()));
        assert_eq!(state(), was[1..].to_vec());
        assert_eq!(count(), 1);
        // a pin that is gone already: nothing to open
        assert_eq!(mark_up(a, true, |_| panic!("no pin")), Err(Refused::Empty));
        // (what is said is one short line)
        assert!(Refused::Busy.words().len() < 60 && Refused::Screen.words().len() < 60);
        PINS.with(|p| p.borrow_mut().clear());
    }

    use crate::win::layer::{dpi_place, on_dpi, WM_DPICHANGED};

    /// A picture pinned at scale `s` with its corner at (x, y), its window hidden (never shown).
    fn hidden(img: Image, x: i32, y: i32, s: f32, zoom: f32) -> HWND {
        unsafe {
            let hinst = GetModuleHandleW(null_mut());
            let class = wide("SkyshotPin");
            let mut wc: WNDCLASSW = zeroed();
            wc.style = CS_DBLCLKS;
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.as_ptr(), std::ptr::null(), WS_POPUP, x, y, 10, 10, null_mut(), null_mut(), hinst, null_mut());
            assert!(!hwnd.is_null());
            let pm = pin::prepare(&img).expect("a picture");
            let mut p = Pin { hwnd, img, pm, zoom, x, y, s, layer: None, over: false, hover: None, press: None, drag: None, resize: None, send: false, sent: Vec::new(), clear: false, alpha: 1.0, fade: None, drawn: (0, 0), quick: None, sign: None, base: None, lit: pin::Lit::still(false, None), bare: Vec::new() };
            p.show();
            PINS.with(|pins| pins.borrow_mut().push(p));
            hwnd
        }
    }

    #[test]
    fn a_picture_keeps_its_size_to_the_eye_and_its_zoom_on_any_screen() {
        assert_eq!(rescaled_zoom(1.5, 1.0, 2.0, 200, 100), 3.0);
        assert_eq!(rescaled_zoom(3.0, 2.0, 1.0, 200, 100), 1.5);
        // (at 125 % and back the same, to within what is drawn)
        let z = rescaled_zoom(rescaled_zoom(1.0, 1.25, 1.5, 200, 100), 1.5, 1.25, 200, 100);
        assert!((z - 1.0).abs() < 0.001);
        // (never past the zoom a picture can have)
        assert_eq!(rescaled_zoom(3.0, 1.0, 2.0, 200, 100), pin::ZOOM_MAX);
    }

    /// Onto a screen of 200 %, a picture pinned at 100 % with a zoom of 1.5 is drawn twice as
    /// large in pixels (as large to the eye), its zoom there 3; its buttons and shadow at that
    /// scale, where Windows puts it. Back at 100 % it is as it was.
    #[test]
    fn a_pinned_picture_is_drawn_anew_on_a_screen_of_another_scale() {
        let img = Image { w: 200, h: 100, px: [40, 90, 160, 255].repeat(200 * 100) };
        let hwnd = hidden(img, 300, 200, 1.0, 1.5);
        let state = || PINS.with(|p| p.borrow().iter().find(|p| p.hwnd == hwnd).map(|p| (p.s, p.zoom, p.size(), p.layer.as_ref().map(|l| (l.w, l.h)), (p.x, p.y))).unwrap());
        let (_, _, (pw, ph), layer, _) = state();
        assert_eq!((pw, ph), (300, 150));
        let m1 = M.round() as i32;
        assert_eq!(layer, Some((pw + 2 * m1, ph + 2 * m1)));
        unsafe {
            let old = RECT { left: 300 - m1, top: 200 - m1, right: 300 + pw + m1, bottom: 200 + ph + m1 };
            let sug = RECT { left: 600, top: 400, right: 600 + 2 * (pw + 2 * m1), bottom: 400 + 2 * (ph + 2 * m1) };
            SendMessageW(hwnd, WM_DPICHANGED, 192 | (192 << 16), &sug as *const RECT as LPARAM);
            let (s, zoom, (nw, nh), layer, (x, y)) = state();
            let m2 = (M * 2.0).round() as i32;
            assert_eq!((s, zoom, nw, nh), (2.0, 3.0, 600, 300));
            assert_eq!(layer, Some((600 + 2 * m2, 300 + 2 * m2)));
            let (wx, wy) = dpi_place(Some(sug), old, 600 + 2 * m2, 300 + 2 * m2, |r| on_dpi(r, 192));
            assert_eq!((x, y), (wx + m2, wy + m2));
            // (what it shows is what that scale draws)
            PINS.with(|pins| {
                let mut pins = pins.borrow_mut();
                let p = pins.iter_mut().find(|p| p.hwnd == hwnd).unwrap();
                let l = p.layer.as_mut().unwrap();
                let (lw, lh) = (l.w, l.h);
                let mut want = vec![0u8; (lw * lh * 4) as usize];
                let v = View { pm: &p.pm, zoom: 3.0, over: false, hover: None, send: false };
                pin::draw_with(&mut want, lw, lh, 2.0, 600, 300, &v, false);
                assert!(want == l.bytes(), "the picture is not the one of the new scale");
            });
            // Back at 100 %: as it was.
            SendMessageW(hwnd, WM_DPICHANGED, 96 | (96 << 16), &old as *const RECT as LPARAM);
            let (s, zoom, size, layer, _) = state();
            assert_eq!((s, zoom, size, layer), (1.0, 1.5, (300, 150), Some((pw + 2 * m1, ph + 2 * m1))));
        }
        close(hwnd);
        assert_eq!(PINS.with(|p| p.borrow().len()), 0);
    }

    /// From button to button and with one held down, only the buttons' parts are drawn again,
    /// and what shows is the whole drawing with the buttons as they are at that moment; closed
    /// by the user the pin is gone from the list at once (its window fades: win/fade.rs, at once
    /// in tests). Hidden windows only: nothing shows on the real screen.
    #[test]
    fn the_buttons_ease_without_the_picture_drawn_again_and_a_closed_pin_goes() {
        crate::ui::anim::test_clock(Some(30_000_000));
        let img = Image { w: 240, h: 160, px: (0..240 * 160).flat_map(|i| [(i % 199) as u8, 60, (i % 13 * 15) as u8, 255]).collect() };
        let hwnd = hidden(img, 100, 100, 1.0, 1.0);
        let check = |what: &str| {
            PINS.with(|pins| {
                let mut pins = pins.borrow_mut();
                let p = pins.iter_mut().find(|p| p.hwnd == hwnd).unwrap();
                let (pw, ph) = p.drawn;
                let l = p.layer.as_mut().unwrap();
                let (lw, lh) = (l.w, l.h);
                let mut want = vec![0u8; (lw * lh * 4) as usize];
                let v = View { pm: &p.pm, zoom: p.zoom, over: p.over, hover: p.hover, send: p.send };
                pin::draw_lit(&mut want, lw, lh, p.s, pw, ph, &v, p.clear, &p.lit);
                assert!(want == l.bytes(), "{what}: not the whole drawing with the buttons as they are");
            });
        };
        let with = |f: &mut dyn FnMut(&mut Pin)| PINS.with(|pins| f(pins.borrow_mut().iter_mut().find(|p| p.hwnd == hwnd).unwrap()));
        // the pointer comes onto Copy: drawn whole, the buttons on their way in
        with(&mut |p| {
            p.over = true;
            p.hover = Some(Item::Copy);
            p.show();
        });
        check("came");
        crate::ui::anim::test_clock(Some(30_040_000));
        with(&mut |p| p.tools_frame());
        check("on its way in");
        // to Save, then held down there
        with(&mut |p| {
            p.hover = Some(Item::Save);
            p.tools_frame();
        });
        check("to the next button");
        crate::ui::anim::test_clock(Some(30_080_000));
        with(&mut |p| {
            p.lit.press.down(Some(Item::Save));
            p.tools_frame();
        });
        check("held down");
        assert!(with_lit(hwnd) >= 1.5);
        with(&mut |p| {
            p.lit.press.release();
            p.tools_frame();
        });
        check("let go");
        crate::ui::anim::test_clock(None);
        // closed by its ×: gone from the list at once
        close_by_user(hwnd);
        assert_eq!(PINS.with(|p| p.borrow().len()), 0);
        assert_eq!(unsafe { IsWindow(hwnd) }, 0, "its window is gone (at once in a test)");
    }

    fn with_lit(hwnd: HWND) -> f32 {
        PINS.with(|pins| pins.borrow().iter().find(|p| p.hwnd == hwnd).map(|p| p.lit.of(Item::Save)).unwrap_or(0.0))
    }
}
