//! The measuring test: every action of the program repeated many times, to find what it does
//! not give back (handles, GDI and USER objects, threads, memory), and then Skyshot at rest,
//! to find what wakes it needlessly.
//!
//! `SKYSHOT_TESTS=1 SKYSHOT_CONFIG_DIR=<a fresh folder> skyshot --selftest-repeat report.txt`
//! (`SKYSHOT_REPEAT_ROUNDS`, 100 if not given; `SKYSHOT_REPEAT_ONLY=name,name`: only those).
//!
//! It never touches the real screen nor the real clipboard: it starts itself again in a window
//! station of its own, which has its own desktop (nothing it shows is on the user's screen) and
//! its own clipboard, and every capture is of a made-up screen of 3840 x 2160
//! (`SKYSHOT_SELFTEST_SCREEN`, written for it). Its pictures are saved into the settings
//! folder, which is left to the caller to delete.

use super::weigh::{self, Weight};
use crate::config;
use crate::ui::overlay::Action;
use std::ffi::c_void;
use std::fmt::Write as _;
use std::mem::zeroed;
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[link(name = "user32")]
extern "system" {
    fn CreateWindowStationW(name: *const u16, flags: u32, access: u32, sa: *const c_void) -> *mut c_void;
    fn GetProcessWindowStation() -> *mut c_void;
    fn SetProcessWindowStation(h: *mut c_void) -> i32;
    fn CreateDesktopW(name: *const u16, device: *const u16, mode: *const c_void, flags: u32, access: u32, sa: *const c_void) -> *mut c_void;
    fn CloseDesktop(h: *mut c_void) -> i32;
    fn CloseWindowStation(h: *mut c_void) -> i32;
    fn GetUserObjectInformationW(h: *mut c_void, index: i32, info: *mut c_void, len: u32, needed: *mut u32) -> i32;
}

const INSIDE: &str = "SKYSHOT_REPEAT_INSIDE";

thread_local! {
    /// What went other than planned in the rounds of an action (said once each in the report).
    static NOTES: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
    /// How long things took, in ms, by what they were.
    static TIMES: std::cell::RefCell<Vec<(&'static str, f64)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Does `f`, and notes how long it took under `what`.
fn timed<T>(what: &'static str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let out = f();
    note_time(what, t.elapsed().as_secs_f64() * 1000.0);
    out
}

fn note_time(what: &'static str, ms: f64) {
    TIMES.with(|t| t.borrow_mut().push((what, ms)));
}
const W: u32 = 3840;
const H: u32 = 2160;

/// Started by hand: the same command again in a window station of its own, waited for.
/// Returns the exit code.
pub fn launch() -> i32 {
    use windows_sys::Win32::System::Threading::{CreateProcessW, GetExitCodeProcess, WaitForSingleObject, INFINITE, PROCESS_INFORMATION, STARTUPINFOW};
    let wide = crate::wide;
    unsafe {
        // (named by the system, as a user may make one)
        let ws = CreateWindowStationW(std::ptr::null(), 0, 0x37F /* WINSTA_ALL_ACCESS */, std::ptr::null());
        if ws.is_null() {
            eprintln!("no window station of its own could be made ({})", std::io::Error::last_os_error());
            return 2;
        }
        let mut buf = [0u16; 256];
        let mut needed = 0u32;
        GetUserObjectInformationW(ws, 2 /* UOI_NAME */, buf.as_mut_ptr() as *mut c_void, 512, &mut needed);
        let name = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
        let old = GetProcessWindowStation();
        SetProcessWindowStation(ws);
        let desk = CreateDesktopW(wide("Default").as_ptr(), std::ptr::null(), std::ptr::null(), 0, 0x10000000 /* GENERIC_ALL */, std::ptr::null());
        SetProcessWindowStation(old);
        if desk.is_null() {
            eprintln!("no desktop of its own could be made ({})", std::io::Error::last_os_error());
            CloseWindowStation(ws);
            return 2;
        }
        std::env::set_var(INSIDE, "1");
        let mut desktop = wide(&format!("{name}\\Default"));
        let mut si: STARTUPINFOW = zeroed();
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        si.lpDesktop = desktop.as_mut_ptr();
        let mut pi: PROCESS_INFORMATION = zeroed();
        let exe = std::env::current_exe().unwrap_or_default();
        let cmd: Vec<String> = std::env::args().skip(1).map(|a| format!("\"{a}\"")).collect();
        let mut line = wide(&format!("\"{}\" {}", exe.display(), cmd.join(" ")));
        let ok = CreateProcessW(std::ptr::null(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, 0, std::ptr::null(), std::ptr::null(), &si, &mut pi) != 0;
        let mut code = 2u32;
        if ok {
            WaitForSingleObject(pi.hProcess, INFINITE);
            GetExitCodeProcess(pi.hProcess, &mut code);
            CloseHandle(pi.hProcess);
            CloseHandle(pi.hThread);
        } else {
            eprintln!("it could not be started there");
        }
        CloseDesktop(desk);
        CloseWindowStation(ws);
        code as i32
    }
}

/// Whether this is the copy started in a window station of its own.
pub fn inside() -> bool {
    std::env::var_os(INSIDE).is_some()
}

/// Handles the window's messages for `ms` milliseconds (asleep while none come).
pub fn pump(ms: u64) {
    pump_with(|| false, ms, u32::MAX);
}

/// Handles messages until `done` (or `ms` milliseconds have gone); whether it was done.
pub fn pump_until(done: impl Fn() -> bool, ms: u64) -> bool {
    pump_with(done, ms, 15)
}

/// The same, looking at `done` at least every `look` milliseconds.
fn pump_with(done: impl Fn() -> bool, ms: u64, look: u32) -> bool {
    let until = Instant::now() + Duration::from_millis(ms);
    unsafe {
        loop {
            let mut msg: MSG = zeroed();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if done() {
                return true;
            }
            let now = Instant::now();
            if now >= until {
                return false;
            }
            let left = ((until - now).as_millis() as u32).clamp(1, look.max(1));
            MsgWaitForMultipleObjects(0, std::ptr::null(), 0, left, QS_ALLINPUT);
        }
    }
}

/// The made-up screen: something like windows and text, so that its pictures are packed as
/// a real screen's are (not a flat colour that packs to nothing).
fn screen_png(path: &std::path::Path) {
    let mut px = vec![0u8; (W * H * 4) as usize];
    let mut seed = 0x2545F491u32;
    for y in 0..H {
        for x in 0..W {
            let i = ((y * W + x) * 4) as usize;
            // (windows of colour, lines of "text" on them, a little noise)
            let (bx, by) = (x / 480, y / 270);
            let base = [(40 + bx * 23) as u8, (60 + by * 19) as u8, (90 + (bx + by) * 11) as u8];
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let text = (y % 24) < 12 && (x / 7 + y / 24 * 3) % 9 < 6 && (seed & 3) != 0;
            let v = if text { [20, 20, 24] } else { base };
            px[i..i + 4].copy_from_slice(&[v[0], v[1], v[2], 255]);
        }
    }
    let img = crate::output::Image { w: W, h: H, px };
    if let Some(d) = crate::output::encode_png(&img) {
        let _ = std::fs::write(path, d);
    }
}

/// A picture of w x h for the pins and the cards.
fn picture(w: u32, h: u32) -> crate::output::Image {
    let px = (0..w * h).flat_map(|p| [(p % 251) as u8, ((p / w) % 241) as u8, 160, 255]).collect();
    crate::output::Image { w, h, px }
}

fn find(class: &str) -> HWND {
    unsafe { FindWindowW(crate::wide(class).as_ptr(), std::ptr::null()) }
}

fn key(hwnd: HWND, vk: u16) {
    unsafe {
        SendMessageW(hwnd, WM_KEYDOWN, vk as WPARAM, 0);
    }
}

fn drag(hwnd: HWND, l: i32, t: i32, r: i32, b: i32) {
    let lp = |x: i32, y: i32| ((y as u32) << 16 | (x as u32 & 0xffff)) as LPARAM;
    unsafe {
        SendMessageW(hwnd, WM_MOUSEMOVE, 0, lp(l, t));
        SendMessageW(hwnd, WM_LBUTTONDOWN, 1, lp(l, t));
        for k in 1..=8 {
            SendMessageW(hwnd, WM_MOUSEMOVE, 1, lp(l + (r - l) * k / 8, t + (b - t) * k / 8));
        }
        SendMessageW(hwnd, WM_LBUTTONUP, 0, lp(r, b));
    }
}

/// The overlay opened over the made-up screen, an area dragged out on it and its menu let
/// open (the toolbar or the ring, as the settings say); false when it did not open.
fn overlay_with_area(area: (i32, i32, i32, i32)) -> bool {
    timed("overlay opened (with the made-up screen read from its PNG)", || super::overlay::open(false));
    let Some(hwnd) = super::overlay::test_window() else { return false };
    pump(30);
    drag(hwnd, area.0, area.1, area.2, area.3);
    // (the menu grows in)
    pump(450);
    true
}

fn overlay_gone() -> bool {
    !super::overlay::is_open()
}

/// One round of each action.
fn actions() -> Vec<(&'static str, Box<dyn Fn()>)> {
    let small = (900, 500, 1700, 1000);
    let whole = (0, 0, W as i32, H as i32);
    vec![
        (
            "overlay with the toolbar, opened and cancelled",
            Box::new(move || {
                config::update(|c| c.capture_menu = 0);
                if overlay_with_area(small) {
                    cancel();
                }
            }),
        ),
        (
            "overlay with the ring, opened and cancelled",
            Box::new(move || {
                config::update(|c| c.capture_menu = 1);
                if overlay_with_area(small) {
                    cancel();
                }
                config::update(|c| c.capture_menu = 0);
            }),
        ),
        (
            "capture copied (the whole 4K screen), its card flying in",
            Box::new(move || {
                if overlay_with_area(whole) {
                    timed("Copy of the whole 4K screen (until the overlay is closed)", || super::overlay::test_perform(Action::Copy));
                    if !pump_until(overlay_gone, 2000) {
                        NOTES.with(|n| n.borrow_mut().push("Copy left the overlay open"));
                        cancel();
                    }
                }
                // (the card flies in, then goes)
                pump(700);
                super::thumb::close();
                pump(50);
            }),
        ),
        (
            "phases of a copy of the whole 4K screen, each at its most (MB above where it began)",
            Box::new(move || {
                let base = weigh::private_kb() as f64;
                let (open, ok) = weigh::peak_during(|| overlay_with_area(whole));
                note_time("phase: overlay opened with the whole screen chosen", (open as f64 - base) / 1024.0);
                if ok {
                    let (copy, ()) = weigh::peak_during(|| super::overlay::test_perform(Action::Copy));
                    note_time("phase: Copy, until the overlay is closed", (copy as f64 - base) / 1024.0);
                    let (after, _) = weigh::peak_during(|| pump_until(overlay_gone, 2000));
                    note_time("phase: the overlay going", (after as f64 - base) / 1024.0);
                }
                let (card, ()) = weigh::peak_during(|| pump(700));
                note_time("phase: the card flying in, the history packing", (card as f64 - base) / 1024.0);
                super::thumb::close();
                pump(50);
            }),
        ),
        (
            "capture saved, its card",
            Box::new(move || {
                if overlay_with_area(small) {
                    timed("Save of an area (until the overlay is closed)", || super::overlay::test_perform(Action::Save));
                    if !pump_until(overlay_gone, 2000) {
                        NOTES.with(|n| n.borrow_mut().push("Save left the overlay open"));
                        cancel();
                    }
                }
                pump(700);
                super::thumb::close();
                pump(50);
            }),
        ),
        (
            "capture pinned, the pin closed",
            Box::new(move || {
                if overlay_with_area(small) {
                    super::overlay::test_perform(Action::Pin);
                    if !pump_until(overlay_gone, 2000) {
                        NOTES.with(|n| n.borrow_mut().push("Pin left the overlay open"));
                        cancel();
                    }
                }
                pump(400);
                close_pins();
            }),
        ),
        (
            "card with its flight (a picture of 1600 x 900)",
            Box::new(|| {
                super::thumb::fly_from(400, 300, 1600, 900);
                timed("card shown", || super::thumb::show("Copied", picture(1600, 900)));
                pump(700);
                let (n, sum, max) = super::thumb::test_frames();
                if n > 0 {
                    note_time("card flight, a frame on average", (sum / n as f32) as f64);
                    note_time("card flight, its longest frame", max as f64);
                }
                super::thumb::close();
                pump(50);
            }),
        ),
        (
            "pin opened and closed",
            Box::new(|| {
                super::pin::open(picture(800, 500), 300, 300);
                pump(300);
                close_pins();
            }),
        ),
        (
            "history opened, searched and closed",
            Box::new(|| {
                timed("history opened", super::history::open);
                pump(250);
                let h = find("SkyshotHistory");
                if !h.is_null() {
                    for c in "test".chars() {
                        unsafe {
                            SendMessageW(h, WM_CHAR, c as WPARAM, 0);
                        }
                        pump(20);
                    }
                    pump(150);
                    key(h, 0x1B);
                    key(h, 0x1B);
                }
                pump_until(|| !super::history::is_open(), 1000);
                pump(200);
            }),
        ),
        (
            "Settings opened on Appearance, its live preview, closed",
            Box::new(|| {
                timed("Settings opened", || super::settings::open(Some(crate::ui::settings::LOOK_TAB)));
                pump(900);
                let h = find("SkyshotSettings");
                if !h.is_null() {
                    key(h, 0x1B);
                }
                pump_until(|| !super::settings::is_open(), 1000);
                pump(200);
            }),
        ),
        (
            "phases of Settings, each at its most (MB above where it began)",
            Box::new(|| {
                let base = weigh::private_kb() as f64;
                let (open, ()) = weigh::peak_during(|| super::settings::open(Some(crate::ui::settings::LOOK_TAB)));
                note_time("phase: Settings opened", (open as f64 - base) / 1024.0);
                for k in 0..6 {
                    let (p, ()) = weigh::peak_during(|| pump(150));
                    note_time(["phase: 0.15 s", "phase: 0.3 s", "phase: 0.45 s", "phase: 0.6 s", "phase: 0.75 s", "phase: 0.9 s"][k], (p as f64 - base) / 1024.0);
                }
                let h = find("SkyshotSettings");
                if !h.is_null() {
                    key(h, 0x1B);
                }
                pump_until(|| !super::settings::is_open(), 1000);
                pump(200);
                note_time("phase: closed", (weigh::private_kb() as f64 - base) / 1024.0);
            }),
        ),
        (
            "Devices opened and closed",
            Box::new(|| {
                timed("Devices opened", super::devices::open);
                pump(400);
                let h = find("SkyshotDevices");
                if !h.is_null() {
                    key(h, 0x1B);
                }
                pump_until(|| !super::devices::is_open(), 1000);
                pump(200);
            }),
        ),
        (
            "note shown and closed",
            Box::new(|| {
                crate::notify("Skyshot", "A note of the measuring test.");
                pump(400);
                super::toast::close();
                pump(50);
            }),
        ),
        (
            "sign by the pointer (the chip)",
            Box::new(|| {
                super::signal::chip_at("Copied", 800, 600);
                pump(1600);
            }),
        ),
        (
            "tray panel opened and closed",
            Box::new(|| {
                timed("tray panel opened", super::flyout::open);
                pump(400);
                super::flyout::close();
                pump(200);
            }),
        ),
        (
            "countdown of one second on an area, then cancelled",
            Box::new(move || {
                if overlay_with_area(small) && super::overlay::test_count(1) {
                    pump(1500);
                    cancel();
                }
            }),
        ),
        (
            "recording of a second (GIF), started and stopped",
            Box::new(|| {
                super::rec::start_from(200, 200, 840, 680, true, None);
                pump(1000);
                super::rec::stop();
                pump_until(|| !super::rec::active(), 5000);
                pump(300);
                super::thumb::close();
                super::toast::close();
                pump(50);
            }),
        ),
    ]
}

fn close_pins() {
    super::pin::test_close_all();
    pump(300);
}

/// Cancelled as Esc cancels it (once for each thing open on it: the ring, then the area), and
/// waited for; closed outright should it still be open, and said.
fn cancel() {
    for _ in 0..3 {
        let Some(h) = super::overlay::test_window() else { return };
        key(h, 0x1B);
        if pump_until(overlay_gone, 1200) {
            return;
        }
    }
    NOTES.with(|n| n.borrow_mut().push("the overlay did not close with Esc"));
    super::overlay::test_close();
    pump(100);
}

/// Inside its own window station: the actions, then the rest, written to `out`.
pub fn run(out: &str) {
    // (how long the start took: from the process being made to here, everything an ordinary
    // start does before its first message but the tray icon and the shortcuts)
    let started = super::since_started().unwrap_or(0);
    let rounds: usize = crate::test_env("SKYSHOT_REPEAT_ROUNDS").and_then(|v| v.parse().ok()).unwrap_or(100).max(3);
    let only: Option<Vec<String>> = crate::test_env("SKYSHOT_REPEAT_ONLY").map(|v| v.split(',').map(|s| s.trim().to_lowercase()).collect());
    let dir = config::dir();
    let screen = dir.join("made-up-screen.png");
    screen_png(&screen);
    std::env::set_var("SKYSHOT_SELFTEST_SCREEN", &screen);
    let bench = dir.join("bench.txt");
    std::env::set_var("SKYSHOT_BENCH", &bench);
    let shots = dir.join("shots");
    let _ = std::fs::create_dir_all(&shots);
    config::update(|c| {
        c.shots_dir = shots.to_string_lossy().to_string();
        c.videos_dir = shots.to_string_lossy().to_string();
        c.ask_save = false;
        c.toasts = true;
        c.capture_menu = 0;
    });
    let mut rep = String::new();
    let say = |rep: &mut String, line: String| {
        rep.push_str(&line);
        rep.push('\n');
        let _ = std::fs::write(out, &*rep);
    };
    // (settled: what started with it has started)
    pump(1500);
    say(&mut rep, format!("started in {started} ms; at the start: {}", weigh::now().line()));
    for (name, act) in actions() {
        if let Some(o) = &only {
            if !o.iter().any(|w| name.to_lowercase().contains(w)) {
                continue;
            }
        }
        // (the first round makes what is made once and kept: caches, classes, fonts)
        let before = weigh::private_kb();
        let t = Instant::now();
        let (peak, ()) = weigh::peak_during(&act);
        let first = t.elapsed();
        pump(300);
        let a = weigh::now();
        let t = Instant::now();
        let mut mid = Weight::default();
        for k in 1..rounds {
            act();
            if k == rounds / 2 {
                mid = weigh::now();
            }
        }
        let each = t.elapsed() / (rounds as u32 - 1);
        pump(1500);
        let b = weigh::now();
        let per = |x: f64, y: f64| (y - x) / (rounds - 1) as f64;
        say(
            &mut rep,
            format!(
                "{name} ({rounds} rounds, the first {:.0} ms, then {:.0} ms each)\n  the first:   {:.1} MB private at most, {:+.1} MB above where it began\n  after one:   {}\n  half way:    {}\n  after all:   {}\n  each round:  {:+.2} handles, {:+.2} GDI, {:+.2} USER, {:+.3} threads, {:+.1} KB private",
                first.as_secs_f64() * 1000.0,
                each.as_secs_f64() * 1000.0,
                peak as f64 / 1024.0,
                (peak as f64 - before as f64) / 1024.0,
                a.line(),
                mid.line(),
                b.line(),
                per(a.handles as f64, b.handles as f64),
                per(a.gdi as f64, b.gdi as f64),
                per(a.user as f64, b.user as f64),
                per(a.threads.len() as f64, b.threads.len() as f64),
                per(a.private_kb as f64, b.private_kb as f64),
            ),
        );
        let mut times = TIMES.with(|t| std::mem::take(&mut *t.borrow_mut()));
        times.sort_by(|a, b| a.0.cmp(b.0).then(a.1.total_cmp(&b.1)));
        for what in times.iter().map(|t| t.0).collect::<std::collections::BTreeSet<_>>() {
            let v: Vec<f64> = times.iter().filter(|t| t.0 == what).map(|t| t.1).collect();
            say(&mut rep, format!("  time: {what}: median {:.2} ms, 90th {:.2} ms, at most {:.2} ms ({} times)", v[v.len() / 2], v[v.len() * 9 / 10], v[v.len() - 1], v.len()));
        }
        // (and what the overlay says of its opening and its frames: `SKYSHOT_BENCH`)
        if let Ok(b) = std::fs::read_to_string(&bench) {
            let mut frames: Vec<f64> = b.lines().filter_map(|l| l.strip_prefix("frame ")?.strip_suffix(" ms")?.parse().ok()).collect();
            frames.sort_by(|a, b| a.total_cmp(b));
            if !frames.is_empty() {
                say(&mut rep, format!("  overlay frames: {}, median {:.2} ms, 90th {:.2} ms, at most {:.2} ms", frames.len(), frames[frames.len() / 2], frames[frames.len() * 9 / 10], frames[frames.len() - 1]));
            }
            if let Some(l) = b.lines().filter(|l| l.contains("capture ")).nth(1) {
                say(&mut rep, format!("  overlay opening (a later one): {l}"));
            }
            let _ = std::fs::remove_file(&bench);
        }
        let mut notes = NOTES.with(|n| std::mem::take(&mut *n.borrow_mut()));
        notes.dedup();
        for n in notes {
            say(&mut rep, format!("  note: {n}"));
        }
        // (the saved pictures go, so that the folder does not fill up)
        if let Ok(rd) = std::fs::read_dir(&shots) {
            for e in rd.flatten() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    // At rest: who wakes, and how often. (Past the 30 s after which the helpers that draw
    // rows end, glass.rs; the messages that come meanwhile are counted, by window.)
    // (`SKYSHOT_REPEAT_REST`: seconds before the look, 90 if not given: what the last actions
    // left, the OCR engine for one, goes after 30 s, and the helpers that drew for it 30 s later)
    let rest: u64 = crate::test_env("SKYSHOT_REPEAT_REST").and_then(|v| v.parse().ok()).unwrap_or(90);
    let heard_before = census(rest * 1000);
    let a = weigh::now();
    let secs = 20.0;
    let heard = census((secs * 1000.0) as u64);
    let b = weigh::now();
    let pid = std::process::id();
    let mut line = format!("at rest for {secs} s: {}\n", b.line());
    for (id, rate) in weigh::wakes(&a, &b, secs) {
        let _ = writeln!(line, "  thread {id}: {rate:.2} wakes a second, started in {}", weigh::start_module(pid, id));
    }
    for (what, n) in heard {
        let _ = writeln!(line, "  message {what}: {n} times");
    }
    for (what, n) in heard_before {
        let _ = writeln!(line, "  (before the look) message {what}: {n} times");
    }
    say(&mut rep, line);
}

/// Handles messages for `ms` milliseconds, asleep while none come, and counts them by message
/// and the class of their window.
fn census(ms: u64) -> Vec<(String, u32)> {
    let mut seen: std::collections::BTreeMap<String, u32> = Default::default();
    let until = Instant::now() + Duration::from_millis(ms);
    unsafe {
        loop {
            let mut msg: MSG = zeroed();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                let mut class = [0u16; 64];
                let n = if msg.hwnd.is_null() { 0 } else { GetClassNameW(msg.hwnd, class.as_mut_ptr(), 64) as usize };
                let what = format!("{:#06x} to {}", msg.message, if n == 0 { "the thread".to_string() } else { String::from_utf16_lossy(&class[..n]) });
                *seen.entry(what).or_default() += 1;
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let now = Instant::now();
            if now >= until {
                break;
            }
            MsgWaitForMultipleObjects(0, std::ptr::null(), 0, (until - now).as_millis().max(1) as u32, QS_ALLINPUT);
        }
    }
    seen.into_iter().collect()
}
