//! Looking for a newer Skyshot on Windows, offering it, and putting it in place.
//!
//! What GitHub's answer means and whether a version is worth offering is the shared
//! src/update.rs; what the window shows is the shared ui/update.rs. Here: asking GitHub (one
//! plain request, nothing about the user or this PC goes with it), the window, and the work.
//! The work is downloading "Skyshot-Setup.exe" of that release and opening it: the installer
//! (setup.rs) does the rest, with its own window and Windows' permission prompt.

use crate::glass::{self, Layer};
use crate::ui::update::{draw_with, height, items_in, lay_out, scroll_max, Item, NewsLine, Page, View, M, W};
use crate::update::{self as upd, Release};
use crate::{capture, config, wide};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// A look is over; wParam carries what it found (to the tray window).
pub const WM_UPDATE_FOUND: u32 = WM_APP + 5;
/// The download is over; wParam is 1 when the installer was started (to the tray window).
pub const WM_UPDATE_DONE: u32 = WM_APP + 6;
/// The tray window's timers: the first look, the daily one, and one more try after a look
/// came while a capture was open.
pub const T_FIRST: usize = 95;
pub const T_DAILY: usize = 97;
pub const T_AGAIN: usize = 96;

const WM_MOUSELEAVE: u32 = 0x02A3;
const NO_WINDOW: u32 = 0x0800_0000;
/// The part at the top by which the window can be moved, in design units.
const HEAD: f32 = 92.0;

struct Win {
    hwnd: HWND,
    layer: Layer,
    bd: Option<Pixmap>,
    s: f32,
    x: i32,
    y: i32,
    view: View,
    release: Release,
    started: Instant,
    tracking: bool,
    fade: super::fade::Fade,
    /// What is new, laid out for this window's scale (empty when the notes do not say), and
    /// the first line of it shown.
    news: Vec<NewsLine>,
    scroll: usize,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
}

/// A look is under way (one at a time).
static LOOKING: AtomicBool = AtomicBool::new(false);
/// What the last look found, waiting for the main thread.
static FOUND: std::sync::Mutex<Option<Found>> = std::sync::Mutex::new(None);
/// Whether the look put off by a capture was asked for by hand.
static AGAIN_MANUAL: AtomicBool = AtomicBool::new(false);

/// What a look came to, handed from its thread to the main one.
struct Found {
    manual: bool,
    /// None when GitHub could not be asked.
    release: Option<Release>,
}

/// Whether a look is under way or its window is open.
pub fn busy() -> bool {
    LOOKING.load(Ordering::SeqCst) || WIN.with(|w| w.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// `SKYSHOT_LOG=file` appends what the update check did.
fn log(line: &str) {
    if let Some(f) = std::env::var_os("SKYSHOT_LOG") {
        use std::io::Write;
        if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = writeln!(out, "{line}");
        }
    }
}

/// Windows' own curl (part of Windows 10 and 11).
fn curl() -> Command {
    let mut c = Command::new(crate::output::system_tool("curl.exe"));
    c.creation_flags(NO_WINDOW);
    c
}

/// For curl: an https address may only lead on to https ones (GitHub sends the download on
/// to its file servers). (A test's made-up answer on this disk has no such rule.)
fn https_only(url: &str) -> Vec<&'static str> {
    if url.starts_with("https://") {
        vec!["--proto", "=https", "--proto-redir", "=https"]
    } else {
        vec![]
    }
}

/// Starts the looks Skyshot takes by itself: one a few seconds from now, then one a day.
pub fn start() {
    // (a Store copy is kept up to date by the Microsoft Store)
    if crate::packaged() {
        return;
    }
    unsafe {
        SetTimer(crate::tray_hwnd(), T_FIRST, 5_000, None);
        SetTimer(crate::tray_hwnd(), T_DAILY, 24 * 3600 * 1000, None);
    }
}

/// One of the tray window's update timers went off.
pub fn timer(id: usize) {
    unsafe {
        match id {
            T_FIRST => {
                KillTimer(crate::tray_hwnd(), T_FIRST);
            }
            T_AGAIN => {
                KillTimer(crate::tray_hwnd(), T_AGAIN);
                // (asked for by hand it happens; Skyshot's own look only with the switch still on)
                let manual = AGAIN_MANUAL.load(Ordering::SeqCst);
                if manual || config::get().check_updates {
                    check(manual);
                }
                return;
            }
            _ => {}
        }
    }
    // (not with the switch off)
    if config::get().check_updates {
        check(false);
    }
}

/// Asks GitHub, on a thread of its own, what the latest release is. `manual` when the user
/// asked for it in the panel: then the answer is always said, whatever it is.
pub fn check(manual: bool) {
    // (a Store copy: the Store's own page for it, where an update shows)
    if crate::packaged() {
        if manual {
            crate::open_link(&format!("ms-windows-store://pdp/?productid={}", crate::STORE_ID));
        }
        return;
    }
    if WIN.with(|w| w.borrow().is_some()) || LOOKING.swap(true, Ordering::SeqCst) {
        return;
    }
    upd::begin();
    let tray = crate::tray_hwnd() as isize;
    std::thread::spawn(move || {
        let release = ask();
        *FOUND.lock().unwrap_or_else(|e| e.into_inner()) = Some(Found { manual, release });
        unsafe {
            PostMessageW(tray as HWND, WM_UPDATE_FOUND, 0, 0);
        }
    });
}

/// Plain requests for public pages: nothing about the user or this PC goes with them. The
/// latest release; when it is newer than this program, also the list of releases, for what is
/// new in every version since this one (without it, the latest one's notes are shown).
/// (`SKYSHOT_UPDATE_URL` points a test at a made-up answer, `SKYSHOT_RELEASES_URL` at a
/// made-up list.)
fn ask() -> Option<Release> {
    let url = crate::test_env("SKYSHOT_UPDATE_URL").unwrap_or_else(|| upd::LATEST.to_string());
    let mut release = upd::parse(&get(&url)?, "Skyshot-Setup.exe")?;
    if upd::newer(&release.version, upd::current()) {
        let list = crate::test_env("SKYSHOT_RELEASES_URL").unwrap_or_else(|| upd::RELEASES.to_string());
        let news = get(&list).map(|j| upd::news_since(&j, upd::current(), &release.version, upd::SYSTEM)).unwrap_or_default();
        if !news.is_empty() {
            release.news = news;
        }
    }
    Some(release)
}

/// Renders the window to a PNG without showing it (`skyshot --selftest-update releases.json
/// out.png`): what is new from a list of releases as GitHub gives it, since the version
/// `SKYSHOT_UPDATE_HAVE` (the one before the newest when not set) up to the newest;
/// `SKYSHOT_UPDATE_PAGE` (offer, working, failed) and `SKYSHOT_UPDATE_SCROLL` (lines).
pub fn selftest(releases: &str, out: &str) {
    let json = std::fs::read_to_string(releases).unwrap_or_default();
    let list: Vec<String> = serde_json::from_str::<serde_json::Value>(&json).ok().and_then(|v| v.as_array().map(|a| a.iter().filter_map(|r| r.get("tag_name")?.as_str().map(|t| t.trim_start_matches('v').to_string())).collect())).unwrap_or_default();
    let newest = list.first().cloned().unwrap_or_else(|| "9.9.9".into());
    let have = std::env::var("SKYSHOT_UPDATE_HAVE").unwrap_or_else(|_| list.get(1).cloned().unwrap_or_else(|| "0.0.0".into()));
    let s = crate::selftest_scale();
    let news = lay_out(&upd::news_since(&json, &have, &newest, upd::SYSTEM), s);
    let page = std::env::var("SKYSHOT_UPDATE_PAGE").unwrap_or_default();
    let view = View {
        page: match page.as_str() {
            "working" => Page::Working,
            "failed" => Page::Failed,
            _ => Page::Offer,
        },
        hover: None,
        phase: 0.3,
    };
    let scroll = std::env::var("SKYSHOT_UPDATE_SCROLL").ok().and_then(|v| v.parse().ok()).unwrap_or(0usize).min(scroll_max(&news));
    let h = height(!news.is_empty());
    let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((h + 2.0 * M) * s).round() as i32);
    let Some(mut layer) = Layer::new(lw, lh) else { return };
    let shown = (!news.is_empty()).then_some((&news[..], scroll));
    draw_with(layer.bytes(), lw, lh, s, &view, None, &newest, shown);
    let behind: Vec<u8> = [0x3a, 0x34, 0x2e, 0xff].repeat((lw * lh) as usize);
    crate::selftest_save(out, &behind, layer.bytes(), lw, lh);
}

/// GitHub's answer at `url` as text; None when it could not be had.
fn get(url: &str) -> Option<String> {
    let out = curl().args(["-fsSL", "--max-time", "15", "--max-filesize", "2000000", "-A", "Skyshot", "-H", "Accept: application/vnd.github+json"]).args(https_only(url)).arg(url).output().ok()?;
    if out.stdout.len() > 2_000_000 || !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The look is over (on the main thread).
pub fn found() {
    let Some(Found { manual, release }) = FOUND.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    LOOKING.store(false, Ordering::SeqCst);
    upd::done(release.is_some());
    upd::note_found(release.as_ref().map(|r| r.version.as_str()));
    // (an open panel shows the answer itself: no note on top of it)
    let quiet = super::flyout::is_open();
    if quiet {
        super::flyout::refresh();
    }
    log(&format!("update: found {:?} (this is {}; asked by hand: {manual})", release.as_ref().map(|r| r.version.as_str()), upd::current()));
    match release {
        Some(r) if upd::worth_offering(&r.version, manual) => {
            // (not over a capture or a recording: then a little later)
            if crate::overlay::is_open() || super::rec::active() || super::scroll::active() {
                AGAIN_MANUAL.store(manual, Ordering::SeqCst);
                unsafe {
                    SetTimer(crate::tray_hwnd(), T_AGAIN, 600_000, None);
                }
            } else {
                open(r);
            }
        }
        // A look by hand always gets an answer; one Skyshot took by itself stays quiet.
        Some(_) if manual && !quiet => crate::notify("Skyshot is up to date", concat!("Version ", env!("CARGO_PKG_VERSION"))),
        None if manual && !quiet => crate::notify("Skyshot", "Could not check for updates."),
        _ => {}
    }
}

/// The timer of the failure's words fading in (`ui::update::animating`).
const T_MOVE: usize = 2;

impl Win {
    fn render(&mut self) {
        let (lw, lh) = (self.layer.w, self.layer.h);
        let news = (!self.news.is_empty()).then_some((&self.news[..], self.scroll));
        draw_with(self.layer.bytes(), lw, lh, self.s, &self.view, self.bd.as_ref(), &self.release.version, news);
        let (a, dy) = self.fade.step(self.hwnd, self.s);
        self.layer.present(self.hwnd, self.x, self.y + dy, a);
        // (frames while the failure's words fade in)
        unsafe {
            if crate::ui::update::animating() {
                SetTimer(self.hwnd, T_MOVE, 15, None);
            } else {
                KillTimer(self.hwnd, T_MOVE);
            }
        }
    }

    /// The window's size in pixels at a scale.
    fn size_at(&self, s: f32) -> (i32, i32) {
        (((W + 2.0 * M) * s).round() as i32, ((height(!self.news.is_empty()) + 2.0 * M) * s).round() as i32)
    }

    /// The window came onto a screen of another scale (WM_DPICHANGED): laid out (what is new
    /// too), drawn and put there at that scale, as large to the eye as before, its glass taken
    /// again where it now stands.
    fn rescale(&mut self, s: f32, layer: Layer, x: i32, y: i32) {
        let h = height(!self.news.is_empty());
        let (pw, ph, m) = ((W * s) as i32, (h * s) as i32, (M * s).round() as i32);
        (self.s, self.layer, self.x, self.y) = (s, layer, x, y);
        self.news = lay_out(&self.release.news, s);
        self.scroll = self.scroll.min(scroll_max(&self.news));
        self.bd = super::layer::glass_behind(self.hwnd, x + m, y + m, pw, ph).or(self.bd.take());
        self.render();
    }

    /// Scrolls what is new by `lines` (up when below zero), within its lines.
    fn scroll_by(&mut self, lines: i32) -> Option<Act> {
        let to = (self.scroll as i32 + lines).clamp(0, scroll_max(&self.news) as i32) as usize;
        if to != self.scroll {
            self.scroll = to;
            self.render();
        }
        Some(Act::None)
    }

    /// The item under a point of the window, in pixels.
    fn item_at(&self, mx: i32, my: i32) -> Option<Item> {
        let (x, y) = (mx as f32 / self.s - M, my as f32 / self.s - M);
        items_in(&self.view, !self.news.is_empty()).into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }
}

/// Shows the window that offers the release, in the middle of the screen the pointer is on.
fn open(release: Release) {
    unsafe {
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let s = crate::scale_at((wa.left + wa.right) / 2, (wa.top + wa.bottom) / 2);
        // (taller when the release says what is new)
        let news = lay_out(&release.news, s);
        let h = height(!news.is_empty());
        let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((h + 2.0 * M) * s).round() as i32);
        let (pw, ph, m) = ((W * s) as i32, (h * s) as i32, (M * s).round() as i32);
        let (x, y) = ((wa.left + wa.right - ww) / 2, (wa.top + wa.bottom - wh) / 2);
        let bd = capture::capture_rect(x + m, y + m, pw, ph, false)
            .and_then(|shot| glass::backdrop(&shot.px, shot.w as usize, shot.h as usize, 0, 0, pw, ph));

        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotUpdate");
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
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_APPWINDOW, class.as_ptr(), wide("Skyshot Update").as_ptr(), WS_POPUP, x, y, ww, wh, null_mut(), null_mut(), hinst, null_mut());
        let Some(layer) = (if hwnd.is_null() { None } else { Layer::new(ww, wh) }) else { return };
        let view = View { page: Page::Offer, hover: None, phase: 0.0 };
        crate::ui::update::closed();
        let mut w = Win { hwnd, layer, bd, s, x, y, view, release, started: Instant::now(), tracking: false, fade: super::fade::Fade::new(), news, scroll: 0 };
        w.render();
        WIN.with(|c| *c.borrow_mut() = Some(w));
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}

enum Act {
    None,
    /// Download and start the installer.
    Work,
    /// Not this version: it is not offered again by itself.
    Later,
    Close,
}

fn click(w: &Win, item: Item) -> Act {
    match (item, w.view.page) {
        (Item::Primary, Page::Offer | Page::Failed) => Act::Work,
        (Item::Secondary, Page::Offer) => Act::Later,
        (Item::Secondary, _) => Act::Close,
        _ => Act::None,
    }
}

fn close() {
    if let Some(w) = WIN.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        unsafe {
            KillTimer(w.hwnd, 1);
        }
        // (it fades out over 110 ms, taking no clicks: win/fade.rs)
        let a = w.fade.alpha_now();
        super::fade::fade_out(w.hwnd, w.layer, w.x, w.y, a);
    }
}

fn perform(act: Act) {
    match act {
        Act::None => {}
        Act::Work => start_work(),
        Act::Later => {
            if let Some(v) = WIN.with(|c| c.borrow().as_ref().map(|w| w.release.version.clone())) {
                config::update(|c| c.skipped_version = v);
            }
            close();
        }
        Act::Close => close(),
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (mx, my) = ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32);
    let act = WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return None };
        let w = g.as_mut().filter(|w| w.hwnd == hwnd)?;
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
            WM_LBUTTONUP => Some(w.item_at(mx, my).map(|i| click(w, i)).unwrap_or(Act::None)),
            // Enter is the coloured button, Esc the other one (not while it is downloading).
            WM_KEYDOWN if w.view.page != Page::Working => match wp as u16 {
                VK_RETURN => Some(click(w, Item::Primary)),
                VK_ESCAPE => Some(click(w, Item::Secondary)),
                // (the arrows, Page Up and Down, Home and End scroll what is new)
                VK_UP => w.scroll_by(-1),
                VK_DOWN => w.scroll_by(1),
                VK_PRIOR => w.scroll_by(-6),
                VK_NEXT => w.scroll_by(6),
                VK_HOME => w.scroll_by(-10_000),
                VK_END => w.scroll_by(10_000),
                _ => Some(Act::None),
            },
            // The wheel scrolls what is new, anywhere on the window (two lines a notch).
            WM_MOUSEWHEEL => {
                let notches = ((wp >> 16) & 0xffff) as u16 as i16 as i32 / 120;
                w.scroll_by(-2 * notches)
            }
            // The window can be moved by its header.
            WM_MOVE => {
                (w.x, w.y) = (mx, my);
                Some(Act::None)
            }
            // Onto a screen of another scale: drawn anew at it, where Windows puts it.
            super::layer::WM_DPICHANGED | super::layer::WM_DPI_LATER => {
                if let Some((s, layer, x, y)) = super::layer::rescaled(hwnd, wp, lp, w.s, |s| w.size_at(s)) {
                    w.rescale(s, layer, x, y);
                }
                Some(Act::None)
            }
            WM_TIMER => {
                if wp == 1 {
                    w.view.phase = (w.started.elapsed().as_millis() % 1600) as f32 / 1600.0;
                }
                w.render();
                Some(Act::None)
            }
            // (closing it any other way is "not now": it is offered again at the next look)
            WM_CLOSE => Some(if w.view.page == Page::Working { Act::None } else { Act::Close }),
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
                let top = WIN.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|w| (w.y, w.s)))).map(|(y, s)| ((my - y) as f32 / s - M) < HEAD);
                return if top == Some(true) { HTCAPTION as LRESULT } else { HTCLIENT as LRESULT };
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

/// Downloads the installer on a thread of its own, while the window shows that it is working.
fn start_work() {
    let found = WIN.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let w = g.as_mut()?;
        w.view.page = Page::Working;
        w.view.hover = None;
        w.started = Instant::now();
        w.render();
        // (frames for the travelling bar; with less motion it stands still: none)
        if !crate::ui::anim::reduced() {
            unsafe { SetTimer(w.hwnd, 1, 30, None) };
        }
        Some(w.release.clone())
    });
    let Some(release) = found else { return };
    let tray = crate::tray_hwnd() as isize;
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let ok = fetch_and_run(&release);
        // (long enough to be seen, when the download takes a blink)
        std::thread::sleep(Duration::from_millis(900).saturating_sub(t0.elapsed()));
        unsafe {
            PostMessageW(tray as HWND, WM_UPDATE_DONE, ok as usize, 0);
        }
    });
}

/// The version written into an exe (its file version), as "1.4.0".
fn exe_version(file: &Path) -> Option<String> {
    unsafe {
        let name = wide(&file.to_string_lossy());
        let size = GetFileVersionInfoSizeW(name.as_ptr(), null_mut());
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(name.as_ptr(), 0, size, data.as_mut_ptr() as *mut _) == 0 {
            return None;
        }
        let (mut info, mut len): (*mut VS_FIXEDFILEINFO, u32) = (null_mut(), 0);
        if VerQueryValueW(data.as_ptr() as *const _, wide("\\").as_ptr(), &mut info as *mut _ as *mut _, &mut len) == 0 || info.is_null() {
            return None;
        }
        // (the block has to be the whole structure, with its signature)
        if (len as usize) < size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        let fixed: VS_FIXEDFILEINFO = std::ptr::read_unaligned(info);
        if fixed.dwSignature != 0xFEEF_04BD {
            return None;
        }
        let (ms, ls) = (fixed.dwFileVersionMS, fixed.dwFileVersionLS);
        Some(format!("{}.{}.{}", ms >> 16, ms & 0xffff, ls >> 16))
    }
}

/// The SHA-256 of these bytes, as hexadecimal.
fn sha256(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// Downloads the release's installer into a folder of its own in Temp, makes sure it is what
/// was asked for, and opens it. The installer (setup.rs, `--update`) stops this Skyshot,
/// replaces the program and starts the new one.
fn fetch_and_run(release: &Release) -> bool {
    // (a folder of its own, with a name nobody can know beforehand)
    let dir = std::env::temp_dir().join(format!("Skyshot-Update-{:016x}", u64::from_le_bytes(crate::sync::proto::random())));
    if std::fs::create_dir(&dir).is_err() {
        return false;
    }
    let file = dir.join("Skyshot-Setup.exe");
    let got = curl().args(["-fsSL", "--max-time", "180", "--max-filesize", "100000000", "-A", "Skyshot"]).args(https_only(&release.url)).arg("-o").arg(&file).arg(&release.url).status().map(|s| s.success()).unwrap_or(false);
    // From here until the installer has been started the file is held open so that nothing
    // else may change, replace or delete it: what is checked is what runs.
    let held = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(0x1 /* FILE_SHARE_READ only */).open(&file)
    };
    let data = held.as_ref().ok().and_then(|f| {
        let mut d = Vec::new();
        use std::io::Read;
        (&*f).read_to_end(&mut d).ok().map(|_| d)
    });
    // The address was already held to the project's own releases (update.rs). What came has
    // to be a program, and the very version that was offered: its own version says so. (The
    // exe is not signed, so there is no signer to compare, as there is on a Mac.)
    let is_program = data.as_ref().map(|d| d.len() > 200_000 && d.starts_with(b"MZ")).unwrap_or(false);
    let version = exe_version(&file);
    // And, when GitHub's answer gave the file's checksum, the very file it described.
    let whole = upd::digest_matches(release, data.as_deref().map(sha256).as_deref());
    log(&format!("update: downloaded {got}, a program {is_program}, its version {version:?} (offered {}), checksum as described {whole} (described: {})", release.version, release.digest.is_some()));
    if !got || !is_program || !whole || version.as_deref() != Some(release.version.as_str()) {
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
        return false;
    }
    // (a test only says so; SKYSHOT_UPDATE_TEST=run starts it with a harmless render instead)
    match crate::test_env("SKYSHOT_UPDATE_TEST").as_deref() {
        Some("run") => {
            let replaced = std::fs::write(&file, b"MZ not the program").is_ok() || std::fs::remove_file(&file).is_ok();
            log(&format!("update: could be changed or deleted while held: {replaced}"));
            let out = dir.join("started.png");
            let ok = Command::new(&file).arg("--selftest-icon").arg(&out).status().map(|s| s.success()).unwrap_or(false);
            log(&format!("update: started while held: {ok}, it rendered: {}", out.exists()));
            return ok;
        }
        Some(_) => {
            log(&format!("update: would open {} --update", file.display()));
            return true;
        }
        None => {}
    }
    // (a portable copy is replaced where it is: the installer is told which file that is)
    let ok = match (crate::config::portable(), std::env::current_exe()) {
        (Some(_), Ok(exe)) => Command::new(&file).arg("--update-portable").arg(exe).spawn().is_ok(),
        (Some(_), Err(_)) => false,
        (None, _) => Command::new(&file).arg("--update").spawn().is_ok(),
    };
    drop(held);
    ok
}

/// The download is over (on the main thread): the installer has taken over, or the window
/// says that it could not be done.
pub fn finished(ok: bool) {
    log(&format!("update: installer started: {ok}"));
    if ok {
        close();
        return;
    }
    WIN.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(w) = g.as_mut() {
                unsafe {
                    KillTimer(w.hwnd, 1);
                }
                w.view.page = Page::Failed;
                w.render();
            }
        }
    });
}

/// For the tests: `SKYSHOT_UPDATE_ANSWER=update|later` answers the window by itself a moment
/// after it opens (see `found`).
pub fn test_answer() {
    let Some(answer) = crate::test_env("SKYSHOT_UPDATE_ANSWER") else { return };
    if WIN.with(|c| c.borrow().as_ref().map(|w| w.view.page == Page::Offer).unwrap_or(false)) {
        perform(if answer == "later" { Act::Later } else { Act::Work });
    }
}
