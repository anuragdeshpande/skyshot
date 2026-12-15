//! The window that trims a recording (how it is drawn and driven: ui/trim.rs). One at a time,
//! in the middle of the screen the mouse is on. The film's pictures are read on a thread of
//! their own (the latest one asked for is the one that counts), and so is the writing of the
//! trimmed film; the window stays live meanwhile.

use crate::glass::{self, Layer};
use crate::output::Image;
use crate::trim::{self, Clip};
use crate::ui::trim::{self as ui, Item, State, View, M, W};
use crate::{capture, wide};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::mpsc::{channel, Sender};
use std::sync::Once;
use tiny_skia::Pixmap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// A picture of the film has been read: lparam is a boxed (moment, picture).
const WM_FRAME: u32 = WM_APP + 41;
/// The trimmed film has been written (wparam 1) or could not be (0): lparam is its boxed path.
const WM_SAVED: u32 = WM_APP + 42;
/// The film has played to its end (or was stopped).
const WM_PLAYED: u32 = WM_APP + 43;
const WM_MOUSELEAVE: u32 = 0x02A3;

struct Trim {
    hwnd: HWND,
    layer: Layer,
    bd: Option<Pixmap>,
    s: f32,
    pos: (i32, i32),
    view: View,
    path: PathBuf,
    /// The film's picture at the moment `shown`, as the window shows it.
    pic: Option<Pixmap>,
    shown: Option<u64>,
    /// To the thread that reads the pictures: the moment wanted.
    want: Sender<u64>,
    /// The window is being moved by its title: where the pointer holds it.
    moving: Option<(i32, i32)>,
    tracking: bool,
    /// While the film plays: what stops it.
    stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Its arrival: it fades in and rises a little, as on the Mac (win/fade.rs).
    fade: super::fade::Fade,
}

/// The timer of the buttons' light (`View::animating`).
const T_LIT: usize = 2;

thread_local! {
    static TRIM: RefCell<Option<Trim>> = const { RefCell::new(None) };
}

impl Trim {
    fn render(&mut self) {
        let (lw, lh) = (self.layer.w, self.layer.h);
        ui::draw(self.layer.bytes(), lw, lh, self.s, &self.view, self.bd.as_ref(), self.pic.as_ref());
        let (a, dy) = self.fade.step(self.hwnd, self.s);
        self.layer.present(self.hwnd, self.pos.0, self.pos.1 + dy, a);
        // (frames while a button's light fades or eases back from a press)
        unsafe {
            if self.view.animating() {
                SetTimer(self.hwnd, T_LIT, 15, None);
            } else {
                KillTimer(self.hwnd, T_LIT);
            }
        }
    }

    /// The window's size in pixels at a scale.
    fn size_at(&self, s: f32) -> (i32, i32) {
        (((W + 2.0 * M) * s).round() as i32, ((self.view.height() + 2.0 * M) * s).round() as i32)
    }

    /// The window came onto a screen of another scale `s` (WM_DPICHANGED, or found so while it
    /// is moved): laid out, drawn and put there at that scale, as large to the eye as before,
    /// its glass taken again where it now stands and its picture made anew. Moved by its title,
    /// the same point of it stays under the pointer (not while most of it would then stand on
    /// a screen of another scale: tried again as it moves on, and where it is let go); else it
    /// goes where Windows suggests (`sug`), or stays centred where it was.
    fn rescale(&mut self, s: f32, sug: Option<RECT>) {
        let (w, h) = self.size_at(s);
        let old = RECT { left: self.pos.0, top: self.pos.1, right: self.pos.0 + self.layer.w, bottom: self.pos.1 + self.layer.h };
        let hold = self.moving.map(|d| (d, s / self.s));
        let Some((pos, hold)) = super::layer::rescale_place(old, sug, w, h, (s * 96.0).round() as u32, hold) else { return };
        let Some(layer) = Layer::new(w, h) else { return };
        let (pw, ph, m) = ((W * s).round() as i32, (self.view.height() * s).round() as i32, (M * s).round() as i32);
        (self.s, self.layer, self.pos) = (s, layer, pos);
        self.moving = hold.or(self.moving);
        self.bd = super::layer::glass_behind(self.hwnd, pos.0 + m, pos.1 + m, pw, ph).or(self.bd.take());
        // (the film's picture, stretched to its new size until it is read again at it)
        self.pic = self.pic.take().and_then(|p| stretched(&p, ui::fit(&self.view, s)));
        self.shown = None;
        self.render();
        self.ask();
    }

    /// Windows gives the window another scale now (it was moved there): `rescale`.
    fn rescale_now(&mut self) {
        let s = super::layer::window_scale(self.hwnd);
        if !super::layer::same_scale(s, self.s) {
            self.rescale(s, None);
        }
    }

    /// A point of the window in the design units of ui/trim.rs.
    fn units(&self, mx: i32, my: i32) -> (f32, f32) {
        (mx as f32 / self.s - M, my as f32 / self.s - M)
    }

    /// Starts the film playing from the start handle to the end one, or stops it.
    fn toggle_play(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        if !self.view.toggle_play() {
            self.render();
            self.ask();
            return;
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.stop = Some(stop.clone());
        let (film, to, a, b) = (self.path.clone(), self.hwnd as isize, self.view.start_ms, self.view.end_ms);
        std::thread::spawn(move || unsafe {
            let post = |ms: u64, img: Image| {
                let bx = Box::into_raw(Box::new((ms, img)));
                if PostMessageW(to as HWND, WM_FRAME, 1, bx as LPARAM) == 0 {
                    drop(Box::from_raw(bx));
                    return false;
                }
                true
            };
            if trim::is_gif(&film) {
                trim::gif_play(&film, a, b, &stop, post);
            } else {
                super::film::play(&film, a, b, &stop, post);
            }
            if !stop.load(std::sync::atomic::Ordering::SeqCst) {
                PostMessageW(to as HWND, WM_PLAYED, 0, 0);
            }
        });
        self.render();
    }

    /// Stops the film if it plays (a handle moved, the film is saved, the window closes).
    fn stop_playing(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
            self.view.playing = None;
        }
    }

    /// Asks for the picture at the moment the window now shows.
    fn ask(&mut self) {
        let ms = self.view.shown_ms();
        if self.shown != Some(ms) {
            let _ = self.want.send(ms);
        }
    }
}

/// The film's length, size and stops, and where each of its pictures begins (an MP4 can end
/// after any of them; a GIF's pictures are its stops already).
fn read_clip(path: &Path) -> Option<(Clip, Vec<u64>)> {
    if trim::is_gif(path) {
        trim::gif_clip(path).map(|c| (c, Vec::new()))
    } else {
        // (Media Foundation is used on a thread of its own, not on the one with the windows)
        let p = path.to_path_buf();
        std::thread::spawn(move || super::film::clip_frames(&p)).join().ok().flatten()
    }
}

fn view_of(path: &Path, clip: Clip, frames: &[u64]) -> View {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut v = View::new(&name, clip);
    // (this window gives frames while a button's light changes)
    v.animate = true;
    if frames.is_empty() {
        v
    } else {
        v.with_ends(frames)
    }
}

fn read_frame(path: &Path, ms: u64) -> Option<Image> {
    if trim::is_gif(path) {
        trim::gif_frame(path, ms)
    } else {
        super::film::frame(path, ms)
    }
}

fn write_cut(from: &Path, to: &Path, start: u64, end: u64) -> bool {
    if trim::is_gif(from) {
        trim::gif_cut(from, to, start, end)
    } else {
        super::film::cut(from, to, start, end)
    }
}

pub fn is_open() -> bool {
    TRIM.with(|t| t.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// Opens the window for a recording. False when the file cannot be read as a film.
pub fn open(path: &Path) -> bool {
    close();
    let Some((clip, frames)) = read_clip(path) else { return false };
    unsafe {
        let mut at: POINT = zeroed();
        GetCursorPos(&mut at);
        let s = crate::scale_at(at.x, at.y);
        let view = view_of(path, clip, &frames);
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((view.height() + 2.0 * M) * s).round() as i32);
        let (pw, ph, m) = ((W * s).round() as i32, (view.height() * s).round() as i32, (M * s).round() as i32);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let (px, py) = ((wa.left + wa.right - pw) / 2, ((wa.top + wa.bottom - ph) / 2).max(wa.top));
        let (x, y) = (px - m, py - m);
        let bd = capture::capture_rect(px, py, pw, ph, false).and_then(|shot| glass::backdrop(&shot.px, shot.w as usize, shot.h as usize, 0, 0, pw, ph));

        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotTrim");
        static REG: Once = Once::new();
        REG.call_once(|| {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            RegisterClassW(&wc);
        });
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_APPWINDOW, class.as_ptr(), wide("Trim recording").as_ptr(), WS_POPUP, x, y, ww, wh, null_mut(), null_mut(), hinst, null_mut());
        if hwnd.is_null() {
            return false;
        }
        let Some(layer) = Layer::new(ww, wh) else {
            DestroyWindow(hwnd);
            return false;
        };
        // The thread that reads pictures: of the moments asked for while it was reading, only
        // the latest is read next. It ends when the window (the sender) is gone.
        let (want, wanted) = channel::<u64>();
        let (film, to) = (path.to_path_buf(), hwnd as isize);
        std::thread::spawn(move || {
            while let Ok(mut ms) = wanted.recv() {
                while let Ok(later) = wanted.try_recv() {
                    ms = later;
                }
                if let Some(img) = read_frame(&film, ms) {
                    let b = Box::into_raw(Box::new((ms, img)));
                    if PostMessageW(to as HWND, WM_FRAME, 0, b as LPARAM) == 0 {
                        drop(Box::from_raw(b));
                    }
                }
            }
        });
        let mut t = Trim { hwnd, layer, bd, s, pos: (x, y), view, path: path.to_path_buf(), pic: None, shown: None, want, moving: None, tracking: false, stop: None, fade: super::fade::Fade::new() };
        t.render();
        t.ask();
        TRIM.with(|c| *c.borrow_mut() = Some(t));
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        true
    }
}

pub fn close() {
    if let Some(mut t) = TRIM.with(|t| t.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        t.stop_playing();
        // (it fades out over 110 ms, taking no clicks: win/fade.rs)
        let a = t.fade.alpha_now();
        super::fade::fade_out(t.hwnd, t.layer, t.pos.0, t.pos.1, a);
    }
}

/// What a click or a key asks for; done after the window's state is let go.
enum Act {
    Close,
    Save,
}

fn perform(act: Act) {
    match act {
        Act::Close => close(),
        Act::Save => {
            let job = TRIM.with(|c| {
                let mut g = c.borrow_mut();
                let t = g.as_mut()?;
                if t.view.state == State::Saving {
                    return None;
                }
                // (nothing is cut away: there is nothing to write)
                if !t.view.changed() {
                    return Some(None);
                }
                t.view.state = State::Saving;
                t.view.hover = None;
                t.render();
                Some(Some((t.path.clone(), t.view.start_ms, t.view.end_ms, t.hwnd as isize)))
            });
            match job {
                Some(None) => close(),
                Some(Some((from, start, end, to))) => {
                    std::thread::spawn(move || unsafe {
                        let out = trim::out_path(&from);
                        let ok = write_cut(&from, &out, start, end);
                        let b = Box::into_raw(Box::new(out));
                        if PostMessageW(to as HWND, WM_SAVED, ok as usize, b as LPARAM) == 0 {
                            drop(Box::from_raw(b));
                        }
                    });
                }
                None => {}
            }
        }
    }
}

/// A picture made w x h pixels (smoothly).
fn stretched(p: &Pixmap, (w, h): (u32, u32)) -> Option<Pixmap> {
    let mut out = Pixmap::new(w, h)?;
    let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..tiny_skia::PixmapPaint::default() };
    out.draw_pixmap(0, 0, p.as_ref(), &paint, tiny_skia::Transform::from_scale(w as f32 / p.width() as f32, h as f32 / p.height() as f32), None);
    Some(out)
}

fn point(lp: LPARAM) -> (i32, i32) {
    ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wp == super::fade::T_FADE || wp == T_LIT => {
            TRIM.with(|c| {
                if let Some(t) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()).filter(|t| t.hwnd == hwnd) {
                    t.render();
                }
            });
            return 0;
        }
        // Onto a screen of another scale: drawn anew at it (`rescale`).
        super::layer::WM_DPICHANGED | super::layer::WM_DPI_LATER => {
            let (s, sug) = (super::layer::scale_of(hwnd, msg, wp), super::layer::suggested(msg, lp));
            let busy = TRIM.with(|c| match c.try_borrow_mut() {
                Ok(mut g) => {
                    if let Some(t) = g.as_mut().filter(|t| t.hwnd == hwnd && !super::layer::same_scale(s, t.s)) {
                        t.rescale(s, sug);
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
        WM_FRAME => {
            let (ms, img) = *Box::from_raw(lp as *mut (u64, Image));
            TRIM.with(|c| {
                if let Some(t) = c.borrow_mut().as_mut().filter(|t| t.hwnd == hwnd) {
                    // (a picture of the film playing, which was stopped since, is not shown)
                    if wp == 1 && t.stop.is_none() {
                        return;
                    }
                    if wp == 1 {
                        t.view.played_to(ms);
                    }
                    // (a picture of a moment the handle has left since is still nearer than
                    // the one shown; the one asked for last follows it)
                    t.pic = ui::small(&t.view, &img, t.s);
                    t.shown = Some(ms);
                    t.render();
                }
            });
            return 0;
        }
        WM_PLAYED => {
            TRIM.with(|c| {
                if let Some(t) = c.borrow_mut().as_mut().filter(|t| t.hwnd == hwnd) {
                    // (it stays on its last picture, with the button ready to play again)
                    t.stop = None;
                    t.view.playing = None;
                    t.render();
                }
            });
            return 0;
        }
        WM_SAVED => {
            let out = *Box::from_raw(lp as *mut PathBuf);
            let ours = TRIM.with(|c| c.borrow().as_ref().map(|t| t.hwnd == hwnd).unwrap_or(false));
            if wp == 1 {
                if ours {
                    close();
                }
                // (its own card: it can be looked at in its folder, or trimmed again)
                let first = if trim::is_gif(&out) {
                    trim::gif_frame(&out, 0)
                } else {
                    let p = out.clone();
                    std::thread::spawn(move || super::film::frame(&p, 0)).join().ok().flatten()
                };
                match first {
                    Some(img) => super::thumb::show_film("Trimmed recording saved", img, &out),
                    None => super::toast::show("Trimmed recording saved", &out.to_string_lossy()),
                }
            } else if ours {
                TRIM.with(|c| {
                    if let Some(t) = c.borrow_mut().as_mut() {
                        t.view.state = State::Failed;
                        t.render();
                    }
                });
            }
            return 0;
        }
        WM_MOUSEMOVE => {
            let (mx, my) = point(lp);
            TRIM.with(|c| {
                let mut g = c.borrow_mut();
                let Some(t) = g.as_mut().filter(|t| t.hwnd == hwnd) else { return };
                if !t.tracking {
                    let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                    TrackMouseEvent(&mut tme);
                    t.tracking = true;
                }
                if let Some((dx, dy)) = t.moving {
                    let mut at: POINT = zeroed();
                    GetCursorPos(&mut at);
                    t.pos = (at.x - dx, at.y - dy);
                    t.layer.present(hwnd, t.pos.0, t.pos.1, 255);
                    t.rescale_now();
                    return;
                }
                let (x, y) = t.units(mx, my);
                if t.view.drag.is_some() {
                    if t.view.dragged(x) {
                        t.render();
                        t.ask();
                    }
                    return;
                }
                let h = t.view.item_at(x, y);
                if h != t.view.hover {
                    t.view.hover = h;
                    t.render();
                }
            });
            return 0;
        }
        WM_MOUSELEAVE => {
            TRIM.with(|c| {
                if let Some(t) = c.borrow_mut().as_mut().filter(|t| t.hwnd == hwnd) {
                    t.tracking = false;
                    // (a press the pointer took away is given up)
                    let held = t.view.lit.down_any();
                    t.view.lit.release();
                    if t.view.hover.take().is_some() || held {
                        t.render();
                    }
                }
            });
            return 0;
        }
        WM_LBUTTONDOWN => {
            let (mx, my) = point(lp);
            TRIM.with(|c| {
                let mut g = c.borrow_mut();
                let Some(t) = g.as_mut().filter(|t| t.hwnd == hwnd) else { return };
                let (x, y) = t.units(mx, my);
                match t.view.item_at(x, y) {
                    Some(item @ (Item::Start | Item::End | Item::Track)) => {
                        t.stop_playing();
                        if t.view.press(item, x) {
                            SetCapture(hwnd);
                            t.render();
                            t.ask();
                        }
                    }
                    Some(item) => {
                        // (held down: its tile is firmer at once, until it is let go)
                        if item != Item::Save || t.view.state != State::Saving {
                            t.view.lit.press(Some(item));
                            t.render();
                        }
                    }
                    None if t.view.on_title(x, y) => {
                        let mut at: POINT = zeroed();
                        GetCursorPos(&mut at);
                        t.moving = Some((at.x - t.pos.0, at.y - t.pos.1));
                        SetCapture(hwnd);
                    }
                    None => {}
                }
            });
            return 0;
        }
        WM_LBUTTONUP => {
            let (mx, my) = point(lp);
            let act = TRIM.with(|c| {
                let mut g = c.borrow_mut();
                let t = g.as_mut().filter(|t| t.hwnd == hwnd)?;
                if t.moving.take().is_some() || t.view.drag.take().is_some() {
                    ReleaseCapture();
                    t.render();
                    // (let go on a screen of another scale)
                    t.rescale_now();
                    return None;
                }
                let (x, y) = t.units(mx, my);
                if t.view.lit.down_any() {
                    t.view.lit.release();
                    t.render();
                }
                match t.view.item_at(x, y) {
                    Some(Item::Play) => {
                        t.toggle_play();
                        None
                    }
                    Some(Item::Save) => {
                        t.stop_playing();
                        Some(Act::Save)
                    }
                    Some(Item::Cancel | Item::Close) if t.view.state != State::Saving => Some(Act::Close),
                    _ => None,
                }
            });
            if let Some(a) = act {
                perform(a);
            }
            return 0;
        }
        WM_CAPTURECHANGED => {
            TRIM.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(t) = g.as_mut().filter(|t| t.hwnd == hwnd) {
                        t.moving = None;
                        if t.view.drag.take().is_some() {
                            t.render();
                        }
                    }
                }
            });
            return 0;
        }
        WM_KEYDOWN => {
            let act = TRIM.with(|c| {
                let mut g = c.borrow_mut();
                let t = g.as_mut().filter(|t| t.hwnd == hwnd)?;
                match wp as u16 {
                    VK_ESCAPE if t.view.state != State::Saving => Some(Act::Close),
                    VK_RETURN => {
                        t.stop_playing();
                        Some(Act::Save)
                    }
                    VK_SPACE => {
                        t.toggle_play();
                        None
                    }
                    VK_LEFT | VK_RIGHT => {
                        t.stop_playing();
                        if t.view.step(wp as u16 == VK_RIGHT) {
                            t.render();
                            t.ask();
                        }
                        None
                    }
                    // (Tab: the other handle is the one the arrow keys move)
                    VK_TAB => {
                        t.view.active = if t.view.active == Item::End { Item::Start } else { Item::End };
                        t.render();
                        t.ask();
                        None
                    }
                    _ => None,
                }
            });
            if let Some(a) = act {
                perform(a);
            }
            return 0;
        }
        WM_CLOSE => {
            let saving = TRIM.with(|c| c.borrow().as_ref().map(|t| t.view.state == State::Saving).unwrap_or(false));
            if !saving {
                close();
            }
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// Renders the window for a film to a PNG without showing it (`skyshot --selftest-trim film
/// out.png`): the handles a little in from both ends, the picture at the first of them.
pub fn selftest(film: &str, out: &str) {
    let path = Path::new(film);
    let Some((clip, frames)) = read_clip(path) else { return };
    let s = crate::selftest_scale();
    let mut view = view_of(path, clip, &frames);
    let len = view.clip.len_ms;
    view.set(Item::End, len * 3 / 4);
    view.set(Item::Start, len / 4);
    match std::env::var("SKYSHOT_TRIM_STATE").ok().as_deref() {
        Some("saving") => view.state = State::Saving,
        Some("failed") => view.state = State::Failed,
        Some("whole") => {
            view.set(Item::Start, 0);
            view.set(Item::End, len);
            view.active = Item::Start;
        }
        _ => {}
    }
    let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((view.height() + 2.0 * M) * s).round() as i32);
    let Some(mut layer) = Layer::new(lw, lh) else { return };
    let pic = read_frame(path, view.shown_ms()).and_then(|img| ui::small(&view, &img, s));
    ui::draw(layer.bytes(), lw, lh, s, &view, None, pic.as_ref());
    let behind: Vec<u8> = [0x3a, 0x34, 0x2e, 0xff].repeat((lw * lh) as usize);
    crate::selftest_save(out, &behind, layer.bytes(), lw, lh);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a screen of another scale the film's picture is shown stretched to its new size
    /// until it is read again at that size.
    #[test]
    fn the_films_picture_is_stretched_to_its_new_size() {
        let mut p = Pixmap::new(40, 20).unwrap();
        p.fill(tiny_skia::Color::from_rgba8(200, 100, 50, 255));
        let q = stretched(&p, (80, 40)).unwrap();
        assert_eq!((q.width(), q.height()), (80, 40));
        // (all of it covered, nothing see-through at the edges)
        assert!(q.pixels().iter().all(|c| c.alpha() == 255 && c.red() == 200));
    }
}
