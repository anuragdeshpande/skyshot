//! Skyshot on Windows: the tray icon, the global hotkeys, and what they start.

pub mod capture;
pub mod audio;
pub mod clip;
pub mod count;
pub mod devices;
pub mod fade;
pub mod film;
pub mod files;
pub mod history;
pub mod jump;
pub mod flyout;
pub mod layer;
pub mod menucap;
pub mod ocr;
pub mod oneocr;
pub mod overlay;
pub mod pick;
pub mod pin;
pub mod print;
pub mod printers;
pub mod quick;
pub mod rec;
#[cfg(feature = "measure")]
pub mod repeat;
pub mod scroll;
pub mod secret;
pub mod settings;
pub mod setup;
pub mod setupwin;
pub mod signal;
pub mod sound;
pub mod text;
pub mod thumb;
pub mod toast;
pub mod trim;
pub mod update;
#[cfg(any(test, feature = "measure"))]
pub mod weigh;
pub mod welcome;

use crate::{config, draw, icon, output};
use std::cell::Cell;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;

thread_local! {
    /// Asked to leave while a recording was under way: quit as soon as its file is written.
    static LEAVING: Cell<bool> = const { Cell::new(false) };
    /// The tray panel was open when the right button went down on the icon.
    static PANEL_WAS_OPEN: Cell<bool> = const { Cell::new(false) };
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

thread_local! {
    static TRAY: Cell<HWND> = const { Cell::new(null_mut()) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    static ICON: Cell<HICON> = const { Cell::new(null_mut()) };
    static ONESHOT: Cell<bool> = const { Cell::new(false) };
    static MUTEX: Cell<HANDLE> = const { Cell::new(null_mut()) };
}

/// The display scaling (1.0 = 100 %) of the monitor at a point on the screen.
pub fn scale_at(x: i32, y: i32) -> f32 {
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};
    unsafe {
        let (mut dx, mut dy) = (96u32, 96u32);
        let hm = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        if GetDpiForMonitor(hm, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) == 0 {
            dx as f32 / 96.0
        } else {
            GetDpiForSystem() as f32 / 96.0
        }
    }
}

/// Whether the Skyshot that is running already answers: its tray window is there (it may be
/// starting: looked for a few seconds) and takes a message within two seconds.
fn other_answers() -> bool {
    unsafe {
        let class = wide("SkyshotTray");
        for _ in 0..30 {
            let w = FindWindowW(class.as_ptr(), std::ptr::null());
            if !w.is_null() {
                let mut r = 0usize;
                return SendMessageTimeoutW(w, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, 2000, &mut r) != 0;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        false
    }
}

/// (Re)registers the global shortcuts from the settings. False when one is taken.
pub fn register_hotkeys() -> bool {
    unsafe {
        let hwnd = tray_hwnd();
        // (all let go first, then all taken: let go and taken one at a time, a shortcut that is
        // moving to keys another of Skyshot's own still held could not be taken)
        for id in 1..=config::HOTKEYS as i32 {
            UnregisterHotKey(hwnd, id);
        }
        let mut ok = true;
        // (a cleared shortcut takes no key, and is no failure)
        for (i, h) in config::hotkeys().iter().enumerate().filter(|(_, h)| !h.is_none()) {
            ok &= RegisterHotKey(hwnd, i as i32 + 1, h.mods | MOD_NOREPEAT, h.vk) != 0;
        }
        ok
    }
}

pub fn unregister_hotkeys() {
    unsafe {
        for id in 1..=config::HOTKEYS as i32 {
            UnregisterHotKey(tray_hwnd(), id);
        }
    }
}

/// "Ctrl+Shift+PrtSc"
pub fn hotkey_name(h: config::Hotkey) -> String {
    if h.is_none() {
        return crate::ui::panel::NO_KEY.to_string();
    }
    let mut s = String::new();
    for (bit, name) in [(2, "Ctrl+"), (4, "Shift+"), (1, "Alt+"), (8, "Win+")] {
        if h.mods & bit != 0 {
            s.push_str(name);
        }
    }
    let key = match h.vk {
        0x2C => "PrtSc".to_string(),
        0x70..=0x87 => format!("F{}", h.vk - 0x6F),
        0x30..=0x39 | 0x41..=0x5A => (h.vk as u8 as char).to_string(),
        vk => unsafe {
            let mut buf = [0u16; 32];
            let n = GetKeyNameTextW((MapVirtualKeyW(vk, 0) << 16) as i32, buf.as_mut_ptr(), 32);
            if n > 0 {
                String::from_utf16_lossy(&buf[..n as usize])
            } else {
                format!("Key {vk}")
            }
        },
    };
    s + &key
}

/// Whether this copy runs from an installed place (see setup.rs), or from its Microsoft Store
/// package (which Windows installed).
pub fn installed() -> bool {
    packaged() || setup::installed()
}

/// The Microsoft Store's name for Skyshot's package family, and its product there.
pub const STORE_FAMILY: &str = "Adaptiva.Skyshot-ScreenshotRecorder_qzgrxz4ym7ar0";
pub const STORE_ID: &str = "9PN854VZW66S";
/// The startup task the package declares (packaging/msix/AppxManifest.xml).
const STARTUP_TASK: &str = "SkyshotStartup";

/// Whether Skyshot runs from its Microsoft Store package. Then the Store updates it, Windows
/// removes it, and starting with Windows is the package's startup task, which Settings > Apps >
/// Startup turns on and off (a packaged app's own Run entry would never be read).
pub fn packaged() -> bool {
    static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *P.get_or_init(|| {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentPackageFullName(len: *mut u32, name: *mut u16) -> i32;
        }
        let mut len = 0u32;
        // (ERROR_INSUFFICIENT_BUFFER: there is a package; APPMODEL_ERROR_NO_PACKAGE: none)
        unsafe { GetCurrentPackageFullName(&mut len, null_mut()) == 122 }
    })
}

/// Opens a link, a Settings page (`ms-settings:`) or the Store (`ms-windows-store:`).
pub fn open_link(link: &str) {
    unsafe {
        ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(link).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
    }
}

/// The package's startup task as Windows keeps it: on unless the user (or a policy) turned it
/// off. (0 and 1: off, by the app or by the user; 2: on; 3: off by policy; 4: on by policy.
/// Before Windows has looked at it, the manifest's "on" holds.)
fn startup_task_on() -> bool {
    let key = format!(r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\{STORE_FAMILY}\{STARTUP_TASK}");
    let mut v = 0u32;
    let mut size = 4u32;
    let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, wide(&key).as_ptr(), wide("State").as_ptr(), RRF_RT_REG_DWORD, null_mut(), &mut v as *mut u32 as *mut _, &mut size) == 0 };
    !found || v == 2 || v == 4
}

/// The Install button of the tray panel: into Program Files, then carry on from there.
pub fn install() {
    if setup::install(false) {
        unsafe {
            DestroyWindow(tray_hwnd());
        }
    }
}

pub fn uninstall() {
    // (a Store copy is removed by Windows, under Installed apps)
    if packaged() {
        open_link("ms-settings:appsfeatures");
        return;
    }
    setup::uninstall();
}

/// Lets go of the single-instance lock, so that an installed copy can start while this one is
/// still on its way out.
pub fn release_instance_lock() {
    unsafe {
        let m = MUTEX.with(|c| c.replace(null_mut()));
        if !m.is_null() {
            CloseHandle(m);
        }
    }
}

/// Starting with Windows is the usual entry under the registry's Run key, the same as other
/// apps have, so Skyshot shows under "Startup apps" in Task Manager and Settings.
pub fn write_autostart(exe: &std::path::Path) -> bool {
    unsafe {
        let val = wide(&format!("\"{}\"", exe.display()));
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide("Skyshot").as_ptr(),
            REG_SZ,
            val.as_ptr() as *const _,
            (val.len() * 2) as u32,
        ) == 0
    }
}

fn run_entry() -> bool {
    unsafe {
        let mut size = 0u32;
        RegGetValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide("Skyshot").as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), &mut size) == 0
    }
}

/// How long Windows fades the chosen item of a menu out after the click, with room for the
/// frame that takes it off the screen (the fade itself is 350 ms); and how long `--capture`
/// waits at least with that fade switched off. Milliseconds since this process was started.
const MENU_FADE_MS: u64 = 420;
const MENU_PLAIN_MS: u64 = 220;

/// How long `--capture` still has to wait, `since` ms after it was started: until the fade of
/// the chosen item is over when Windows shows one (`fades`), else the short wait.
pub fn menu_wait_left(since: u64, fades: bool) -> u64 {
    (if fades { MENU_FADE_MS } else { MENU_PLAIN_MS }).saturating_sub(since)
}

/// Whether a menu's window is still on the screen ("#32768"; "SysFader" is the fading copy of
/// Explorer's own toolbar menus).
pub fn menu_shown() -> bool {
    unsafe {
        ["#32768", "SysFader"].iter().any(|c| {
            let m = FindWindowW(wide(c).as_ptr(), std::ptr::null());
            !m.is_null() && IsWindowVisible(m) != 0
        })
    }
}

/// Whether Windows fades the chosen item of a menu out after the click (both switches: all
/// effects, and this one. Not told: it fades, as Windows does unless it is switched off).
pub fn menu_fades() -> bool {
    let on = |what: u32| unsafe {
        let mut v: BOOL = 1;
        SystemParametersInfoW(what, 0, &mut v as *mut BOOL as *mut _, 0) == 0 || v != 0
    };
    on(SPI_GETUIEFFECTS) && on(SPI_GETSELECTIONFADE)
}

/// The message with which `--capture` hands over to the Skyshot that runs, and what that one
/// answers: an older Skyshot, which does not know the message, answers 0, and is asked the old
/// way. The message carries how long ago the `--capture` was started, ms.
fn menu_capture_msg() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *M.get_or_init(|| unsafe { RegisterWindowMessageW(wide("SkyshotMenuCapture").as_ptr()) })
}
const MENU_CAPTURE_TAKEN: usize = 0x5C5;

/// How long ago this process was started, ms (None: Windows would not say).
pub(crate) fn since_started() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    unsafe {
        let (mut made, mut end, mut kernel, mut user, mut now): (FILETIME, FILETIME, FILETIME, FILETIME, FILETIME) = zeroed();
        if GetProcessTimes(GetCurrentProcess(), &mut made, &mut end, &mut kernel, &mut user) == 0 {
            return None;
        }
        GetSystemTimeAsFileTime(&mut now);
        let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        // (in units of 100 ns; a clock set back meanwhile counts as no time gone)
        Some(t(now).saturating_sub(t(made)) / 10_000)
    }
}

/// Waits until the right-click menu that started `--capture` is off the screen (Explorer starts
/// the command while the menu still goes away, and the capture took it in).
///
/// Two things are waited for. The menu's window (class "#32768") can be asked after. The copy
/// of the chosen item that Windows fades out after the click cannot: the system draws it
/// itself, straight onto the screen, with no window behind it, so no search finds it ("SysFader"
/// is the window of Explorer's own toolbar menus, not of this one) and the capture took the
/// item in, half faded, although no window was left. That fade begins at the click, before
/// Explorer starts this process, and runs 350 ms: so it is over once this process is
/// `MENU_FADE_MS` old. Counting from the process's start, not from here, keeps the wait as short
/// as it can be: what starting up took is not waited for twice. With the fade switched off
/// (Performance Options, "Fade out menu items after clicking") only the short wait is left.
/// The shortcut and the tray never come here.
///
/// This is the wait all in one piece, with nothing listening to the mouse meanwhile: for an
/// older Skyshot that is still running, and should the listening window not come up. Otherwise
/// menucap.rs waits the same time, tick by tick, behind a window that takes the mouse.
pub fn wait_for_menu_gone() {
    use windows_sys::Win32::Graphics::Dwm::DwmFlush;
    unsafe {
        let began = std::time::Instant::now();
        let ms = |n: u64| std::thread::sleep(std::time::Duration::from_millis(n));
        // (at most about a second and a half, should a menu of another program stay open)
        for _ in 0..50 {
            if !menu_shown() {
                break;
            }
            ms(30);
        }
        let fades = menu_fades();
        // (the process's age not told: counted from here, which only waits longer)
        let since = since_started().unwrap_or(0).max(began.elapsed().as_millis() as u64);
        ms(menu_wait_left(since, fades));
        // What was just taken off the screen is gone from it with the next frame put together:
        // two of them, since the first may have been under way already.
        DwmFlush();
        DwmFlush();
    }
}

/// Where "Skyshot" (capture an area) is in the right-click menus (under HKEY_CURRENT_USER): of
/// the desktop, of the empty part of a folder in Explorer, and of the empty part of a drive.
/// All of them are put in and taken out together, by the one switch in Settings.
pub const MENU_KEYS: [&str; 3] = [
    "Software\\Classes\\DesktopBackground\\Shell\\SkyshotCapture",
    "Software\\Classes\\Directory\\Background\\shell\\SkyshotCapture",
    "Software\\Classes\\Drive\\Background\\shell\\SkyshotCapture",
];

/// What is written for one of `MENU_KEYS` and a program: each a key, the value's name (None:
/// the key's own value) and the value. The name shown, Skyshot's icon, and the command, which
/// is the program with `--capture`.
pub fn menu_entry(key: &str, exe: &str) -> [(String, Option<&'static str>, String); 3] {
    [
        (key.to_string(), None, "Skyshot".to_string()),
        (key.to_string(), Some("Icon"), format!("\"{exe}\",0")),
        (format!("{key}\\command"), None, format!("\"{exe}\" --capture")),
    ]
}

/// Puts "Skyshot" (capture an area), with Skyshot's icon, into the right-click menu of the desktop
/// and of the background of folders (on Windows 11 under "Show more options"), or takes it out
/// of all of them. (Not for the Store copy: its registry is its own, and Explorer would not see
/// it.) The name is kept from when only the desktop had the entry.
pub fn desktop_menu(on: bool) {
    unsafe {
        for key in MENU_KEYS {
            RegDeleteTreeW(HKEY_CURRENT_USER, wide(key).as_ptr());
        }
        if !on || packaged() {
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let exe = exe.display().to_string();
        for (key, name, val) in MENU_KEYS.iter().flat_map(|k| menu_entry(k, &exe)) {
            let v = wide(&val);
            let n = name.map(wide);
            RegSetKeyValueW(HKEY_CURRENT_USER, wide(&key).as_ptr(), n.as_ref().map(|n| n.as_ptr()).unwrap_or(std::ptr::null()), REG_SZ, v.as_ptr() as *const _, (v.len() * 2) as u32);
        }
    }
}

/// Whether the right-click entries are in this PC's registry now.
pub fn desktop_menu_here() -> bool {
    unsafe {
        let mut key: HKEY = null_mut();
        let there = RegOpenKeyExW(HKEY_CURRENT_USER, wide(MENU_KEYS[0]).as_ptr(), 0, KEY_READ, &mut key) == 0;
        if there {
            RegCloseKey(key);
        }
        there
    }
}

/// Whether the right-click entries are on, of a copy that is portable or not, with the
/// setting as it is kept and the entries on this PC or not. An ordinary copy goes by its
/// setting (and writes the entries again at each start, so that they follow the program). A
/// portable copy's settings travel with it, so it goes by this PC alone: carried to another
/// PC it writes nothing there until the switch is clicked there.
pub fn desktop_menu_wanted(portable: bool, setting: bool, here: bool) -> bool {
    if portable { here } else { setting }
}

/// The same for this copy, as its switch shows it.
pub fn desktop_menu_on() -> bool {
    let portable = config::portable().is_some();
    desktop_menu_wanted(portable, config::get().desktop_menu, portable && desktop_menu_here())
}

/// The switch of the right-click entries is clicked. (A portable copy keeps no word of it in
/// its settings: see `desktop_menu_wanted`.)
pub fn toggle_desktop_menu() {
    let on = !desktop_menu_on();
    if config::portable().is_none() {
        config::update(|c| c.desktop_menu = on);
    }
    desktop_menu(on);
}

pub fn remove_run_entry() {
    unsafe {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide("Skyshot").as_ptr());
    }
}

pub fn oneshot() -> bool {
    ONESHOT.with(|o| o.get())
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Test switches (SKYSHOT_UPDATE_URL and the like) count only in test mode, `SKYSHOT_TESTS=1`,
/// as on a Mac: an ordinary Skyshot is not steered by what happens to be in its environment.
/// The display scaling a test render is drawn at: the system's, or `SKYSHOT_SELFTEST_SCALE`
/// (pictures for the website are drawn at twice the size).
pub fn selftest_scale() -> f32 {
    std::env::var("SKYSHOT_SELFTEST_SCALE")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| (0.5..=4.0).contains(v))
        .unwrap_or_else(|| unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForSystem() as f32 / 96.0 })
}

/// What stands behind a test render of w x h pixels at (x, y): the screen there, or, with
/// `SKYSHOT_SELFTEST_BEHIND=file.png` (a made-up picture of exactly w x h), that picture, so
/// that pictures to be published never hold anything of the real screen.
pub fn selftest_behind(x: i32, y: i32, w: i32, h: i32) -> Option<crate::output::Shot> {
    match std::env::var("SKYSHOT_SELFTEST_BEHIND").ok() {
        Some(f) => match std::fs::read(&f).ok().and_then(|d| crate::output::decode_png(&d)) {
            Some(img) if img.w as i32 == w && img.h as i32 == h => Some(crate::output::Shot { x: 0, y: 0, w, h, px: img.px }),
            _ => {
                eprintln!("SKYSHOT_SELFTEST_BEHIND must be a PNG of {w} x {h}");
                None
            }
        },
        None => capture::capture_rect(x, y, w, h, false),
    }
}

/// Saves a test render as a PNG: the window over the screen behind it, as it would look; or,
/// with `SKYSHOT_SELFTEST_ALPHA` set, the window alone with its shadow, see-through around it.
/// `behind` and `layer` are BGRA of w x h pixels, the layer premultiplied.
pub fn selftest_save(path: &str, behind: &[u8], layer: &[u8], w: i32, h: i32) {
    if std::env::var_os("SKYSHOT_SELFTEST_ALPHA").is_some() {
        let mut rgba = Vec::with_capacity(layer.len());
        for p in layer.chunks_exact(4) {
            let a = p[3] as u32;
            let un = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a / 2) / a).min(255) as u8 };
            rgba.extend_from_slice(&[un(p[2]), un(p[1]), un(p[0]), p[3]]);
        }
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let Ok(mut wr) = enc.write_header() else { return };
            if wr.write_image_data(&rgba).is_err() {
                return;
            }
        }
        let _ = std::fs::write(path, out);
        return;
    }
    let mut px = behind.to_vec();
    for (d, sp) in px.chunks_exact_mut(4).zip(layer.chunks_exact(4)) {
        let inv = 255 - sp[3] as u32;
        for i in 0..3 {
            d[i] = (sp[i] as u32 + d[i] as u32 * inv / 255).min(255) as u8;
        }
    }
    let img = crate::output::Image { w: w as u32, h: h as u32, px };
    if let Some(d) = crate::output::encode_png(&img) {
        let _ = std::fs::write(path, d);
    }
}

pub fn test_mode() -> bool {
    std::env::var("SKYSHOT_TESTS").map(|v| v == "1").unwrap_or(false)
}

/// A test switch's value, in test mode only.
pub fn test_env(name: &str) -> Option<String> {
    if test_mode() {
        std::env::var(name).ok()
    } else {
        None
    }
}

pub fn tray_hwnd() -> HWND {
    TRAY.with(|t| t.get())
}

fn copy_w(dst: &mut [u16], s: &str) {
    let n = dst.len() - 1;
    for (i, c) in s.encode_utf16().take(n).enumerate() {
        dst[i] = c;
    }
}

fn nid() -> NOTIFYICONDATAW {
    let mut d: NOTIFYICONDATAW = unsafe { zeroed() };
    d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = tray_hwnd();
    d.uID = 1;
    d
}

/// Looks for a newer version (see update.rs). `manual` when asked for in the panel.
pub fn check_updates(manual: bool) {
    update::check(manual);
}

/// Opens the clipboard history (the panel's fourth action, and its shortcut).
/// TODO (Windows): the window is not written yet. See src/mac/history.rs, the shared list in
/// src/history.rs (fill it with history::add from clip.rs) and the picture in src/ui/history.rs.
pub fn open_history() {
    // (off and empty: there is nothing to show, and the note says how to turn it on)
    if !crate::history::on() && crate::history::summary().is_empty() && !history::is_open() {
        notify("Clipboard history is off", "Turn it on in Settings > General.");
        return;
    }
    history::toggle();
}

/// A capture was made and copied or saved: its thumbnail in the corner (see thumb.rs), when
/// the notes are on.
pub fn shot_done(label: &str, img: impl Into<std::sync::Arc<output::Image>>) {
    quick::done(label, img);
}

/// A small note on screen, in Skyshot's own look (see toast.rs).
pub fn notify(title: &str, text: &str) {
    toast::show(title, text);
}

fn add_icon() {
    let mut d = nid();
    d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    d.uCallbackMessage = WM_TRAY;
    d.hIcon = ICON.with(|i| i.get());
    copy_w(&mut d.szTip, "Skyshot");
    unsafe {
        Shell_NotifyIconW(NIM_ADD, &d);
    }
}

/// What the tray icon says when the pointer rests on it ("Skyshot"; while a recording runs
/// whose control cannot show, how to stop it: win/rec.rs).
pub fn tray_tip(text: &str) {
    if cfg!(test) {
        return;
    }
    let mut d = nid();
    d.uFlags = NIF_TIP;
    copy_w(&mut d.szTip, text);
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &d);
    }
}

thread_local! {
    /// The size the tray icon was drawn at, in pixels.
    static ICON_SIZE: Cell<u32> = const { Cell::new(0) };
}

/// The size of the tray's small icons at a scale (96 dots per inch is 100 %).
pub fn icon_size_for(dpi: u32) -> u32 {
    unsafe { windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi(SM_CXSMICON, dpi).max(16) as u32 }
}

/// The size the tray icon should have now: at the scale of the screen the taskbar is on.
fn tray_icon_size() -> u32 {
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTOPRIMARY};
    unsafe {
        let bar = FindWindowW(wide("Shell_TrayWnd").as_ptr(), std::ptr::null());
        let dpi = if bar.is_null() { windows_sys::Win32::UI::HiDpi::GetDpiForSystem() } else { layer::monitor_dpi(MonitorFromWindow(bar, MONITOR_DEFAULTTOPRIMARY)) };
        icon_size_for(dpi)
    }
}

/// Draws the tray icon again when the size it should have changed (the scale or the screens
/// changed); `shown`: it is in the tray, and is changed there.
fn icon_again(shown: bool) {
    let size = tray_icon_size();
    if size == ICON_SIZE.with(|s| s.get()) {
        return;
    }
    let new = make_icon(size);
    if new.is_null() {
        return;
    }
    let old = ICON.with(|i| i.replace(new));
    ICON_SIZE.with(|s| s.set(size));
    unsafe {
        if shown {
            let mut d = nid();
            d.uFlags = NIF_ICON;
            d.hIcon = new;
            Shell_NotifyIconW(NIM_MODIFY, &d);
        }
        if !old.is_null() {
            DestroyIcon(old);
        }
    }
}

/// The tray icon, drawn in code.
fn make_icon(size: u32) -> HICON {
    let Some(mut pix) = tiny_skia::Pixmap::new(size, size) else { return null_mut() };
    // The feather has air around it on its grid; in the tray it fills the whole square.
    let z = icon::ZOOM;
    let off = -(z - 1.0) / 2.0 * size as f32;
    draw::draw_logo(&mut pix.as_mut(), off, off, size as f32 * z);
    let and_mask = vec![0u8; (size.div_ceil(32) * 4 * size) as usize];
    unsafe {
        CreateIcon(GetModuleHandleW(null_mut()), size as i32, size as i32, 1, 32, and_mask.as_ptr(), pix.data().as_ptr())
    }
}

pub fn autostart_on() -> bool {
    if packaged() {
        return startup_task_on();
    }
    run_entry()
}

pub fn set_autostart(on: bool) {
    // (a Store copy starts with Windows through its startup task, which only the user turns
    // on and off: Settings > Apps > Startup)
    if packaged() {
        open_link("ms-settings:startupapps");
        return;
    }
    if on {
        let Ok(exe) = std::env::current_exe() else { return };
        if !write_autostart(&exe) {
            notify("Skyshot", "Starting with Windows could not be switched on.");
        }
    } else {
        remove_run_entry();
    }
}

/// The whole screen straight to a file (Shift+PrtSc).
pub fn full_save() {
    let cfg = config::get();
    let Some(shot) = capture::capture(cfg.capture_cursor) else { return };
    let Some(img) = output::crop(&shot, 0, 0, shot.w, shot.h, &[]) else { return };
    let path = match output::place(false, "Screenshot", "png", 0) {
        Ok(path) => path,
        // (a portable copy whose own folder cannot be made: said, and the picture stays on its
        // card, to copy or to save once a folder is chosen)
        Err(output::Unplaced::Unavailable(dir)) => {
            crate::sound::play(crate::sound::Sound::Error);
            output::unavailable(&dir);
            thumb::show("Could not save", img);
            return;
        }
        Err(_) => return,
    };
    // (written whole or not at all: a picture that is replaced survives a full disk)
    let ok = output::encode_png(&img).map(|d| config::write_safely(&path, &d)).unwrap_or(false);
    // Always shown, whatever the notification setting: nothing else shows that it happened.
    if ok {
        config::count(config::Counted::Shot);
        crate::sound::play(crate::sound::Sound::Shutter);
        thumb::fly_from(shot.x, shot.y, shot.w, shot.h);
        thumb::show("Saved", img);
    } else {
        crate::sound::play(crate::sound::Sound::Error);
        notify("Skyshot", "The screenshot could not be saved.");
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            // While recording, any of the hotkeys stops it.
            if rec::active() {
                rec::stop();
                return 0;
            }
            flyout::close();
            use crate::ui::panel::*;
            match (wp as i32 - 1) as usize {
                ACT_HISTORY => open_history(),
                ACT_TEXT => overlay::open_text(),
                ACT_FREE => overlay::open_free(),
                ACT_REPEAT => quick::repeat(),
                ACT_WINDOW => quick::window(),
                ACT_AREA => overlay::open(false),
                ACT_VIDEO => overlay::open(true),
                ACT_FULL if !overlay::is_open() => full_save(),
                jump::DO_GIF => overlay::open_after(crate::ui::overlay::AFTER_GIF),
                jump::DO_PAGE => overlay::open_after(crate::ui::overlay::AFTER_PAGE),
                _ => {}
            }
            0
        }
        WM_TRAY => {
            let m = (lp as u32) & 0xffff;
            // A right click on the icon while its panel is open closes the panel (as a second
            // left click closes the overlay). Mostly the click never comes here: the panel's
            // window lies over the icon and takes it (flyout.rs). Where the icon is clear of
            // the panel, the press takes the keyboard from the panel, which closes it, and
            // the release would open it again: so the press notes that the panel was open.
            if m == WM_RBUTTONDOWN {
                PANEL_WAS_OPEN.with(|p| p.set(flyout::open_or_just_lost()));
            }
            if m == WM_LBUTTONUP || m == WM_RBUTTONUP {
                let was_open = PANEL_WAS_OPEN.with(|p| p.replace(false)) && m == WM_RBUTTONUP;
                if rec::active() {
                    rec::stop();
                } else if m == WM_LBUTTONUP {
                    flyout::close();
                    overlay::open_from_icon();
                } else if was_open {
                    flyout::close();
                } else if !overlay::is_open() {
                    flyout::open();
                }
            }
            0
        }
        rec::WM_REC_DONE => {
            if LEAVING.with(|l| l.get()) {
                // (asked to leave while recording: the file is whole now and stays in its
                // folder; nothing is asked or said on the way out)
                rec::finished_quietly(wp != 0);
                DestroyWindow(hwnd);
            } else {
                rec::finished(wp != 0);
            }
            0
        }
        // Asked to leave (an installer is about to replace this program): a recording is
        // finished first, so that its file can be played.
        WM_CLOSE => {
            if rec::active() {
                LEAVING.with(|l| l.set(true));
                rec::stop();
            } else {
                DestroyWindow(hwnd);
            }
            0
        }
        scroll::WM_SCROLL_DONE => {
            scroll::finished();
            0
        }
        // Sharing copied text with the other computers (clip.rs).
        clip::WM_CLIPBOARDUPDATE => {
            clip::changed();
            0
        }
        clip::WM_SYNC_CLIP => {
            clip::deliver();
            0
        }
        clip::WM_SYNC_PICTURE => {
            clip::deliver_picture();
            0
        }
        clip::WM_SYNC_PIN => {
            clip::deliver_pins();
            0
        }
        update::WM_UPDATE_FOUND => {
            update::found();
            // (a test answers the window by itself)
            SetTimer(hwnd, 94, 1500, None);
            0
        }
        update::WM_UPDATE_DONE => {
            update::finished(wp != 0);
            0
        }
        WM_TIMER if wp == 94 => {
            KillTimer(hwnd, 94);
            update::test_answer();
            0
        }
        WM_TIMER if wp == update::T_FIRST || wp == update::T_DAILY || wp == update::T_AGAIN => {
            update::timer(wp);
            0
        }
        // One-shot mode: quit when the overlay, a recording, the last note and the pinned
        // pictures are all gone.
        WM_TIMER if wp == 99 => {
            if !overlay::is_open() && !menucap::active() && !rec::active() && !scroll::active() && !toast::is_open() && !thumb::is_open() && !update::busy() && pin::count() == 0 {
                PostQuitMessage(0);
            }
            0
        }
        WM_DESTROY => {
            let d = nid();
            Shell_NotifyIconW(NIM_DELETE, &d);
            PostQuitMessage(0);
            0
        }
        m if m != 0 && m == TASKBAR_CREATED.with(|t| t.get()) => {
            // (a new taskbar may stand on a screen of another scale)
            icon_again(false);
            add_icon();
            0
        }
        // The scale or the screens changed: the tray icon is drawn again at the size it should
        // have now.
        layer::WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            if !ICON.with(|i| i.get()).is_null() {
                icon_again(true);
            }
            if msg == layer::WM_DPICHANGED { 0 } else { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        // "Skyshot" was chosen in a right-click menu (`--capture`, which waits for this
        // answer and ends): an area is captured once that menu is off the screen, the mouse
        // heard meanwhile (menucap.rs). While recording it stops the recording, as a
        // shortcut does.
        m if m != 0 && m == menu_capture_msg() => {
            if rec::active() {
                rec::stop();
            } else {
                flyout::close();
                menucap::start(wp as u64);
            }
            MENU_CAPTURE_TAKEN as LRESULT
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn run() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        draw::set_theme(config::get().theme);
        // (the test renders can ask for a theme: SKYSHOT_THEME=0, 1 or 2)
        if let Some(t) = std::env::var("SKYSHOT_THEME").ok().and_then(|v| v.parse().ok()) {
            draw::set_theme(t);
        }

        // Renders for checking the look: `--selftest file.png`, `--selftest-menu file.png`.
        let args: Vec<String> = std::env::args().collect();
        if args.len() == 3 && args[1] == "--selftest" {
            overlay::selftest(&args[2]);
            return;
        }
        // (`--selftest-film folder`: a film of the overlay, frame by frame, see `overlay::film`)
        if args.len() == 3 && args[1] == "--selftest-film" {
            overlay::film(&args[2]);
            return;
        }
        // Installing and removing (see setup.rs). The elevated halves end with an exit code.
        if args.len() == 3 && args[1] == "--install-elevated" {
            std::process::exit(setup::install_elevated(args[2].parse().unwrap_or(0)));
        }
        if args.len() == 3 && args[1] == "--uninstall-elevated" {
            std::process::exit(setup::uninstall_elevated(args[2].parse().unwrap_or(0)));
        }
        if args.len() == 2 && args[1] == "--uninstall" {
            setup::uninstall();
            return;
        }
        // (`/S` or `--silent`: installed without a window, for winget and for administrators)
        if args.len() == 2 && matches!(args[1].as_str(), "/S" | "/s" | "--silent") {
            std::process::exit(setup::install_silent());
        }
        if args.len() == 1 && setup::is_setup_name() {
            setup::run_setup();
            return;
        }
        // (the installer a running Skyshot downloaded to update itself: no question, it was
        // answered in the window that offered the update)
        if args.len() == 2 && args[1] == "--update" && setup::is_setup_name() {
            setup::run_update();
            return;
        }
        // (the same for a portable copy: it is replaced where it is, and nothing is installed)
        if args.len() == 3 && args[1] == "--update-portable" && setup::is_setup_name() {
            setup::run_update_portable(std::path::Path::new(&args[2]));
            return;
        }
        if args.len() == 3 && args[1] == "--selftest-setup" {
            setupwin::selftest(&args[2]);
            return;
        }
        // `skyshot --devices`: only the Devices window, for tests (with SKYSHOT_CONFIG_DIR).
        if args.len() == 2 && args[1] == "--devices" {
            devices::open();
            let mut msg: MSG = zeroed();
            while devices::is_open() && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            crate::sync::stop();
            return;
        }
        // `skyshot --history`: only the history window, for tests (SKYSHOT_TESTS=1 with its own
        // SKYSHOT_CONFIG_DIR); SKYSHOT_HISTORY_ADD is text that "arrives" while it is open.
        if args.len() == 2 && args[1] == "--history" && test_mode() {
            // (SKYSHOT_HISTORY_IMAGE: a PNG that goes in as a copied screenshot first)
            if let Some(img) = test_env("SKYSHOT_HISTORY_IMAGE").and_then(|p| std::fs::read(p).ok()) {
                if let Some(pic) = crate::output::decode_png(&img) {
                    crate::history::add_image(&pic, &img, None);
                }
            }
            if let Some(t) = test_env("SKYSHOT_HISTORY_ADD") {
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                    crate::history::add(&t, Some("TEST-MAC"));
                });
            }
            history::open();
            let mut msg: MSG = zeroed();
            while history::is_open() && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            return;
        }
        if args.len() == 3 && args[1] == "--selftest-settings" {
            settings::selftest(&args[2]);
            return;
        }
        // `skyshot --settings`: only the Settings window, for tests (test mode, with its own
        // SKYSHOT_CONFIG_DIR).
        if args.len() == 2 && args[1] == "--settings" && test_mode() {
            settings::open(test_env("SKYSHOT_SETTINGS_TAB").and_then(|t| t.parse().ok()));
            let mut msg: MSG = zeroed();
            while settings::is_open() && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            return;
        }
        if args.len() == 3 && args[1] == "--selftest-welcome" {
            welcome::selftest(&args[2]);
            return;
        }
        // `skyshot --welcome`: only the welcome, for tests (test mode, with its own
        // SKYSHOT_CONFIG_DIR). "Try it now" does nothing here.
        if args.len() == 2 && args[1] == "--welcome" && test_mode() {
            welcome::open(test_env("SKYSHOT_WELCOME_PAGE").and_then(|t| t.parse().ok()).unwrap_or(0));
            let mut msg: MSG = zeroed();
            while welcome::is_open() && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            return;
        }
        if args.len() == 3 && args[1] == "--selftest-history" {
            history::selftest(&args[2]);
            return;
        }
        if args.len() == 3 && args[1] == "--selftest-devices" {
            devices::selftest(&args[2]);
            return;
        }
        if args.len() == 3 && args[1] == "--make-ico" {
            icon::make_ico(&args[2]);
            return;
        }
        if args.len() == 3 && args[1] == "--selftest-icon" {
            icon::selftest(&args[2]);
            return;
        }
        if args.len() == 3 && args[1] == "--selftest-menu" {
            flyout::selftest(&args[2]);
            return;
        }
        // `--selftest-ocr picture.png text.txt`: the text read from a picture, into a file
        // (the clipboard is not touched). `--selftest-pin picture.png out.png`: the picture as
        // it looks pinned, with the pointer on it.
        // `--selftest-private picture.png out.txt`: the private details found in a picture's
        // text, one a line (kind and box), with nothing shown and nothing copied.
        if args.len() == 4 && args[1] == "--selftest-private" {
            let out = match std::fs::read(&args[2]).ok().and_then(|d| output::decode_png(&d)).map(ocr::read) {
                Some(ocr::Read::Words(w)) => crate::ui::private::find(&w).iter().map(|f| format!("{:?} {:?}", f.kind, f.rect)).collect::<Vec<_>>().join("
"),
                Some(ocr::Read::Nothing) => "(nothing read)".into(),
                Some(ocr::Read::Unavailable) => "(unavailable)".into(),
                None => "(no picture)".into(),
            };
            let _ = std::fs::write(&args[3], out);
            return;
        }
        if args.len() == 4 && args[1] == "--selftest-ocr" {
            let out = match std::fs::read(&args[2]).ok().and_then(|d| output::decode_png(&d)).map(ocr::read) {
                Some(ocr::Read::Words(w)) => crate::ui::words::Words::arrange(w).all(),
                Some(ocr::Read::Nothing) => "(nothing)".into(),
                Some(ocr::Read::Unavailable) => "(unavailable)".into(),
                None => "(no picture)".into(),
            };
            let _ = std::fs::write(&args[3], out);
            return;
        }
        // For trying the trimming of a recording, on files of the test's own:
        // `--selftest-film-make out.mp4|out.gif ms`: records the top left of the screen for
        // that long. `--selftest-film-info film out.txt`: its length, size and stops.
        // `--selftest-film-frame film ms out.png`: its picture at a moment.
        // `--selftest-film-cut film out start_ms end_ms`: the part between, as a new file.
        if args.len() == 4 && args[1] == "--selftest-film-make" {
            rec::selftest_record(std::path::Path::new(&args[2]), args[3].parse().unwrap_or(3000));
            return;
        }
        if args.len() == 4 && args[1] == "--selftest-film-info" {
            let p = std::path::Path::new(&args[2]);
            let c = if crate::trim::is_gif(p) { crate::trim::gif_clip(p) } else { film::clip(p) };
            let _ = std::fs::write(&args[3], match c {
                Some(c) => format!("{} ms, {} x {}, {} stops: {:?}", c.len_ms, c.w, c.h, c.stops().len(), c.stops()),
                None => "(not read)".to_string(),
            });
            return;
        }
        if args.len() == 5 && args[1] == "--selftest-film-frame" {
            let p = std::path::Path::new(&args[2]);
            let ms = args[3].parse().unwrap_or(0);
            let img = if crate::trim::is_gif(p) { crate::trim::gif_frame(p, ms) } else { film::frame(p, ms) };
            if let Some(d) = img.and_then(|i| output::encode_png(&i)) {
                let _ = std::fs::write(&args[4], d);
            }
            return;
        }
        if args.len() == 6 && args[1] == "--selftest-film-cut" {
            let (p, to) = (std::path::Path::new(&args[2]), std::path::Path::new(&args[3]));
            let (a, b) = (args[4].parse().unwrap_or(0), args[5].parse().unwrap_or(u64::MAX));
            let ok = if crate::trim::is_gif(p) { crate::trim::gif_cut(p, to, a, b) } else { film::cut(p, to, a, b) };
            std::process::exit(if ok { 0 } else { 1 });
        }
        if args.len() == 4 && args[1] == "--selftest-update" {
            update::selftest(&args[2], &args[3]);
            return;
        }
        if args.len() == 3 && args[1] == "--selftest-swipe" {
            thumb::selftest_swipe(&args[2]);
            return;
        }
        if args.len() == 3 && args[1] == "--selftest-flight" {
            thumb::selftest_flight(&args[2]);
            return;
        }
        if args.len() == 4 && args[1] == "--selftest-drag" {
            thumb::selftest_drag(&args[2], &args[3]);
            return;
        }
        if args.len() == 4 && args[1] == "--selftest-thumb" {
            thumb::selftest(&args[2], &args[3]);
            return;
        }
        if args.len() == 4 && args[1] == "--selftest-pin" {
            pin::selftest(&args[2], &args[3]);
            return;
        }
        // `--selftest-trim film out.png`: the trim window for that film, as a picture
        // (`SKYSHOT_TRIM_STATE`: saving, failed, whole). `--trim film` (test mode): the
        // window itself, until it is closed; `--trim-note film`: the note with its button.
        // The print window for a picture, as a picture (`--selftest-print picture.png
        // out.png`); the picture printed into a PDF file with no window (`--selftest-print-file
        // picture.png out.pdf`); `--print picture.png` (test mode): the window itself.
        if args.len() == 4 && args[1] == "--selftest-print" {
            print::selftest(&args[2], &args[3]);
            return;
        }
        if args.len() == 4 && args[1] == "--selftest-print-file" {
            std::process::exit(if print::selftest_file(&args[2], &args[3]) { 0 } else { 1 });
        }
        if args.len() == 3 && args[1] == "--print" && test_mode() {
            let Some(img) = std::fs::read(&args[2]).ok().and_then(|d| output::decode_png(&d)) else { return };
            if !print::open(img) {
                return;
            }
            let mut msg: MSG = zeroed();
            while (print::is_open() || toast::is_open()) && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            return;
        }
        if args.len() == 3 && args[1] == "--selftest-pick" {
            pick::selftest(&args[2]);
            return;
        }
        if args.len() == 4 && args[1] == "--selftest-trim" {
            trim::selftest(&args[2], &args[3]);
            return;
        }
        if args.len() == 3 && (args[1] == "--trim" || args[1] == "--trim-note") && test_mode() {
            if args[1] == "--trim" {
                if !trim::open(std::path::Path::new(&args[2])) {
                    return;
                }
            } else {
                rec::selftest_saved(std::path::Path::new(&args[2]));
            }
            let mut msg: MSG = zeroed();
            while (trim::is_open() || toast::is_open() || thumb::is_open()) && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            return;
        }
        // `--pin picture.png` (test mode): the picture pinned on the screen, until it is closed.
        if args.len() == 3 && args[1] == "--pin" && test_mode() {
            let Some(img) = std::fs::read(&args[2]).ok().and_then(|d| output::decode_png(&d)) else { return };
            if !pin::open(img, 240, 180) {
                return;
            }
            let mut msg: MSG = zeroed();
            while pin::count() > 0 && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            return;
        }

        // `--selftest-repeat report.txt` (test mode): every action repeated many times, then
        // Skyshot at rest, measured (repeat.rs); in a window station of its own.
        // (only in a measuring build: `--features measure`)
        let repeating = cfg!(feature = "measure") && args.len() == 3 && args[1] == "--selftest-repeat" && test_mode();
        #[cfg(feature = "measure")]
        if repeating && !repeat::inside() {
            std::process::exit(repeat::launch());
        }

        // `skyshot --shot`: one capture and exit, without the tray icon or hotkeys.
        // `skyshot --check-update`: one look for a newer version, by hand, and exit (for tests).
        let checking = args.len() == 2 && args[1] == "--check-update";
        // `skyshot --shot-text`: as --shot, opened to copy text.
        let text_shot = args.len() == 2 && args[1] == "--shot-text";
        // `skyshot --capture` (the right-click menu of the desktop or a folder): the Skyshot that
        // runs captures an area; with none running, this one does, once, as with --shot. Either
        // way the menu is waited out behind a window that hears the mouse (menucap.rs), and
        // that window has to be in the process that captures: so this one hands over at once,
        // saying how old it is (the menu's fade is counted from its start), and ends.
        let capture = args.len() == 2 && args[1] == "--capture";
        if capture {
            let w = FindWindowW(wide("SkyshotTray").as_ptr(), std::ptr::null());
            if !w.is_null() {
                // (Explorer started this process, so it may bring a window to the front: that
                // right is passed on to the Skyshot that opens the overlay)
                let mut pid = 0u32;
                GetWindowThreadProcessId(w, &mut pid);
                AllowSetForegroundWindow(pid);
                let mut answer = 0usize;
                let sent = SendMessageTimeoutW(w, menu_capture_msg(), since_started().unwrap_or(0) as usize, 0, SMTO_ABORTIFHUNG, 2000, &mut answer) != 0;
                // An older Skyshot is still running (this file was replaced under it): it does
                // not know the message, and is asked as before, after the wait in one piece.
                // (No answer at all: it hangs, or is busy and will come to the message.)
                if sent && answer != MENU_CAPTURE_TAKEN {
                    wait_for_menu_gone();
                    PostMessageW(w, WM_HOTKEY, crate::ui::panel::ACT_AREA + 1, 0);
                }
                return;
            }
        }
        // `skyshot --do <task>` (the Jump list, jump.rs): the Skyshot that runs is handed the
        // task, as if its shortcut were pressed; with none running, this one starts as usual
        // and then does it.
        let jumped = if args.len() == 3 && args[1] == "--do" { jump::task(&args[2]) } else { None };
        if let Some(id) = jumped {
            let w = FindWindowW(wide("SkyshotTray").as_ptr(), std::ptr::null());
            if !w.is_null() {
                // (the shell started this process, so it may bring a window to the front:
                // that right is passed on to the Skyshot that opens the overlay)
                let mut pid = 0u32;
                GetWindowThreadProcessId(w, &mut pid);
                AllowSetForegroundWindow(pid);
                // (the Jump list fades out after the click, as a menu does: taken at once, the
                // screen had it still on, frozen in the picture over the area to choose)
                wait_for_menu_gone();
                PostMessageW(w, WM_HOTKEY, id + 1, 0);
                return;
            }
        }
        let oneshot = checking || text_shot || capture || (args.len() == 2 && args[1] == "--shot");
        ONESHOT.with(|o| o.set(oneshot));

        if !oneshot && !repeating {
            let m = CreateMutexW(std::ptr::null(), 0, wide("Skyshot_SingleInstance").as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                // Another Skyshot runs: this one goes. But a copy that hangs (one run from
                // another folder, say) would leave no Skyshot that works and no word of why:
                // that is said.
                if !other_answers() {
                    MessageBoxW(null_mut(), wide("Another Skyshot is running but does not answer.

End skyshot.exe in Task Manager, then start Skyshot again.").as_ptr(), wide("Skyshot").as_ptr(), MB_OK | MB_ICONWARNING);
                }
                return;
            }
            MUTEX.with(|c| c.set(m));
        }

        // The folder picker is a COM dialog.
        windows_sys::Win32::System::Com::CoInitializeEx(std::ptr::null(), 2 /* apartment-threaded */);

        let hinst = GetModuleHandleW(null_mut());
        let class = wide("SkyshotTray");
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = hinst;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(0, class.as_ptr(), wide("Skyshot").as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), hinst, null_mut());
        if hwnd.is_null() {
            return;
        }
        TRAY.with(|t| t.set(hwnd));

        if checking {
            update::check(true);
            SetTimer(hwnd, 99, 200, None);
        } else if capture {
            // (it ends by the timer below when nothing came of it: Esc, or no picture)
            menucap::start(since_started().unwrap_or(0));
            if !menucap::active() && !overlay::is_open() {
                return;
            }
        } else if oneshot {
            if text_shot {
                overlay::open_text();
            } else {
                overlay::open(false);
            }
            if !overlay::is_open() {
                return;
            }
        } else if repeating {
            // (as an ordinary start has it, without the tray icon, the shortcuts, the
            // right-click entries, updates and sharing)
            crate::ui::settings::warm_text();
            crate::history::start();
            clip::start(hwnd);
            history::warm();
            #[cfg(feature = "measure")]
            repeat::run(&args[2]);
            return;
        } else {
            // Earlier versions asked for autostart with a Run entry that Windows ignored: turn
            // (the right-click entries, of the desktop and of folders, follow this program,
            // wherever it now is; a PC that had only the desktop's gets the others here)
            // (a portable copy: only on a PC that already has them, see `desktop_menu_wanted`)
            if desktop_menu_on() {
                desktop_menu(true);
            }
            TASKBAR_CREATED.with(|t| t.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr())));
            icon_again(false);
            add_icon();
            // (the system's text readied meanwhile: the first line drawn in a run took 140 ms)
            crate::ui::settings::warm_text();

            update::start();
            // Sharing between computers runs whenever this one is in a group.
            // (read now: a history that is not kept forgets the earlier run from this moment)
            crate::history::start();
            clip::start(hwnd);
            // (the sounds made now, while nothing waits: the first is heard on time)
            crate::sound::warm();
            // (and what the history asks a browser of its caret with, loaded aside)
            history::warm();
            // (a settings file that could not be read was kept aside: the user is told)
            for name in config::take_set_aside() {
                notify("Settings could not be read", &format!("{name} was kept as {name}.bad, and Skyshot started with the usual settings for it."));
            }
            if crate::sync::view().in_group {
                crate::sync::start();
            }
            if !register_hotkeys() {
                notify(
                    "A shortcut is taken",
                    "Another app (Lightshot, for example) already uses one of Skyshot's shortcuts. Close it and start Skyshot again, or change the shortcut in Settings.",
                );
            }
            // The first start after a fresh install: the welcome.
            if config::fresh() {
                welcome::open(0);
            } else if let Some(id) = jumped {
                // (started from the Jump list with no Skyshot running: now the task, once the
                // list has faded off the screen)
                wait_for_menu_gone();
                PostMessageW(hwnd, WM_HOTKEY, id + 1, 0);
            }
            if !test_mode() {
                jump::set_aside();
            }
        }

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // (the sharper text recognition lets go of its model)
        oneocr::release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cleared_shortcut_says_none_and_reads_back_cleared() {
        assert_eq!(hotkey_name(config::Hotkey::NONE), "None");
        assert!(config::Hotkey::NONE.is_none() && !config::Hotkey { mods: 2, vk: 0x2C }.is_none() && !config::Hotkey { mods: 8, vk: 0 }.is_none());
        assert_eq!(hotkey_name(config::Hotkey { mods: 2 | 4, vk: 0x2C }), "Ctrl+Shift+PrtSc");
        // (saved and read again: still cleared; an older file's shortcuts read as before)
        let mut c = config::Config::default();
        c.hotkeys[1] = config::Hotkey::NONE;
        let back: config::Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert!(back.hotkeys[1].is_none() && !back.hotkeys[0].is_none());
    }

    /// The tray icon is drawn at the size of the small icons at the taskbar's scale, and again
    /// only when that size changes.
    #[test]
    fn the_tray_icon_is_drawn_at_the_size_of_the_taskbars_scale() {
        use windows_sys::Win32::Graphics::Gdi::{DeleteObject, GetObjectW, BITMAP};
        assert_eq!(icon_size_for(96), 16);
        assert_eq!(icon_size_for(144), 24);
        assert_eq!(icon_size_for(192), 32);
        unsafe {
            for size in [16u32, 24, 32, 40] {
                let icon = make_icon(size);
                assert!(!icon.is_null());
                let mut ii: ICONINFO = zeroed();
                assert_ne!(GetIconInfo(icon, &mut ii), 0);
                let mut bm: BITMAP = zeroed();
                GetObjectW(ii.hbmColor, size_of::<BITMAP>() as i32, &mut bm as *mut BITMAP as *mut _);
                assert_eq!((bm.bmWidth, bm.bmHeight), (size as i32, size as i32));
                DeleteObject(ii.hbmColor);
                DeleteObject(ii.hbmMask);
                DestroyIcon(icon);
            }
            // (made at the taskbar's size; asked again with nothing changed, it stays the same icon)
            icon_again(false);
            let (first, size) = (ICON.with(|i| i.get()), ICON_SIZE.with(|s| s.get()));
            assert!(!first.is_null() && size == tray_icon_size());
            icon_again(false);
            assert_eq!(ICON.with(|i| i.get()), first);
            // (another size wanted: drawn anew, the old one let go)
            ICON_SIZE.with(|s| s.set(1));
            icon_again(false);
            assert_ne!(ICON.with(|i| i.get()), first);
            assert_eq!(ICON_SIZE.with(|s| s.get()), size);
            DestroyIcon(ICON.with(|i| i.replace(null_mut())));
        }
    }

    #[test]
    fn a_portable_copy_never_writes_its_right_click_entries_by_itself() {
        // (an ordinary copy goes by its setting, whatever this PC has)
        assert!(desktop_menu_wanted(false, true, false) && desktop_menu_wanted(false, true, true));
        assert!(!desktop_menu_wanted(false, false, true) && !desktop_menu_wanted(false, false, false));
        // (a portable one by this PC alone: carried here with the setting on, it writes
        // nothing; its entries are written again only where they already are)
        assert!(!desktop_menu_wanted(true, true, false) && !desktop_menu_wanted(true, false, false));
        assert!(desktop_menu_wanted(true, false, true) && desktop_menu_wanted(true, true, true));
    }

    #[test]
    fn the_desktop_menus_capture_waits_out_the_fade_counted_from_its_start() {
        // just started: the whole fade; half way: the rest; started slowly: nothing more
        assert_eq!(menu_wait_left(0, true), MENU_FADE_MS);
        assert_eq!(menu_wait_left(200, true), MENU_FADE_MS - 200);
        assert_eq!(menu_wait_left(900, true), 0);
        // the fade itself (350 ms) is covered
        assert!(MENU_FADE_MS > 350);
        // with the fade switched off the wait is the short one
        assert_eq!(menu_wait_left(0, false), MENU_PLAIN_MS);
        assert!(MENU_PLAIN_MS < MENU_FADE_MS);
        // and Windows tells how old this process is: not long
        let age = since_started().expect("the process's age");
        assert!(age < 600_000, "{age}");
    }

    #[test]
    fn the_right_click_entry_is_on_the_desktop_and_on_the_background_of_folders_and_drives() {
        let has = |part: &str| MENU_KEYS.iter().filter(|k| k.contains(part)).count();
        assert_eq!(MENU_KEYS.len(), 3);
        assert_eq!((has("\\DesktopBackground\\"), has("\\Directory\\Background\\"), has("\\Drive\\Background\\")), (1, 1, 1));
        for (i, key) in MENU_KEYS.iter().enumerate() {
            // this user's own classes, a verb of Skyshot's own under "shell": taking the key
            // out takes nothing of anyone else's along
            assert!(key.starts_with("Software\\Classes\\"), "{key}");
            assert!(key.to_lowercase().ends_with("\\shell\\skyshotcapture"), "{key}");
            assert!(MENU_KEYS.iter().skip(i + 1).all(|k| !k.eq_ignore_ascii_case(key)));
            // the same name, icon and command everywhere
            let e = menu_entry(key, "C:\\Program Files\\Skyshot\\skyshot.exe");
            assert_eq!(e[0], (key.to_string(), None, "Skyshot".to_string()));
            assert_eq!(e[1], (key.to_string(), Some("Icon"), "\"C:\\Program Files\\Skyshot\\skyshot.exe\",0".to_string()));
            assert_eq!(e[2], (format!("{key}\\command"), None, "\"C:\\Program Files\\Skyshot\\skyshot.exe\" --capture".to_string()));
        }
        // the desktop's entry is where it was: a PC that has it keeps it, and removal finds it
        assert_eq!(MENU_KEYS[0], "Software\\Classes\\DesktopBackground\\Shell\\SkyshotCapture");
    }

    #[test]
    fn the_message_from_the_menu_is_one_of_its_own() {
        // (a registered message: no older Skyshot takes it for one of its own, and answers 0)
        let m = menu_capture_msg();
        assert!((0xC000..=0xFFFF).contains(&m), "{m:#x}");
        assert_eq!(m, menu_capture_msg());
        assert_ne!(MENU_CAPTURE_TAKEN, 0);
    }
}
