//! Skyshot's print window (how it is drawn and driven: ui/print.rs). One at a time, in the
//! middle of the screen the mouse is on. The printers are asked on threads of their own (a
//! network printer can take a moment), and every answer says which asking it belongs to; the
//! picture is sent to the printer on a thread too, and the window stays live meanwhile.

use super::printers::{self, Setup, Told};
use crate::glass::{self, Layer};
use crate::output::Image;
use crate::ui::print::{self as ui, Act, Item, State, View, H, M, W};
use crate::{capture, wide};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Once;
use tiny_skia::Pixmap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The printers were found: lparam is their boxed names.
const WM_PRINTERS: u32 = WM_APP + 51;
/// A printer said what it prints on: wparam is the asking's number, lparam a boxed answer.
const WM_PAPER: u32 = WM_APP + 52;
/// The picture went to the printer (wparam 1) or did not (0).
const WM_PRINTED: u32 = WM_APP + 53;
const WM_MOUSELEAVE: u32 = 0x02A3;

/// Numbers the askings, across every window opened: a late answer is not taken for a new one.
static SEQ: AtomicU64 = AtomicU64::new(1);

struct Print {
    hwnd: HWND,
    layer: Layer,
    bd: Option<Pixmap>,
    s: f32,
    pos: (i32, i32),
    view: View,
    img: Image,
    /// The picture for the preview, in colour and in greys.
    pic: Option<(Pixmap, Pixmap)>,
    /// The chosen printer's settings, once it has answered.
    setup: Option<Setup>,
    /// The asking whose answer is waited for.
    asked: u64,
    moving: Option<(i32, i32)>,
    tracking: bool,
    ticking: bool,
}

thread_local! {
    static PRINT: RefCell<Option<Print>> = const { RefCell::new(None) };
}

impl Print {
    fn render(&mut self) {
        let (lw, lh) = (self.layer.w, self.layer.h);
        let pic = self.pic.as_ref().map(|(c, g)| if self.view.in_color() { c } else { g });
        ui::draw(self.layer.bytes(), lw, lh, self.s, &self.view, self.bd.as_ref(), pic);
        // (while it arrives it fades in and rises a little)
        let t = self.view.arrived();
        let rise = ((1.0 - t) * crate::ui::anim::RISE * self.s).round() as i32;
        self.layer.present(self.hwnd, self.pos.0, self.pos.1 + rise, (t * 255.0).round() as u8);
        // (frames for as long as something glides, and none after)
        unsafe {
            if self.view.animating() && !self.ticking {
                SetTimer(self.hwnd, 1, 16, None);
                self.ticking = true;
            } else if !self.view.animating() && self.ticking {
                KillTimer(self.hwnd, 1);
                self.ticking = false;
            }
        }
    }

    /// The window's size in pixels at a scale.
    fn size_at(s: f32) -> (i32, i32) {
        (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32)
    }

    /// The window came onto a screen of another scale `s` (WM_DPICHANGED, or found so while it
    /// is moved): laid out, drawn and put there at that scale, as large to the eye as before,
    /// its glass taken again where it now stands and its picture made anew. Moved by its title,
    /// the same point of it stays under the pointer (not while most of it would then stand on
    /// a screen of another scale: tried again as it moves on, and where it is let go); else it
    /// goes where Windows suggests (`sug`), or stays centred where it was.
    fn rescale(&mut self, s: f32, sug: Option<RECT>) {
        let (w, h) = Print::size_at(s);
        let old = RECT { left: self.pos.0, top: self.pos.1, right: self.pos.0 + self.layer.w, bottom: self.pos.1 + self.layer.h };
        let hold = self.moving.map(|d| (d, s / self.s));
        let Some((pos, hold)) = super::layer::rescale_place(old, sug, w, h, (s * 96.0).round() as u32, hold) else { return };
        let Some(layer) = Layer::new(w, h) else { return };
        let (pw, ph, m) = ((W * s).round() as i32, (H * s).round() as i32, (M * s).round() as i32);
        (self.s, self.layer, self.pos) = (s, layer, pos);
        self.moving = hold.or(self.moving);
        self.bd = super::layer::glass_behind(self.hwnd, pos.0 + m, pos.1 + m, pw, ph).or(self.bd.take());
        if let Some(c) = ui::preview(&self.img, s) {
            let g = ui::gray(&c);
            self.pic = Some((c, g));
        }
        self.render();
    }

    /// Windows gives the window another scale now (it was moved there): `rescale`.
    fn rescale_now(&mut self) {
        let s = super::layer::window_scale(self.hwnd);
        if !super::layer::same_scale(s, self.s) {
            self.rescale(s, None);
        }
    }

    fn units(&self, mx: i32, my: i32) -> (f32, f32) {
        (mx as f32 / self.s - M, my as f32 / self.s - M)
    }

    /// Asks the chosen printer what it prints on (with `setup` when its own window just
    /// changed its settings).
    fn ask(&mut self, setup: Option<Setup>) {
        let Some(name) = self.view.printer().map(|s| s.to_string()) else { return };
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        self.asked = seq;
        self.setup = None;
        let to = self.hwnd as isize;
        std::thread::spawn(move || unsafe {
            let told = printers::ask(&name, setup);
            let b = Box::into_raw(Box::new(told));
            if PostMessageW(to as HWND, WM_PAPER, seq as usize, b as LPARAM) == 0 {
                drop(Box::from_raw(b));
            }
        });
    }
}

pub fn is_open() -> bool {
    PRINT.with(|t| t.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

pub fn close() {
    if let Some(t) = PRINT.with(|t| t.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        unsafe {
            KillTimer(t.hwnd, 1);
        }
        // (it fades out over 110 ms, taking no clicks: win/fade.rs)
        let a = (t.view.arrived() * 255.0).round() as u8;
        super::fade::fade_out(t.hwnd, t.layer, t.pos.0, t.pos.1, a);
    }
}

/// Opens the window for a picture. False when Windows made no window.
pub fn open(img: Image) -> bool {
    close();
    super::pick::close();
    unsafe {
        let mut at: POINT = zeroed();
        GetCursorPos(&mut at);
        let s = crate::scale_at(at.x, at.y);
        let mut view = View::new((img.w, img.h));
        view.animate = !crate::ui::anim::reduced();
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let (pw, ph, m) = ((W * s).round() as i32, (H * s).round() as i32, (M * s).round() as i32);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let (px, py) = ((wa.left + wa.right - pw) / 2, ((wa.top + wa.bottom - ph) / 2).max(wa.top));
        let (x, y) = (px - m, py - m);
        let bd = capture::capture_rect(px, py, pw, ph, false).and_then(|shot| glass::backdrop(&shot.px, shot.w as usize, shot.h as usize, 0, 0, pw, ph));
        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotPrint");
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            RegisterClassW(&wc);
        });
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_APPWINDOW, class.as_ptr(), wide("Print").as_ptr(), WS_POPUP, x, y, ww, wh, null_mut(), null_mut(), hinst, null_mut());
        if hwnd.is_null() {
            return false;
        }
        let Some(layer) = Layer::new(ww, wh) else {
            DestroyWindow(hwnd);
            return false;
        };
        let pic = ui::preview(&img, s).map(|c| {
            let g = ui::gray(&c);
            (c, g)
        });
        let mut p = Print { hwnd, layer, bd, s, pos: (x, y), view, img, pic, setup: None, asked: 0, moving: None, tracking: false, ticking: false };
        p.render();
        PRINT.with(|c| *c.borrow_mut() = Some(p));
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        // The printers are looked for on a thread of their own.
        let to = hwnd as isize;
        std::thread::spawn(move || {
            let b = Box::into_raw(Box::new(printers::list()));
            if PostMessageW(to as HWND, WM_PRINTERS, 0, b as LPARAM) == 0 {
                drop(Box::from_raw(b));
            }
        });
        true
    }
}

/// What a click or a key asks of the system; done after the window's state is let go.
fn perform(hwnd: HWND, act: Act) {
    match act {
        Act::Close => close(),
        Act::PickPrinter => {
            let Some((names, chosen)) = PRINT.with(|c| c.borrow().as_ref().and_then(|p| p.view.printers.clone().map(|l| (l, p.view.chosen)))) else { return };
            let marks: Vec<bool> = (0..names.len()).map(|i| i == chosen).collect();
            super::pick::open("Printer", &names, &marks, move |i| {
                PRINT.with(|c| {
                    let mut g = c.borrow_mut();
                    let Some(p) = g.as_mut().filter(|p| p.hwnd == hwnd) else { return };
                    if i != p.view.chosen {
                        p.view.choose(i);
                        p.ask(None);
                        p.render();
                    }
                    unsafe {
                        SetForegroundWindow(hwnd);
                    }
                });
            });
        }
        Act::Settings => {
            // The driver's own window, on the settings in use; it blocks until it closes.
            let Some(setup) = PRINT.with(|c| c.borrow().as_ref().and_then(|p| p.setup.clone())) else { return };
            let Some(changed) = setup.edit(hwnd as isize) else { return };
            PRINT.with(|c| {
                if let Some(p) = c.borrow_mut().as_mut().filter(|p| p.hwnd == hwnd) {
                    p.view.papers = None;
                    p.ask(Some(changed));
                    p.render();
                }
            });
        }
        Act::Print => {
            let job = PRINT.with(|c| {
                let mut g = c.borrow_mut();
                let p = g.as_mut().filter(|p| p.hwnd == hwnd)?;
                let (setup, pl) = (p.setup.clone()?, p.view.placed()?);
                p.view.state = State::Printing;
                p.view.hover = None;
                p.render();
                // (the part of the picture that is printed, cut out here)
                let (sx, sy, sw, sh) = (pl.src.0 as usize, pl.src.1 as usize, pl.src.2 as usize, pl.src.3 as usize);
                let w = p.img.w as usize;
                let mut px = Vec::with_capacity(sw * sh * 4);
                for y in sy..sy + sh {
                    px.extend_from_slice(&p.img.px[(y * w + sx) * 4..(y * w + sx + sw) * 4]);
                }
                Some((setup, p.view.is_landscape(), p.view.in_color(), p.view.copies, Image { w: sw as u32, h: sh as u32, px }, pl.dst))
            });
            let Some((setup, landscape, color, copies, part, dst)) = job else { return };
            let to = hwnd as isize;
            std::thread::spawn(move || unsafe {
                let ok = printers::print(&setup, landscape, color, copies, &part, dst, "Skyshot screenshot");
                PostMessageW(to as HWND, WM_PRINTED, ok as usize, 0);
            });
        }
    }
}

fn point(lp: LPARAM) -> (i32, i32) {
    ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // Onto a screen of another scale: drawn anew at it (`rescale`).
        super::layer::WM_DPICHANGED | super::layer::WM_DPI_LATER => {
            let (s, sug) = (super::layer::scale_of(hwnd, msg, wp), super::layer::suggested(msg, lp));
            let busy = PRINT.with(|c| match c.try_borrow_mut() {
                Ok(mut g) => {
                    if let Some(p) = g.as_mut().filter(|p| p.hwnd == hwnd && !super::layer::same_scale(s, p.s)) {
                        p.rescale(s, sug);
                    }
                    false
                }
                Err(_) => true,
            });
            if busy {
                super::layer::dpi_later(hwnd, msg, wp);
            }
            return 0;
        }
        WM_PRINTERS => {
            let names = *Box::from_raw(lp as *mut Vec<String>);
            PRINT.with(|c| {
                if let Some(p) = c.borrow_mut().as_mut().filter(|p| p.hwnd == hwnd) {
                    p.view.set_printers(names);
                    p.ask(None);
                    p.render();
                }
            });
            return 0;
        }
        WM_PAPER => {
            let told = *Box::from_raw(lp as *mut Option<Told>);
            PRINT.with(|c| {
                if let Some(p) = c.borrow_mut().as_mut().filter(|p| p.hwnd == hwnd && p.asked == wp as u64) {
                    if let Some(t) = told {
                        p.view.set_paper(t.papers, &t.form, t.color);
                        p.setup = Some(t.setup);
                    }
                    p.render();
                }
            });
            return 0;
        }
        WM_PRINTED => {
            let name = PRINT.with(|c| {
                let mut g = c.borrow_mut();
                let p = g.as_mut().filter(|p| p.hwnd == hwnd)?;
                if wp == 1 {
                    return p.view.printer().map(|s| s.to_string());
                }
                p.view.state = State::Failed;
                p.render();
                None
            });
            if let Some(name) = name {
                close();
                crate::notify("Sent to the printer", &name);
            }
            return 0;
        }
        WM_TIMER => {
            PRINT.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(p) = g.as_mut().filter(|p| p.hwnd == hwnd) {
                        p.render();
                    }
                }
            });
            return 0;
        }
        WM_MOUSEMOVE => {
            let (mx, my) = point(lp);
            PRINT.with(|c| {
                let mut g = c.borrow_mut();
                let Some(p) = g.as_mut().filter(|p| p.hwnd == hwnd) else { return };
                if !p.tracking {
                    let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                    TrackMouseEvent(&mut tme);
                    p.tracking = true;
                }
                if let Some((dx, dy)) = p.moving {
                    let mut at: POINT = zeroed();
                    GetCursorPos(&mut at);
                    p.pos = (at.x - dx, at.y - dy);
                    p.layer.present(hwnd, p.pos.0, p.pos.1, 255);
                    p.rescale_now();
                    return;
                }
                let (x, y) = p.units(mx, my);
                let h = p.view.item_at(x, y);
                if h != p.view.hover {
                    p.view.hover = h;
                    p.render();
                }
            });
            return 0;
        }
        WM_MOUSELEAVE => {
            PRINT.with(|c| {
                if let Some(p) = c.borrow_mut().as_mut().filter(|p| p.hwnd == hwnd) {
                    p.tracking = false;
                    // (a press the pointer took away is given up)
                    let held = p.view.lit.down_any();
                    p.view.lit.release();
                    if p.view.hover.take().is_some() || held {
                        p.render();
                    }
                }
            });
            return 0;
        }
        WM_LBUTTONDOWN => {
            let (mx, my) = point(lp);
            PRINT.with(|c| {
                let mut g = c.borrow_mut();
                let Some(p) = g.as_mut().filter(|p| p.hwnd == hwnd) else { return };
                let (x, y) = p.units(mx, my);
                if p.view.on_title(x, y) {
                    let mut at: POINT = zeroed();
                    GetCursorPos(&mut at);
                    p.moving = Some((at.x - p.pos.0, at.y - p.pos.1));
                    SetCapture(hwnd);
                } else if let Some(i) = p.view.item_at(x, y).filter(|i| p.view.enabled(*i)) {
                    // (held down: its tile is firmer at once, until it is let go)
                    p.view.lit.press(Some(i));
                    p.render();
                }
            });
            return 0;
        }
        WM_LBUTTONUP => {
            let (mx, my) = point(lp);
            let act = PRINT.with(|c| {
                let mut g = c.borrow_mut();
                let p = g.as_mut().filter(|p| p.hwnd == hwnd)?;
                if p.moving.take().is_some() {
                    ReleaseCapture();
                    // (let go on a screen of another scale)
                    p.rescale_now();
                    return None;
                }
                let (x, y) = p.units(mx, my);
                p.view.lit.release();
                let Some(item) = p.view.item_at(x, y) else {
                    p.render();
                    return None;
                };
                let act = p.view.click(item);
                p.render();
                act
            });
            if let Some(a) = act {
                perform(hwnd, a);
            }
            return 0;
        }
        WM_CAPTURECHANGED => {
            PRINT.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(p) = g.as_mut().filter(|p| p.hwnd == hwnd) {
                        p.moving = None;
                    }
                }
            });
            return 0;
        }
        WM_KEYDOWN => {
            let act = PRINT.with(|c| {
                let mut g = c.borrow_mut();
                let p = g.as_mut().filter(|p| p.hwnd == hwnd)?;
                let item = match wp as u16 {
                    VK_ESCAPE => Item::Cancel,
                    VK_RETURN => Item::Print,
                    VK_UP | VK_ADD | VK_OEM_PLUS => Item::More,
                    VK_DOWN | VK_SUBTRACT | VK_OEM_MINUS => Item::Fewer,
                    _ => return None,
                };
                let act = p.view.click(item);
                p.render();
                act
            });
            if let Some(a) = act {
                perform(hwnd, a);
            }
            return 0;
        }
        WM_CLOSE => {
            let busy = PRINT.with(|c| c.borrow().as_ref().map(|p| p.view.state == State::Printing).unwrap_or(false));
            if !busy {
                close();
            }
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// Renders the window for a picture to a PNG without showing it (`skyshot --selftest-print
/// picture.png out.png`), as it stands once a printer has answered. `SKYSHOT_PRINT_SIZE` (fit,
/// fill, actual), `SKYSHOT_PRINT_TURN` (auto, portrait, landscape), `SKYSHOT_PRINT_BW=1` and
/// `SKYSHOT_PRINT_STATE` (loading, none, printing, failed) set what it shows.
pub fn selftest(picture: &str, out: &str) {
    let Some(img) = std::fs::read(picture).ok().and_then(|d| crate::output::decode_png(&d)) else { return };
    let s = crate::selftest_scale();
    let mut v = View::new((img.w, img.h));
    let env = |k: &str| std::env::var(k).ok();
    let state = env("SKYSHOT_PRINT_STATE");
    if state.as_deref() != Some("loading") {
        v.set_printers(if state.as_deref() == Some("none") { Vec::new() } else { vec!["Office printer".to_string(), "Print to PDF".to_string()] });
        if state.as_deref() != Some("none") {
            let upright = ui::Paper { size: (4961, 7016), printable: (118, 118, 4725, 6780), dpi: (600, 600) };
            let turned = ui::Paper { size: (7016, 4961), printable: (118, 118, 6780, 4725), dpi: (600, 600) };
            v.set_paper([upright, turned], "A4", true);
        }
    }
    match env("SKYSHOT_PRINT_SIZE").as_deref() {
        Some("fill") => drop(v.click(Item::Size(ui::Size::Fill))),
        Some("actual") => drop(v.click(Item::Size(ui::Size::Actual))),
        _ => {}
    }
    match env("SKYSHOT_PRINT_TURN").as_deref() {
        Some("portrait") => drop(v.click(Item::Turn(ui::Turn::Portrait))),
        Some("landscape") => drop(v.click(Item::Turn(ui::Turn::Landscape))),
        _ => {}
    }
    if env("SKYSHOT_PRINT_BW").is_some() {
        v.click(Item::Color(false));
    }
    match state.as_deref() {
        Some("printing") => v.state = State::Printing,
        Some("failed") => v.state = State::Failed,
        _ => {}
    }
    let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
    let Some(mut layer) = Layer::new(lw, lh) else { return };
    let pic = ui::preview(&img, s).map(|c| if v.in_color() { c } else { ui::gray(&c) });
    ui::draw(layer.bytes(), lw, lh, s, &v, None, pic.as_ref());
    let behind: Vec<u8> = match crate::draw::theme() {
        1 => [0xe6, 0xe9, 0xec, 0xff],
        2 => [0x00, 0x00, 0x00, 0xff],
        _ => [0x3a, 0x34, 0x2e, 0xff],
    }
    .repeat((lw * lh) as usize);
    crate::selftest_save(out, &behind, layer.bytes(), lw, lh);
}

/// For the tests (`skyshot --selftest-print-file picture.png out.pdf`): the picture printed
/// to "Microsoft Print to PDF" into that file, placed as the window would place it (fit to
/// the page, the sheet turned with the picture), with no window at all. Exits 0 when it went.
pub fn selftest_file(picture: &str, out: &str) -> bool {
    let Some(img) = std::fs::read(picture).ok().and_then(|d| crate::output::decode_png(&d)) else { return false };
    let name = "Microsoft Print to PDF";
    if !printers::list().iter().any(|p| p == name) {
        return false;
    }
    let Some(told) = printers::ask(name, None) else { return false };
    let mut v = View::new((img.w, img.h));
    v.set_printers(vec![name.to_string()]);
    v.set_paper(told.papers, &told.form, told.color);
    if std::env::var("SKYSHOT_PRINT_SIZE").ok().as_deref() == Some("fill") {
        v.click(Item::Size(ui::Size::Fill));
    }
    let Some(pl) = v.placed() else { return false };
    let (sx, sy, sw, sh) = (pl.src.0 as usize, pl.src.1 as usize, pl.src.2 as usize, pl.src.3 as usize);
    let w = img.w as usize;
    let mut px = Vec::with_capacity(sw * sh * 4);
    for y in sy..sy + sh {
        px.extend_from_slice(&img.px[(y * w + sx) * 4..(y * w + sx + sw) * 4]);
    }
    let part = Image { w: sw as u32, h: sh as u32, px };
    printers::print_to(&told.setup, v.is_landscape(), v.in_color(), 1, &part, pl.dst, "Skyshot test", Some(std::path::Path::new(out)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_print_window_is_as_large_to_the_eye_at_any_scale() {
        let (w1, h1) = Print::size_at(1.0);
        for s in [1.25f32, 1.5, 2.0, 3.0] {
            let (w, h) = Print::size_at(s);
            assert!((w as f32 - w1 as f32 * s).abs() <= 1.0 && (h as f32 - h1 as f32 * s).abs() <= 1.0, "{s}");
        }
    }
}
