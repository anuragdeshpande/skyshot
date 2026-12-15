//! Scrolling capture: a picture of a whole page that does not fit on the screen.
//!
//! The chosen area is photographed, the window under it is scrolled down with the mouse wheel,
//! and it is photographed again. Each new picture is lined up with the one before by finding
//! how far the content moved, and only the new rows are added at the bottom. It ends when the
//! page stops moving, when Esc is pressed, or at a generous height limit.
//!
//! "By hand" leaves the scrolling to the user (the wheel, the scroll bar, the keys): the area is
//! photographed over and over and what passes is joined (ui/hand.rs), until a click or Enter;
//! Esc cancels. A small control beside the area shows how tall the picture has become.
//! It begins only once everything that can end it is there (the control, its clock, the watch
//! on the mouse and on the keys), and ends by itself should that ever go away.
//!
//! What stays in place while the page moves is dealt with as on the Mac (the matching is the
//! shared code in ui/stitch.rs): a bar at the bottom is kept back and added once at the end, a
//! sidebar shows once at the top, and neither stops the pictures from lining up.

use crate::capture::capture_rect;
use crate::output::{self, Image};
use std::mem::{size_of, zeroed};
use crate::ui::hand::{self, Clicks, End, Keys, Need, Outcome, Pass, Says, Spot};
use std::cell::RefCell;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_SCROLL_DONE: u32 = WM_APP + 3;
/// The tallest picture, in pixels at 100 % scaling (it grows with the display scaling, as the
/// Mac's limit is in points): about sixty screens of page.
const MAX_HEIGHT: f64 = 60_000.0;
/// And never more than this much picture in memory, however wide the area is.
const MAX_BYTES: usize = 600_000_000;
const MAX_STEPS: usize = 400;

static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The finished capture, waiting for the main thread.
static RESULT: std::sync::Mutex<Option<Done>> = std::sync::Mutex::new(None);
/// Whether the last capture ended at the height limit instead of at the end of the page.
static CUT: AtomicBool = AtomicBool::new(false);
/// Whether the user stopped it (Esc, the mouse moved, a click).
static STOPPED: AtomicBool = AtomicBool::new(false);
/// Whether it stopped before the end because a step could not be lined up with the last one
/// (a page that changes as it scrolls), or after the most steps.
static PART: AtomicBool = AtomicBool::new(false);

pub fn active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

/// What the capture thread hands back: the picture, and the same packed as a PNG.
struct Done {
    img: Image,
    png: Option<Vec<u8>>,
}

/// Starts a scrolling capture of the rectangle (screen coordinates).
pub fn start(l: i32, t: i32, r: i32, b: i32) {
    let (w, h) = (r - l, b - t);
    if w < 60 || h < 120 {
        crate::notify("Skyshot", "Select a taller area of the page to scroll through.");
        return;
    }
    if ACTIVE.swap(true, Ordering::SeqCst) {
        return;
    }
    CUT.store(false, Ordering::SeqCst);
    PART.store(false, Ordering::SeqCst);
    STOPPED.store(false, Ordering::SeqCst);
    crate::notify("Scrolling down the page", "Move the mouse, click or press Esc to stop here.");
    let tray = crate::tray_hwnd() as isize;
    let scale = crate::scale_at(l + w / 2, t + h / 2);
    std::thread::spawn(move || {
        let t0 = std::time::Instant::now();
        // (packed as a PNG once, here on the capture's own thread: the clipboard and the file
        // share it)
        let done = run(l, t, w, h, scale).map(|img| {
            log(&format!("scroll: {} x {} px captured in {:.1} s", img.w, img.h, t0.elapsed().as_secs_f64()));
            let png = output::encode_png(&img);
            Done { img, png }
        });
        log(&format!("scroll: done in {:.1} s", t0.elapsed().as_secs_f64()));
        // (the picture waits here; the message only wakes the main thread, it carries nothing)
        *RESULT.lock().unwrap_or_else(|e| e.into_inner()) = done;
        unsafe {
            PostMessageW(tray as HWND, WM_SCROLL_DONE, 0, 0);
        }
    });
}

/// The capture thread is done (the picture waits in `RESULT`, or nothing): copy it, save it,
/// say so.
pub fn finished() {
    if !ACTIVE.swap(false, Ordering::SeqCst) {
        // (not one of ours: a stray message)
        return;
    }
    // (scrolled by hand: its control and its watch on the mouse and the keys go first)
    let by_hand = hand_close();
    let done = RESULT.lock().unwrap_or_else(|e| e.into_inner()).take();
    if by_hand && HAND_END.load(Ordering::SeqCst) == 2 {
        // (Esc: nothing is kept, and nothing is said)
        return;
    }
    let Some(Done { img, png }) = done else {
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Skyshot", "The page could not be captured.");
        return;
    };
    let copied = output::copy_with_png(crate::tray_hwnd(), &img, png.as_deref());
    if copied {
        crate::config::count(crate::config::Counted::Page);
        if let Some(p) = png.as_deref() {
            crate::history::add_image(&img, p, None);
            super::clip::share_picture(p.to_vec());
        }
    }
    let filed = match output::place(false, "Screenshot", "png", 0) {
        Ok(path) => {
            // (written whole or not at all: a picture that is replaced survives a full disk)
            if png.as_deref().map(|d| crate::config::write_safely(&path, d)).unwrap_or(false) {
                Filed::Written
            } else {
                // (the empty file that held the name)
                if std::fs::metadata(&path).map(|m| m.len() == 0).unwrap_or(false) {
                    let _ = std::fs::remove_file(&path);
                }
                Filed::Failed
            }
        }
        Err(output::Unplaced::Cancelled) => Filed::Cancelled,
        Err(output::Unplaced::NoDialog) => Filed::NoDialog,
        Err(output::Unplaced::Unavailable(dir)) => {
            output::unavailable(&dir);
            Filed::Unavailable
        }
    };
    // (a page cut at the height limit, or stopped early, says so: else it looks like a fault)
    let part = [&PART, &CUT, &STOPPED].map(|f| f.swap(false, Ordering::SeqCst)).contains(&true);
    crate::sound::play(if copied || matches!(filed, Filed::Written) { crate::sound::Sound::Shutter } else { crate::sound::Sound::Error });
    let (card, note) = told(copied, filed, part);
    if let Some(note) = note {
        crate::notify("Skyshot", note);
    }
    // (the card in the corner, as after any capture: the page, and what to do with it next)
    if let Some(card) = card {
        super::thumb::show(card, img);
    }
}

/// What became of the page's file.
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(test, derive(Debug))]
enum Filed {
    Written,
    /// The save dialog was cancelled.
    Cancelled,
    /// The save dialog could not be shown: nothing was chosen.
    NoDialog,
    /// It could not be written.
    Failed,
    /// A portable copy's own folder cannot be made (that was said already).
    Unavailable,
}

/// What is shown once the page went out (`part`: it is not the whole page): the words of its
/// card (None: no card), and a note. The page is never let go before it is on the clipboard
/// or in a file: when neither took it, its card keeps it, with Copy and Save to try again,
/// and says what failed. (Short, to fit the card's strip.)
fn told(copied: bool, filed: Filed, part: bool) -> (Option<&'static str>, Option<&'static str>) {
    match (copied, filed) {
        (_, Filed::Written) => (Some(if part { "Part saved" } else { "Page saved" }), None),
        // (the page is on the clipboard, if not in a file)
        (true, Filed::Cancelled | Filed::NoDialog) => (Some(if part { "Part copied" } else { "Page copied" }), None),
        (true, Filed::Failed) => (None, Some("The page was copied, but could not be saved.")),
        (true, Filed::Unavailable) => (None, None),
        // (neither: the card keeps it)
        (false, Filed::Cancelled) => (Some("Could not copy"), None),
        (false, Filed::NoDialog | Filed::Failed) => (Some("Could not save"), Some("The page could not be copied or saved. It is still on its card: try Copy or Save again.")),
        (false, Filed::Unavailable) => (Some("Could not save"), None),
    }
}

/// `SKYSHOT_LOG=file` appends what each step of a scrolling capture did.
fn log(line: &str) {
    if let Some(f) = std::env::var_os("SKYSHOT_LOG") {
        use std::io::Write;
        if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = writeln!(out, "{line}");
        }
    }
}

fn wheel(notches: i32) {
    unsafe {
        let mut input: INPUT = zeroed();
        input.r#type = INPUT_MOUSE;
        input.Anonymous.mi = MOUSEINPUT { dx: 0, dy: 0, mouseData: (-120 * notches) as u32, dwFlags: MOUSEEVENTF_WHEEL, time: 0, dwExtraInfo: 0 };
        SendInput(1, &input, size_of::<INPUT>() as i32);
    }
}

fn esc_down() -> bool {
    unsafe { GetAsyncKeyState(VK_ESCAPE as i32) as u16 & 0x8000 != 0 }
}

/// Whether the user wants it to stop: Esc, a mouse button, or the pointer moved away from where
/// the capture put it (in the middle of the area) by more than `ui::stitch::STOP_MOVE` units:
/// a hand resting on the mouse that twitches it a little does not stop it (it did at 6 pixels).
fn user_stops(cx: i32, cy: i32) -> Option<&'static str> {
    if esc_down() {
        return Some("Esc");
    }
    unsafe {
        let down = |k: u16| GetAsyncKeyState(k as i32) as u16 & 0x8000 != 0;
        if down(VK_LBUTTON) || down(VK_RBUTTON) || down(VK_MBUTTON) {
            return Some("a click");
        }
        let mut p: windows_sys::Win32::Foundation::POINT = std::mem::zeroed();
        let far = (crate::ui::stitch::STOP_MOVE * crate::scale_at(cx, cy)).round() as i32;
        if windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) != 0 && ((p.x - cx).abs() > far || (p.y - cy).abs() > far) {
            return Some("the mouse moved");
        }
    }
    None
}

/// The page under the area and the user, for `hand::auto`, on the capture's own thread.
struct Wheel {
    area: (i32, i32, i32, i32),
}

impl hand::Pager for Wheel {
    fn wheel(&mut self, notches: i32) {
        // The wheel goes to the window under the pointer, so the pointer is put back over the
        // page every time.
        let (l, t, w, h) = self.area;
        unsafe {
            SetCursorPos(l + w / 2, t + h / 2);
        }
        wheel(notches);
    }

    fn wait(&mut self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    fn grab(&mut self) -> Option<Vec<u8>> {
        let (l, t, w, h) = self.area;
        capture_rect(l, t, w, h, false).map(|shot| shot.px)
    }

    fn stops(&mut self) -> Option<&'static str> {
        let (l, t, w, h) = self.area;
        user_stops(l + w / 2, t + h / 2)
    }

    fn log(&mut self, line: &str) {
        log(line);
    }
}

fn run(l: i32, t: i32, w: i32, h: i32, scale: f32) -> Option<Image> {
    let (wu, hu) = (w as usize, h as usize);
    // Let the overlay leave the screen, then park the pointer over the page: the wheel goes to
    // the window under it.
    std::thread::sleep(Duration::from_millis(300));
    unsafe {
        SetCursorPos(l + w / 2, t + h / 2);
    }
    std::thread::sleep(Duration::from_millis(120));

    let max_rows = ((MAX_HEIGHT * scale as f64) as usize).min(MAX_BYTES / (wu * 4));
    // The pictures are joined by the code that joins them when the page is scrolled by hand
    // (ui/hand.rs `Joiner`): the bottom edge of the area (a window's rounded corners, a bar
    // that stays at the bottom) is kept back while the page moves and added once, at the very
    // end; what stands still at the sides shows once, at the top.
    let page = hand::auto(&mut Wheel { area: (l, t, w, h) }, wu, hu, scale, max_rows, MAX_STEPS)?;
    PART.store(page.part, Ordering::SeqCst);
    CUT.store(page.cut, Ordering::SeqCst);
    STOPPED.store(page.stopped, Ordering::SeqCst);
    Some(Image { w: w as u32, h: page.rows as u32, px: page.px })
}


// ------------------------------------------------------------------ scrolled by hand

/// How scrolling by hand is to end: 0 while it runs, 1 done (a click, Enter), 2 cancelled (Esc).
static HAND_END: AtomicU8 = AtomicU8::new(0);
/// How tall the joined picture is so far, for the control.
static HAND_ROWS: AtomicUsize = AtomicUsize::new(0);
/// What the control is to say: 0 the height, 1 not lined up, 2 at the height limit, 3 the
/// first picture of the page is not taken yet.
static HAND_STATE: AtomicU8 = AtomicU8::new(0);
/// When the control last drew (`ms_now`): as long as it does, the user can end the capture.
static HAND_BEAT: AtomicU64 = AtomicU64::new(0);
/// When the mouse or the keys last did something that may move the page (`ms_now`).
static HAND_ACT: AtomicU64 = AtomicU64::new(0);
/// A control that cannot be left out of the picture and stands over the area: whether the
/// capture wants it off the screen for a look, and whether it is.
static HAND_AWAY: AtomicBool = AtomicBool::new(false);
static HAND_GONE: AtomicBool = AtomicBool::new(false);
/// Marks what this program itself sends to the mouse, so that its own watch lets it through.
const OURS: usize = 0x534b_5948;
const T_HAND: usize = 1;
/// The capture ends by itself when the control has not drawn for this long (ms): whatever
/// could end it is gone.
const OWNER_MS: u64 = 3000;
/// For how long after the mouse or the keys last moved the page it is taken to be moving (ms).
const QUIET_MS: u64 = 700;

/// The control beside the area and the watch on the mouse and the keys, on the main thread.
struct Hand {
    pane: super::count::Pane,
    pos: (i32, i32),
    spot: Spot,
    scale: f32,
    since: Instant,
    /// What it shows now: what it says and how lit Done is (in hundredths).
    drawn: Option<(Says, u8)>,
    /// How lit Done is, eased in 90 ms and out in 120 (`anim::HOVER_IN`, `HOVER_OUT`), and
    /// when that was last worked out.
    hot: f32,
    last: Instant,
    lost_since: Option<Instant>,
    ended: Option<Instant>,
    mouse: HHOOK,
    keys: HHOOK,
    clicks: Clicks,
    kb: Keys,
    /// Enter and Esc as the keyboard itself tells them when asked, should the watch on the
    /// keys ever be taken away by the system: what they mean, and whether each was down.
    asked: Keys,
    was_down: [bool; 2],
}

thread_local! {
    static HAND: RefCell<Option<Hand>> = const { RefCell::new(None) };
}

fn key_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

/// The time in ms, from the first time it is asked for.
fn ms_now() -> u64 {
    static BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    crate::ui::anim::since(*BASE.get_or_init(crate::ui::anim::now)).as_millis() as u64
}

/// Whether the control's window is left out of what is captured. It is asked for once more
/// here, where the answer is looked at, and read back; before Windows 10 2004 it cannot be
/// (asking blackens the window in the picture instead: there it is taken back).
fn left_out(hwnd: HWND) -> bool {
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW) -> i32;
    }
    unsafe {
        let mut v: windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW = zeroed();
        v.dwOSVersionInfoSize = size_of::<windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW>() as u32;
        let build = if RtlGetVersion(&mut v) == 0 { v.dwBuildNumber } else { 0 };
        let mut has = 0u32;
        let ok = super::menucap::leaves_out_of_captures(build)
            && SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) != 0
            && GetWindowDisplayAffinity(hwnd, &mut has) != 0
            && has == WDA_EXCLUDEFROMCAPTURE;
        if !ok {
            SetWindowDisplayAffinity(hwnd, WDA_NONE);
        }
        ok
    }
}

/// Getting scrolling by hand going: what it needs is got piece by piece (`hand::set_up`),
/// and only with all of it there is the capture launched.
trait Start: hand::Setup {
    fn launch(&mut self);
}

/// Begins scrolling by hand, if nothing else is being captured. None: something is. Else
/// whether it began, or what could not be had: then everything got until there was given
/// back, nothing was launched, and nothing is being captured.
fn start_with(s: &mut impl Start) -> Option<Result<(), Need>> {
    if ACTIVE.swap(true, Ordering::SeqCst) {
        return None;
    }
    for flag in [&CUT, &PART, &STOPPED, &HAND_AWAY, &HAND_GONE] {
        flag.store(false, Ordering::SeqCst);
    }
    HAND_END.store(0, Ordering::SeqCst);
    HAND_STATE.store(3, Ordering::SeqCst);
    let got = hand::set_up(s);
    match got {
        Ok(()) => s.launch(),
        Err(_) => ACTIVE.store(false, Ordering::SeqCst),
    }
    Some(got)
}

/// What scrolling by hand needs, on this system, while it is being got.
struct Parts {
    area: (i32, i32, i32, i32),
    scale: f32,
    pane: Option<super::count::Pane>,
    pos: (i32, i32),
    spot: Spot,
    since: Instant,
    mouse: HHOOK,
    keys: HHOOK,
}

impl hand::Setup for Parts {
    fn get(&mut self, need: Need) -> bool {
        unsafe {
            let hwnd = self.pane.as_ref().map(|p| p.hwnd).unwrap_or(null_mut());
            let hinst = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null_mut());
            match need {
                Need::Window => {
                    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST};
                    // (the mouse goes through the control: the wheel over it still scrolls
                    // the page, and a click on Done is a click anywhere)
                    let pane = super::count::Pane::new(true);
                    if pane.hwnd.is_null() {
                        return false;
                    }
                    let (l, t, r, b) = self.area;
                    let rc = windows_sys::Win32::Foundation::RECT { left: l, top: t, right: r, bottom: b };
                    let mut mi: MONITORINFO = zeroed();
                    mi.cbSize = size_of::<MONITORINFO>() as u32;
                    GetMonitorInfoW(MonitorFromRect(&rc, MONITOR_DEFAULTTONEAREST), &mut mi);
                    let m = mi.rcMonitor;
                    let (ww, wh) = hand::size(self.scale);
                    // (a control that would be in the picture never stands in the area)
                    let (x, y, spot) = hand::place(self.area, (m.left, m.top, m.right, m.bottom), ww, wh, left_out(pane.hwnd));
                    (self.pos, self.spot) = ((x, y), spot);
                    self.pane = Some(pane);
                    true
                }
                Need::Surface => {
                    // (its first picture: "Preparing…", still see-through, on its way in)
                    let (s, (ww, wh)) = (self.scale, hand::size(self.scale));
                    let (alpha, dy) = hand::arrive(0.0, s, crate::ui::anim::reduced());
                    let mut drawn = false;
                    if let Some(pane) = self.pane.as_mut() {
                        pane.show(self.pos.0, self.pos.1 + dy, ww, wh, alpha, |buf| {
                            hand::render(buf, ww, wh, s, Says::Preparing, false);
                            drawn = true;
                        });
                    }
                    self.since = crate::ui::anim::now();
                    drawn
                }
                Need::Timer => SetTimer(hwnd, T_HAND, 8, Some(hand_tick)) != 0,
                Need::Mouse => {
                    self.mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), hinst, 0);
                    !self.mouse.is_null()
                }
                Need::Keys => {
                    self.keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), hinst, 0);
                    !self.keys.is_null()
                }
            }
        }
    }

    fn free(&mut self, need: Need) {
        unsafe {
            match need {
                // (the window goes with its picture)
                Need::Window => self.pane = None,
                Need::Surface => {}
                Need::Timer => {
                    if let Some(pane) = &self.pane {
                        KillTimer(pane.hwnd, T_HAND);
                    }
                }
                Need::Mouse => {
                    UnhookWindowsHookEx(std::mem::replace(&mut self.mouse, null_mut()));
                }
                Need::Keys => {
                    UnhookWindowsHookEx(std::mem::replace(&mut self.keys, null_mut()));
                }
            }
        }
    }
}

impl Start for Parts {
    fn launch(&mut self) {
        let Some(pane) = self.pane.take() else { return };
        let (l, t, r, b) = self.area;
        let (w, h, scale) = (r - l, b - t, self.scale);
        HAND_ROWS.store(h as usize, Ordering::SeqCst);
        HAND_BEAT.store(ms_now(), Ordering::SeqCst);
        HAND_ACT.store(ms_now(), Ordering::SeqCst);
        // (the Enter or the click that chose "By hand" may still be down)
        let down = [key_down(VK_RETURN), key_down(VK_ESCAPE)];
        let hand = Hand {
            pane,
            pos: self.pos,
            spot: self.spot,
            scale,
            since: self.since,
            drawn: Some((Says::Preparing, 0)),
            hot: 0.0,
            last: Instant::now(),
            lost_since: None,
            ended: None,
            mouse: std::mem::replace(&mut self.mouse, null_mut()),
            keys: std::mem::replace(&mut self.keys, null_mut()),
            clicks: Clicks::default(),
            kb: Keys::new(down[0], down[1]),
            asked: Keys::new(down[0], down[1]),
            was_down: down,
        };
        HAND.with(|c| *c.borrow_mut() = Some(hand));
        let (tray, shy) = (crate::tray_hwnd() as isize, self.spot == Spot::Aside);
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let max_rows = ((MAX_HEIGHT * scale as f64) as usize).min(MAX_BYTES / (w as usize * 4));
            let mut rig = Live { area: (l, t, w, h), shy, away: false };
            let done = match hand::session(&mut rig, w as usize, h as usize, scale, max_rows) {
                Outcome::Page { px, rows, part, cut } => {
                    // (at the height limit, or it ends before the user's last look: a part)
                    CUT.store(cut, Ordering::SeqCst);
                    PART.store(part, Ordering::SeqCst);
                    let img = Image { w: w as u32, h: rows as u32, px };
                    log(&format!("scroll by hand: {} x {} px in {:.1} s{}", img.w, img.h, t0.elapsed().as_secs_f64(), if part { " (a part)" } else { "" }));
                    let png = output::encode_png(&img);
                    Some(Done { img, png })
                }
                Outcome::Cancelled => {
                    log("scroll by hand: cancelled");
                    None
                }
                Outcome::Failed => {
                    log("scroll by hand: no first picture of the page");
                    None
                }
            };
            *RESULT.lock().unwrap_or_else(|e| e.into_inner()) = done;
            unsafe {
                PostMessageW(tray as HWND, WM_SCROLL_DONE, 0, 0);
            }
        });
    }
}

/// Starts a whole page scrolled by the user, of the rectangle (screen coordinates).
pub fn start_hand(l: i32, t: i32, r: i32, b: i32) {
    hush_tail();
    let (w, h) = (r - l, b - t);
    if w < 60 || h < 120 {
        crate::notify("Skyshot", "Select a taller area of the page to scroll through.");
        return;
    }
    let mut parts = Parts {
        area: (l, t, r, b),
        scale: crate::scale_at(l + w / 2, t + h / 2),
        pane: None,
        pos: (0, 0),
        spot: Spot::Below,
        since: crate::ui::anim::now(),
        mouse: null_mut(),
        keys: null_mut(),
    };
    // (without its control, its clock or its watch on the mouse and the keys there would be
    // no way to end it: then it does not begin, and says so)
    if let Some(Err(need)) = start_with(&mut parts) {
        log(&format!("scroll by hand: not begun, {} could not be had", ["the window", "its picture", "the clock", "the watch on the mouse", "the watch on the keys"][need as usize]));
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Couldn't start By hand", "Nothing was captured. Please try again.");
    }
}

/// The screen and the user, for `hand::session`, on the capture's own thread.
struct Live {
    area: (i32, i32, i32, i32),
    /// The control stands over the area and would be in the picture: it leaves the screen
    /// for every look, and whether it has.
    shy: bool,
    away: bool,
}

impl hand::Rig for Live {
    fn now(&mut self) -> u64 {
        ms_now()
    }

    fn wait(&mut self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    /// What was just taken off the screen (the overlay) is gone from it with the next frame
    /// put together: two of them, since the first may have been under way already.
    fn clear(&mut self) -> bool {
        unsafe {
            if DwmFlush() < 0 || DwmFlush() < 0 {
                // (nothing puts the screen together: a moment instead)
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        true
    }

    fn grab(&mut self) -> Option<Vec<u8>> {
        if self.shy && !self.away {
            // (the control steps aside, and the screen is put together without it)
            HAND_AWAY.store(true, Ordering::SeqCst);
            let asked = crate::ui::anim::now();
            while !HAND_GONE.load(Ordering::SeqCst) && crate::ui::anim::since(asked).as_millis() < 250 {
                std::thread::sleep(Duration::from_millis(2));
            }
            self.clear();
            self.away = true;
        }
        let (l, t, w, h) = self.area;
        capture_rect(l, t, w, h, false).map(|shot| shot.px)
    }

    fn end(&mut self) -> Option<End> {
        match HAND_END.load(Ordering::SeqCst) {
            0 => None,
            1 => Some(End::Done),
            _ => Some(End::Cancel),
        }
    }

    fn owned(&mut self) -> bool {
        ms_now().saturating_sub(HAND_BEAT.load(Ordering::SeqCst)) < OWNER_MS
    }

    fn tell(&mut self, says: Says) {
        HAND_STATE.store(
            match says {
                Says::Height(rows) => {
                    HAND_ROWS.store(rows, Ordering::SeqCst);
                    0
                }
                Says::Lost => 1,
                Says::Full => 2,
                _ => 3,
            },
            Ordering::SeqCst,
        );
    }

    /// A control that left the screen for the looks comes back while the page rests: nothing
    /// is looked at then, until the mouse or the keys do something again (and now and then
    /// all the same, should the page move by itself).
    fn rest(&mut self, still: bool) {
        let quiet = || ms_now().saturating_sub(HAND_ACT.load(Ordering::SeqCst)) >= QUIET_MS;
        if !self.shy || !still || !quiet() {
            return;
        }
        HAND_AWAY.store(false, Ordering::SeqCst);
        self.away = false;
        let began = crate::ui::anim::now();
        while HAND_END.load(Ordering::SeqCst) == 0 && quiet() && crate::ui::anim::since(began).as_millis() < 2000 && self.owned() {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Ends scrolling by hand (once).
fn hand_end(end: End) {
    let _ = HAND_END.compare_exchange(0, if end == End::Done { 1 } else { 2 }, Ordering::SeqCst, Ordering::SeqCst);
}

/// One frame of the control: what it says now, whether Done is pointed at, and its way in.
fn hand_frame() {
    HAND.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return };
        let Some(hd) = g.as_mut() else { return };
        // (it is alive: the capture ends by itself when this stops coming)
        HAND_BEAT.store(ms_now(), Ordering::SeqCst);
        // Enter and Esc as the keyboard tells them when asked: the watch on the keys takes
        // them first while it is there, and this ends it should the system have taken the
        // watch away.
        if HAND_END.load(Ordering::SeqCst) == 0 {
            let mods = key_down(VK_CONTROL) || key_down(VK_MENU) || key_down(VK_LWIN) || key_down(VK_RWIN);
            for (k, vk) in [VK_RETURN, VK_ESCAPE].into_iter().enumerate() {
                let down = key_down(vk);
                if down != std::mem::replace(&mut hd.was_down[k], down) {
                    if let (_, Some(end)) = hd.asked.key(k == 1, down, mods) {
                        hand_end(end);
                    }
                }
            }
        }
        let end = HAND_END.load(Ordering::SeqCst);
        if end != 0 && hd.ended.is_none() {
            hd.ended = Some(crate::ui::anim::now());
            // (the click that ended it is over: the mouse is the page's again)
            unsafe {
                UnhookWindowsHookEx(std::mem::replace(&mut hd.mouse, null_mut()));
            }
        }
        // (and the keys, once the Enter or Esc that ended it has had time to be let go: its
        // release is kept from the page too)
        if !hd.keys.is_null() && hd.ended.map(|e| crate::ui::anim::since(e).as_millis() > 400).unwrap_or(false) {
            unsafe {
                UnhookWindowsHookEx(std::mem::replace(&mut hd.keys, null_mut()));
            }
        }
        if end == 2 {
            hd.pane.hide();
            return;
        }
        // (a control that would be in the picture is off the screen while the area is looked at)
        let away = !hand::shows(hd.spot, HAND_AWAY.load(Ordering::SeqCst));
        if away {
            hd.pane.hide();
            hd.drawn = None;
        }
        HAND_GONE.store(away, Ordering::SeqCst);
        if away {
            return;
        }
        // (not lined up for a moment is nothing: the page is on its way)
        let state = HAND_STATE.load(Ordering::SeqCst);
        if state != 1 {
            hd.lost_since = None;
        } else if hd.lost_since.is_none() {
            hd.lost_since = Some(crate::ui::anim::now());
        }
        let says = if end == 1 {
            Says::Saving
        } else if state == 3 {
            Says::Preparing
        } else if state == 2 {
            Says::Full
        } else if hd.lost_since.map(|s| crate::ui::anim::since(s).as_secs_f32() > 0.7).unwrap_or(false) {
            Says::Lost
        } else {
            Says::Height(HAND_ROWS.load(Ordering::SeqCst))
        };
        let (s, (ww, wh)) = (hd.scale, hand::size(hd.scale));
        let mut pt = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut pt);
        }
        let hover = end == 0 && hand::on_done(pt.x - hd.pos.0, pt.y - hd.pos.1, s);
        // (Done lights up and goes out eased, on this frame clock; the words change at once)
        let dt = hd.last.elapsed().as_secs_f32().min(0.05);
        hd.last = Instant::now();
        let (want, time) = if hover { (1.0, crate::ui::anim::HOVER_IN) } else { (0.0, crate::ui::anim::HOVER_OUT) };
        crate::ui::anim::approach(&mut hd.hot, want, dt, time);
        let lit = (hd.hot * 100.0).round() as u8;
        let age = crate::ui::anim::since(hd.since).as_secs_f32();
        let arriving = age < hand::ARRIVE + 0.05;
        if hd.drawn == Some((says, lit)) && !arriving {
            return;
        }
        let fresh = hd.drawn != Some((says, lit));
        hd.drawn = Some((says, lit));
        let (alpha, dy) = hand::arrive(age, s, crate::ui::anim::reduced());
        let hot = hd.hot;
        hd.pane.show(hd.pos.0, hd.pos.1 + dy, ww, wh, alpha, |buf| {
            // (on its way in only its place and its strength change)
            if fresh {
                hand::render_with(buf, ww, wh, s, says, hot);
            }
        });
    });
}

unsafe extern "system" fn hand_tick(_: HWND, _: u32, _: usize, _: u32) {
    hand_frame();
}

/// Scrolling by hand is over: the control and the watch go. Whether there was one. The
/// control of a page that was put together (Done, not Esc) fades out over `hand::LEAVE` as the
/// card comes in, as the recording's does: its last picture, "Saving…", only fading; the page is
/// taken already, and nothing is looked at with it on (`hush_tail`, before every capture). At
/// once with less motion, or when it was off the screen.
fn hand_close() -> bool {
    let Some(hd) = HAND.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) else { return false };
    unsafe {
        for hook in [hd.mouse, hd.keys] {
            if !hook.is_null() {
                UnhookWindowsHookEx(hook);
            }
        }
        if !hd.pane.hwnd.is_null() {
            KillTimer(hd.pane.hwnd, T_HAND);
        }
    }
    let done = HAND_END.load(Ordering::SeqCst) == 1;
    let from = hand::arrive(crate::ui::anim::since(hd.since).as_secs_f32(), hd.scale, crate::ui::anim::reduced()).0;
    if done && hd.pane.is_shown() && hand::leave(0.0, crate::ui::anim::reduced()).is_some() {
        hush_tail();
        let hwnd = hd.pane.hwnd;
        TAIL.with(|t| *t.borrow_mut() = Some(Tail { pane: hd.pane, pos: hd.pos, from, t0: Instant::now() }));
        unsafe {
            SetTimer(hwnd, T_HAND, 8, Some(tail_tick));
        }
    }
    true
}

/// The control of a page put together, on its way out (`hand_close`).
struct Tail {
    pane: super::count::Pane,
    pos: (i32, i32),
    from: u8,
    t0: Instant,
}

thread_local! {
    static TAIL: RefCell<Option<Tail>> = const { RefCell::new(None) };
}

unsafe extern "system" fn tail_tick(_: HWND, _: u32, _: usize, _: u32) {
    let going = TAIL.with(|t| {
        let Ok(g) = t.try_borrow() else { return true };
        let Some(tl) = g.as_ref() else { return false };
        match hand::leave(tl.t0.elapsed().as_secs_f32(), crate::ui::anim::reduced()) {
            Some(a) => {
                tl.pane.fade(tl.pos.0, tl.pos.1, (a as u32 * tl.from as u32 / 255) as u8);
                true
            }
            None => false,
        }
    });
    if !going {
        hush_tail();
    }
}

/// The control still on its way out goes at once (a capture is about to look at the screen, or
/// another page begins). Whether there was one.
pub fn hush_tail() -> bool {
    let Some(tl) = TAIL.with(|t| t.try_borrow_mut().ok().and_then(|mut g| g.take())) else { return false };
    unsafe {
        KillTimer(tl.pane.hwnd, T_HAND);
    }
    // (the window goes with it)
    drop(tl);
    true
}

/// Presses the left button for the page at (px, py) and brings the pointer back to (x, y):
/// a press that was held back turned out to begin a drag.
fn press_at(px: i32, py: i32, x: i32, y: i32) {
    unsafe {
        let (vx, vy) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (vw, vh) = (GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2), GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2));
        let at = |x: i32, y: i32, flags: u32| {
            let mut input: INPUT = zeroed();
            input.r#type = INPUT_MOUSE;
            let (dx, dy) = (((x - vx) as i64 * 65535 / (vw - 1) as i64) as i32, ((y - vy) as i64 * 65535 / (vh - 1) as i64) as i32);
            input.Anonymous.mi = MOUSEINPUT { dx, dy, mouseData: 0, dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | flags, time: 0, dwExtraInfo: OURS };
            input
        };
        let inputs = [at(px, py, MOUSEEVENTF_LEFTDOWN), at(x, y, 0)];
        SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
}

/// The mouse, seen before the page sees it: a click ends the capture and is kept from the
/// page; a drag and everything else (the wheel, the other buttons) are the page's. Only the
/// wheel is kept from the page for the moment until its first picture is taken.
unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && HAND_END.load(Ordering::SeqCst) == 0 {
        let m = &*(lp as *const MSLLHOOKSTRUCT);
        if m.dwExtraInfo != OURS {
            let pass = HAND.with(|c| {
                let mut g = c.try_borrow_mut().ok()?;
                let hd = g.as_mut()?;
                // (what may move the page: all but the pointer merely passing over it)
                if wp as u32 != WM_MOUSEMOVE || hd.clicks.dragging() {
                    HAND_ACT.store(ms_now(), Ordering::SeqCst);
                }
                Some(match wp as u32 {
                    WM_LBUTTONDOWN => hd.clicks.down(m.pt.x, m.pt.y),
                    WM_MOUSEMOVE => hd.clicks.moved(m.pt.x, m.pt.y, (5.0 * hd.scale).round() as i32),
                    WM_LBUTTONUP => hd.clicks.up(),
                    WM_MOUSEWHEEL | WM_MOUSEHWHEEL => hd.clicks.wheel(HAND_STATE.load(Ordering::SeqCst) != 3),
                    _ => Pass::Through,
                })
            });
            match pass {
                Some(Pass::Swallow) => return 1,
                Some(Pass::Finish) => {
                    hand_end(End::Done);
                    return 1;
                }
                Some(Pass::Press(px, py)) => press_at(px, py, m.pt.x, m.pt.y),
                _ => {}
            }
        }
    }
    CallNextHookEx(null_mut(), code, wp, lp)
}

/// Enter and Esc, seen before the page sees them (the page keeps the keyboard, so that its
/// keys scroll it): Enter ends the capture, Esc cancels it, and neither reaches the page.
unsafe extern "system" fn key_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = &*(lp as *const KBDLLHOOKSTRUCT);
        HAND_ACT.store(ms_now(), Ordering::SeqCst);
        let esc = k.vkCode == VK_ESCAPE as u32;
        if esc || k.vkCode == VK_RETURN as u32 {
            let down = matches!(wp as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let mods = key_down(VK_CONTROL) || key_down(VK_MENU) || key_down(VK_LWIN) || key_down(VK_RWIN);
            let took = HAND.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(|hd| hd.kb.key(esc, down, mods))));
            if let Some((take, end)) = took {
                if let Some(end) = end {
                    hand_end(end);
                }
                if take {
                    return 1;
                }
            }
        }
    }
    CallNextHookEx(null_mut(), code, wp, lp)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What scrolling by hand needs, made up: `fails` is not to be had. What it holds, and
    /// whether the capture was launched.
    struct Shop {
        fails: Option<Need>,
        held: Vec<Need>,
        launched: bool,
    }

    impl hand::Setup for Shop {
        fn get(&mut self, need: Need) -> bool {
            let ok = self.fails != Some(need);
            if ok {
                self.held.push(need);
            }
            ok
        }
        fn free(&mut self, need: Need) {
            self.held.retain(|n| *n != need);
        }
    }

    impl Start for Shop {
        fn launch(&mut self) {
            self.launched = true;
        }
    }

    /// The page goes to the clipboard and to a file: every way each of them can come out.
    /// It is let go only once one of them took it; else its card keeps it, with Copy and Save,
    /// and says what failed. (Esc while scrolling by hand is apart: nothing is kept then.)
    #[test]
    fn a_page_neither_copied_nor_saved_stays_on_its_card() {
        use Filed::*;
        for part in [false, true] {
            for copied in [true, false] {
                for filed in [Written, Cancelled, NoDialog, Failed, Unavailable] {
                    let (card, note) = told(copied, filed, part);
                    let took = copied || filed == Written;
                    if !took {
                        let card = card.expect("the card keeps the page");
                        assert!(crate::ui::thumb::failed(card), "{filed:?}: {card} says it failed");
                        // (a cancelled save never says it was copied)
                        assert!(!card.contains("copied"));
                    }
                    if filed == Written {
                        assert_eq!(card, Some(if part { "Part saved" } else { "Page saved" }));
                    }
                    // (each failure is said once: by the card, a note, or both; the folder
                    // that cannot be made was said already)
                    assert!(took || card.is_some() || note.is_some());
                }
            }
            assert_eq!(told(true, Cancelled, part).0, Some(if part { "Part copied" } else { "Page copied" }));
            assert_eq!(told(false, Cancelled, part), (Some("Could not copy"), None));
            assert_eq!(told(false, Failed, part).0, Some("Could not save"));
            assert!(told(false, Failed, part).1.unwrap().contains("copied or saved"));
            // (copied, the page is on the clipboard and in the history: as it was)
            assert_eq!(told(true, Failed, part), (None, Some("The page was copied, but could not be saved.")));
        }
    }

    #[test]
    fn by_hand_does_not_begin_without_a_way_to_end_it() {
        // (nothing is captured while this runs: the made-up parts touch no screen)
        assert!(!active());
        for need in hand::NEEDS {
            let mut shop = Shop { fails: Some(need), held: vec![], launched: false };
            assert_eq!(start_with(&mut shop), Some(Err(need)));
            assert!(!shop.launched, "without {need:?} no capture is launched");
            assert!(shop.held.is_empty(), "without {need:?} no window, clock or watch is left behind");
            assert!(!active(), "and the next capture can begin");
        }
        // with everything there it begins, once
        let mut shop = Shop { fails: None, held: vec![], launched: false };
        assert_eq!(start_with(&mut shop), Some(Ok(())));
        assert!(shop.launched && shop.held == hand::NEEDS && active());
        assert_eq!(HAND_STATE.load(Ordering::SeqCst), 3, "it says Preparing until the first picture is taken");
        let mut again = Shop { fails: None, held: vec![], launched: false };
        assert_eq!(start_with(&mut again), None);
        assert!(!again.launched && again.held.is_empty(), "nothing is got while another capture runs");
        ACTIVE.store(false, Ordering::SeqCst);
    }
}
