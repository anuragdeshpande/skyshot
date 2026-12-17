//! Installing Skyshot into Program Files and removing it again.
//!
//! There is no separate installer program: the same exe does it. Named "Skyshot-Setup.exe" it
//! offers to install itself when it is opened; the Install button in the tray panel does the
//! same. What the user sees of it is the window in setupwin.rs. Writing to Program Files needs administrator rights, so that part runs in a second,
//! elevated copy of the exe (Windows asks for consent), and everything that belongs to the user
//! (settings, starting with Windows) stays in the ordinary one.

use crate::wide;
use std::mem::{size_of, zeroed};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Skyshot";
const NO_WINDOW: u32 = 0x0800_0000;

/// A folder Windows names in the environment. Missing or not a whole path (a stripped-down
/// environment), it becomes a path that does not exist, so that nothing is ever installed
/// into, or removed from, a folder relative to wherever this was started.
fn env_dir(name: &str) -> PathBuf {
    let p = PathBuf::from(std::env::var_os(name).unwrap_or_default());
    if p.is_absolute() {
        p
    } else {
        PathBuf::from(r"\\?\Z:\skyshot-no-such-folder")
    }
}

/// %ProgramFiles%\Skyshot
pub fn program_dir() -> PathBuf {
    env_dir("ProgramFiles").join("Skyshot")
}

/// Where versions before 1.0 installed themselves, without administrator rights.
fn old_dir() -> PathBuf {
    env_dir("LOCALAPPDATA").join("Programs").join("Skyshot")
}

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|p| p.to_path_buf())
}

/// Whether this copy runs from an installed place.
pub fn installed() -> bool {
    exe_dir().map(|d| same(&d, &program_dir()) || same(&d, &old_dir())).unwrap_or(false)
}

/// Whether this exe is the download meant for installing ("Skyshot-Setup.exe").
pub fn is_setup_name() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .map(|s| s.contains("setup"))
        .unwrap_or(false)
}

/// Runs this exe again as administrator with the given arguments and waits for it.
/// None when the consent prompt was declined.
fn elevated(args: &str, wait: bool) -> Option<u32> {
    let exe = std::env::current_exe().ok()?;
    unsafe {
        let (verb, file, params) = (wide("runas"), wide(&exe.to_string_lossy()), wide(args));
        let mut info: SHELLEXECUTEINFOW = zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = 0x40; // SEE_MASK_NOCLOSEPROCESS
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = SW_HIDE;
        if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
            return None;
        }
        let mut code = 0u32;
        if wait {
            WaitForSingleObject(info.hProcess, 120_000);
            GetExitCodeProcess(info.hProcess, &mut code);
        }
        CloseHandle(info.hProcess);
        Some(code)
    }
}

/// Makes room for replacing or removing the installed program: every other running Skyshot
/// (but the two processes of this install or uninstall) is asked to leave, by telling its tray
/// window to close. A copy that is recording finishes the recording, keeps the file and
/// quits; this waits for that, for as long as a minute. False when a recording is still
/// being written after that: then nothing may be replaced, and the user tries again.
/// What is still running afterwards is ended only if it is the installed program itself (its
/// file has to be free); a copy run from somewhere else is never ended.
fn stop_others(keep: u32) -> bool {
    unsafe {
        use windows_sys::Win32::System::Threading::{CreateMutexW, OpenProcess, QueryFullProcessImageNameW, TerminateProcess};
        // Said first, and for as long as this process lives: no copy starts a recording from
        // here on (see rec.rs), so that none can begin between the last look and the
        // replacing of the program. (Never closed: it goes when this process ends.)
        CreateMutexW(std::ptr::null(), 0, wide(super::rec::INSTALLING).as_ptr());
        // A copy that is recording is asked nothing: being asked to close stops its recording
        // (what was recorded would be kept, what comes next would not be). The page says that
        // a recording is going on; the user stops it and installs again.
        if super::rec::recording_somewhere() {
            return false;
        }
        let class = wide("SkyshotTray");
        let mut asked: Vec<HANDLE> = Vec::new();
        let mut w: HWND = std::ptr::null_mut();
        loop {
            w = FindWindowExW(std::ptr::null_mut(), w, class.as_ptr(), std::ptr::null());
            if w.is_null() {
                break;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(w, &mut pid);
            if pid == 0 || pid == keep || pid == std::process::id() {
                continue;
            }
            // (to wait for it, to ask where it runs from, and to end it if it must be)
            let h = OpenProcess(0x0010_0000 | 0x1000 | 0x0001 /* SYNCHRONIZE, QUERY_LIMITED_INFORMATION, TERMINATE */, 0, pid);
            PostMessageW(w, WM_CLOSE, 0, 0);
            if !h.is_null() {
                asked.push(h);
            }
        }
        let done = |asked: Vec<HANDLE>| {
            for h in asked {
                CloseHandle(h);
            }
        };
        // A recording is being stopped and its file finished: waited for, never cut short.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while super::rec::recording_somewhere() {
            if std::time::Instant::now() > until {
                done(asked);
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        // (then each copy has a moment to quit)
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        for h in &asked {
            let left = until.saturating_duration_since(std::time::Instant::now()).as_millis() as u32;
            WaitForSingleObject(*h, left);
        }
        let installed = [program_dir().join("skyshot.exe"), old_dir().join("skyshot.exe")];
        for h in &asked {
            if WaitForSingleObject(*h, 0) == 0 {
                continue; // (it has quit)
            }
            let mut buf = [0u16; 1024];
            let mut n = buf.len() as u32;
            let path = if QueryFullProcessImageNameW(*h, 0, buf.as_mut_ptr(), &mut n) != 0 { PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])) } else { PathBuf::new() };
            if installed.iter().any(|i| same(i, &path)) && !super::rec::recording_somewhere() {
                TerminateProcess(*h, 1);
                WaitForSingleObject(*h, 3000);
            }
        }
        done(asked);
    }
    std::thread::sleep(std::time::Duration::from_millis(400));
    true
}

/// Deletes a folder with everything in it a moment from now, once the programs in it have
/// quit (the installed program's own folder, when Skyshot is removed).
fn remove_dir_later(dir: &Path) {
    // (every program by its full path, and the system folder as the working folder: cmd looks
    // for "ping" in its working folder first)
    let sys = crate::output::system_tool("");
    let _ = std::process::Command::new(crate::output::system_tool("cmd.exe"))
        .raw_arg(format!("/c \"\"{}\" -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"\"", crate::output::system_tool("PING.EXE").display(), dir.display()))
        .creation_flags(NO_WINDOW)
        .current_dir(&sys)
        .spawn();
}

/// Deletes this installer a moment from now, once it has quit, and its folder if nothing else
/// is in it (the folder an update was downloaded into). Nothing else there is touched.
fn remove_download_later(file: &Path, dir: &Path) {
    let sys = crate::output::system_tool("");
    let _ = std::process::Command::new(crate::output::system_tool("cmd.exe"))
        .raw_arg(format!(
            "/c \"\"{}\" -n 3 127.0.0.1 >nul & del /f /q \"{}\" & rmdir \"{}\"\"",
            crate::output::system_tool("PING.EXE").display(),
            file.display(),
            dir.display()
        ))
        .creation_flags(NO_WINDOW)
        .current_dir(&sys)
        .spawn();
}

fn shortcut(link: &Path, target: &Path) {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Ok(l) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) {
            let _ = l.SetPath(&HSTRING::from(target.as_os_str()));
            let _ = l.SetDescription(&HSTRING::from("Screenshots and screen recording"));
            if let Ok(pf) = l.cast::<IPersistFile>() {
                let _ = pf.Save(&HSTRING::from(link.as_os_str()), windows::Win32::Foundation::BOOL(1));
            }
        }
    }
}

fn common_shortcut() -> PathBuf {
    env_dir("ProgramData").join("Microsoft\\Windows\\Start Menu\\Programs\\Skyshot.lnk")
}

fn user_shortcut() -> PathBuf {
    env_dir("APPDATA").join("Microsoft\\Windows\\Start Menu\\Programs\\Skyshot.lnk")
}

unsafe fn reg_str(name: &str, value: &str) {
    let v = wide(value);
    RegSetKeyValueW(HKEY_LOCAL_MACHINE, wide(UNINSTALL_KEY).as_ptr(), wide(name).as_ptr(), REG_SZ, v.as_ptr() as *const _, (v.len() * 2) as u32);
}

unsafe fn reg_num(name: &str, value: u32) {
    RegSetKeyValueW(HKEY_LOCAL_MACHINE, wide(UNINSTALL_KEY).as_ptr(), wide(name).as_ptr(), REG_DWORD, &value as *const u32 as *const _, 4);
}

/// The administrator's part of installing (`--install-elevated <pid of the asking process>`).
/// Returns the process exit code: 0 when it worked.
pub fn install_elevated(asker: u32) -> i32 {
    let Ok(exe) = std::env::current_exe() else { return 1 };
    let dir = program_dir();
    let dst = dir.join("skyshot.exe");
    // (a recording that could not be finished in time: nothing is replaced)
    if !stop_others(asker) {
        return 3;
    }
    if std::fs::create_dir_all(&dir).is_err() {
        return 1;
    }
    if !same(&exe, &dst) {
        // (copied whole beside it first, then put in its place: a failure halfway leaves the
        // installed program as it was)
        let new = dst.with_extension("new");
        if std::fs::copy(&exe, &new).is_err() || std::fs::rename(&new, &dst).is_err() {
            let _ = std::fs::remove_file(&new);
            return 1;
        }
    }
    shortcut(&common_shortcut(), &dst);
    unsafe {
        // The entry under "Installed apps", with its Uninstall button.
        for (name, value) in uninstall_entry(&dir, &dst) {
            reg_str(name, &value);
        }
        reg_num("NoModify", 1);
        reg_num("NoRepair", 1);
        reg_num("EstimatedSize", std::fs::metadata(&dst).map(|m| (m.len() / 1024) as u32).unwrap_or(1024));
    }
    0
}

/// Asks Windows for permission and runs the administrator's part; the exit code of that part
/// (0 when it worked), or None when permission was declined. (Called from the installer
/// window's working thread.)
pub fn install_admin() -> Option<u32> {
    elevated(&format!("--install-elevated {}", std::process::id()), true)
}

/// Installs into Program Files and starts the installed copy, through the installer's window.
/// `fresh` is the Setup download: starting with Windows is offered switched on unless an
/// installed copy already has it off. False when it did not happen.
pub fn install(fresh: bool) -> bool {
    install_with(fresh, false)
}

/// The same; `now` starts the work at once, without the page that asks.
fn install_with(fresh: bool, now: bool) -> bool {
    let had = program_dir().join("skyshot.exe").exists();
    let offer = if fresh && !had { true } else { crate::autostart_on() };
    let super::setupwin::Outcome::Installed { autostart } = super::setupwin::run(super::setupwin::Mode::Install, offer, now) else { return false };
    let dst = program_dir().join("skyshot.exe");
    // What an earlier per-user install left behind.
    forget_user_install();
    if autostart {
        crate::write_autostart(&dst);
    } else {
        crate::remove_run_entry();
    }
    crate::release_instance_lock();
    let _ = std::process::Command::new(&dst).spawn();
    true
}

/// A silent install (`Skyshot-Setup.exe /S`, for winget and for administrators): no window and
/// no question, only Windows' own consent prompt when this is not run as administrator. It does
/// what the installer's window does: into Program Files, a Start menu entry, the entry under
/// "Installed apps"; starting with Windows is on for a new install and stays as it was for an
/// update. A new install is not started (it starts with Windows, or from the Start menu); an
/// update starts the new copy again, as Skyshot was closed to replace it.
/// Returns the exit code: 0 when it worked, 1 when it failed, 2 when the administrator's part
/// could not be started (consent declined), 3 when a recording could not be finished in time.
pub fn install_silent() -> i32 {
    let had = program_dir().join("skyshot.exe").exists();
    // (no administrator and no machine-wide copy to update: installed for this user alone,
    // with no consent prompt. winget's own checks run so, and a prompt no one answers failed
    // them three times)
    if !had && !running_as_admin() {
        return install_for_user();
    }
    let autostart = if had { crate::autostart_on() } else { true };
    // (already run as administrator, as winget runs a machine-wide installer: the work is done
    // here, with no second process and no consent prompt that no one could answer)
    let code = if running_as_admin() {
        install_elevated(std::process::id())
    } else {
        match elevated(&format!("--install-elevated {}", std::process::id()), true) {
            None => return 2,
            // (still at work after two minutes: STILL_ACTIVE, 259, counts as failed)
            Some(c) if c > 3 => return 1,
            Some(c) => c as i32,
        }
    };
    if code != 0 {
        return code;
    }
    install_silent_rest(had, autostart)
}

/// A silent install without administrator rights: into this user's own programs folder
/// (`old_dir`), with a Start menu entry and an entry under "Installed apps" for this user
/// only. Starting with Windows is on for a new install and stays as it was for an update; an
/// update starts the new copy again. The exit codes are `install_silent`'s.
fn install_for_user() -> i32 {
    let Ok(exe) = std::env::current_exe() else { return 1 };
    let dir = old_dir();
    let dst = dir.join("skyshot.exe");
    let had = dst.exists();
    let autostart = if had { crate::autostart_on() } else { true };
    if !stop_others(std::process::id()) {
        return 3;
    }
    if std::fs::create_dir_all(&dir).is_err() {
        return 1;
    }
    if !same(&exe, &dst) {
        // (copied whole beside it first, then put in its place, as for Program Files)
        let new = dst.with_extension("new");
        if std::fs::copy(&exe, &new).is_err() || std::fs::rename(&new, &dst).is_err() {
            let _ = std::fs::remove_file(&new);
            return 1;
        }
    }
    shortcut(&user_shortcut(), &dst);
    unsafe {
        for (name, value) in uninstall_entry(&dir, &dst) {
            let v = wide(&value);
            RegSetKeyValueW(HKEY_CURRENT_USER, wide(UNINSTALL_KEY).as_ptr(), wide(name).as_ptr(), REG_SZ, v.as_ptr() as *const _, (v.len() * 2) as u32);
        }
        for (name, value) in [("NoModify", 1u32), ("NoRepair", 1), ("EstimatedSize", std::fs::metadata(&dst).map(|m| (m.len() / 1024) as u32).unwrap_or(1024))] {
            RegSetKeyValueW(HKEY_CURRENT_USER, wide(UNINSTALL_KEY).as_ptr(), wide(name).as_ptr(), REG_DWORD, &value as *const u32 as *const _, 4);
        }
    }
    if autostart {
        crate::write_autostart(&dst);
    } else {
        crate::remove_run_entry();
    }
    if had {
        let _ = std::process::Command::new(&dst).spawn();
    }
    0
}

/// The words of the entry under "Installed apps" (its numbers apart).
fn uninstall_entry(dir: &Path, dst: &Path) -> [(&'static str, String); 7] {
    [
        ("DisplayName", "Skyshot".into()),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").into()),
        ("Publisher", "Skyshot (open source)".into()),
        ("DisplayIcon", dst.to_string_lossy().into_owned()),
        ("InstallLocation", dir.to_string_lossy().into_owned()),
        ("UninstallString", format!("\"{}\" --uninstall", dst.display())),
        ("URLInfoAbout", "https://github.com/zoranmod/skyshot".into()),
    ]
}

/// What a copy installed for one user leaves (`install_for_user`), taken away once Skyshot
/// is installed for everyone or removed: its Start menu entry, its entry under "Installed
/// apps" and its folder.
fn forget_user_install() {
    let _ = std::fs::remove_file(user_shortcut());
    unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, wide(UNINSTALL_KEY).as_ptr());
    }
    if old_dir().is_dir() {
        remove_dir_later(&old_dir());
    }
}

/// This process runs as administrator (an elevated token).
fn running_as_admin() -> bool {
    #[link(name = "shell32")]
    extern "system" {
        fn IsUserAnAdmin() -> i32;
    }
    unsafe { IsUserAnAdmin() != 0 }
}

/// What a silent install does once the program is in place: the shortcuts left by an older
/// install, starting with Windows, and Skyshot started again after an update.
fn install_silent_rest(had: bool, autostart: bool) -> i32 {
    let dst = program_dir().join("skyshot.exe");
    forget_user_install();
    if autostart {
        crate::write_autostart(&dst);
    } else {
        crate::remove_run_entry();
    }
    if had {
        if running_as_admin() {
            // (run as administrator, as from winget in an administrator's terminal: started
            // by Explorer, at the user's own level. Started from here it ran as administrator,
            // and then the right-click entry, which runs at the user's level, could not reach
            // it, and all it opened had administrator's rights)
            let _ = std::process::Command::new("explorer.exe").arg(&dst).spawn();
        } else {
            let _ = std::process::Command::new(&dst).spawn();
        }
    }
    0
}

/// Opened as "Skyshot-Setup.exe": the installer's window, and that is all.
pub fn run_setup() {
    install(true);
}

/// Opened by a running Skyshot that downloaded this installer to update itself
/// (`Skyshot-Setup.exe --update`): the work starts at once, and starting with Windows stays
/// as it was. The download's folder in Temp is cleared afterwards.
pub fn run_update() {
    // (a copy installed for this user alone, as winget installs it without administrator
    // rights, is updated where it is, with no consent prompt)
    if user_install_only() {
        if install_for_user() != 0 {
            unsafe {
                MessageBoxW(std::ptr::null_mut(), wide("Skyshot could not be updated: its program file could not be replaced.\n\nNothing was changed. Start Skyshot again and try once more.").as_ptr(), wide("Skyshot").as_ptr(), MB_OK | MB_ICONWARNING);
            }
            // (the copy that was asked to leave is started again, as it was)
            let _ = std::process::Command::new(old_dir().join("skyshot.exe")).spawn();
        }
    } else {
        install_with(false, true);
    }
    clear_download();
}

/// Skyshot is installed for this user alone (`install_for_user`), not for everyone.
fn user_install_only() -> bool {
    !program_dir().join("skyshot.exe").exists() && old_dir().join("skyshot.exe").exists()
}

/// Clears the folder an update was downloaded into, once this installer has quit.
fn clear_download() {
    // Only a download of Skyshot's own: a folder "Skyshot-Update-<16 hex digits>" straight in
    // this user's Temp (update.rs makes it so), and only the installer in it.
    let own = |d: &PathBuf| {
        let name = d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let tail = name.strip_prefix("Skyshot-Update-").unwrap_or("");
        let in_temp = match (d.parent().and_then(|p| p.canonicalize().ok()), std::env::temp_dir().canonicalize().ok()) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        tail.len() == 16 && tail.bytes().all(|b| b.is_ascii_hexdigit()) && in_temp
    };
    if let (Some(d), Ok(exe)) = (exe_dir().filter(own), std::env::current_exe()) {
        remove_download_later(&exe, &d);
    }
}

/// Whether `target` is a portable copy that may be replaced by an update: a program file
/// with its folder "Skyshot data" beside it. (Nothing else is ever written over: the path
/// comes from a command line.)
pub fn portable_target(target: &Path) -> bool {
    let exe = target.extension().map(|e| e.to_string_lossy().eq_ignore_ascii_case("exe")).unwrap_or(false);
    exe && target.is_absolute() && target.is_file() && crate::config::portable_beside(target).is_some()
}

/// Puts the program `new` in the place of the portable copy `target`: copied whole beside it
/// first, then put in its place, so that a failure halfway leaves the copy as it was. The
/// copy may still be quitting: tried again for a few seconds.
pub fn replace_portable(new: &Path, target: &Path) -> bool {
    if !portable_target(target) {
        return false;
    }
    let part = target.with_extension("new");
    if std::fs::copy(new, &part).is_err() {
        let _ = std::fs::remove_file(&part);
        return false;
    }
    for _ in 0..20 {
        if std::fs::rename(&part, target).is_ok() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let _ = std::fs::remove_file(&part);
    false
}

/// Opened by a running portable Skyshot that downloaded this installer to update itself
/// (`Skyshot-Setup.exe --update-portable <its skyshot.exe>`): that copy is asked to leave, is
/// replaced where it is, and is started again. Nothing is installed, and nothing is written
/// to this PC. The download's folder in Temp is cleared afterwards, as after any update.
pub fn run_update_portable(target: &Path) {
    let done = portable_target(target) && stop_others(0) && std::env::current_exe().map(|new| replace_portable(&new, target)).unwrap_or(false);
    if done {
        let _ = std::process::Command::new(target).spawn();
    } else {
        unsafe {
            MessageBoxW(std::ptr::null_mut(), wide("Skyshot could not be updated: its program file could not be replaced.\n\nNothing was changed. Start Skyshot again and try once more, or download the new skyshot.exe and put it in the place of the old one.").as_ptr(), wide("Skyshot").as_ptr(), MB_OK | MB_ICONWARNING);
        }
        // (the copy that was asked to leave is started again, as it was)
        if portable_target(target) {
            let _ = std::process::Command::new(target).spawn();
        }
    }
    clear_download();
}

/// The administrator's part of removing (`--uninstall-elevated <pid of the asking process>`).
pub fn uninstall_elevated(asker: u32) -> i32 {
    // (the asking process quits by itself right after starting this one)
    std::thread::sleep(std::time::Duration::from_millis(600));
    if !stop_others(asker) {
        return 3;
    }
    unsafe {
        RegDeleteTreeW(HKEY_LOCAL_MACHINE, wide(UNINSTALL_KEY).as_ptr());
    }
    let _ = std::fs::remove_file(common_shortcut());
    remove_dir_later(&program_dir());
    0
}

/// Removes Skyshot from this PC after asking: the autostart entry, the Start menu entry, the
/// settings and the program folder. Screenshots and recordings are left alone.
pub fn uninstall() {
    if !matches!(super::setupwin::run(super::setupwin::Mode::Remove, false, false), super::setupwin::Outcome::Remove) {
        return;
    }
    let in_program_files = exe_dir().map(|d| same(&d, &program_dir())).unwrap_or(false);
    if in_program_files && elevated(&format!("--uninstall-elevated {}", std::process::id()), false).is_none() {
        return; // permission was declined: nothing is removed
    }
    crate::remove_run_entry();
    crate::desktop_menu(false);
    super::jump::clear();
    let _ = std::fs::remove_file(user_shortcut());
    unsafe {
        // (a copy installed for this user alone has its entry here)
        RegDeleteTreeW(HKEY_CURRENT_USER, wide(UNINSTALL_KEY).as_ptr());
    }
    // (the settings folder itself: `config::dir` could be a portable copy's, which is the
    // user's own folder and is never removed; an installed copy is never portable)
    let _ = std::fs::remove_dir_all(env_dir("APPDATA").join("Skyshot"));
    if !in_program_files {
        if let Some(d) = exe_dir().filter(|d| same(d, &old_dir())) {
            remove_dir_later(&d);
        }
    }
    unsafe {
        let tray = crate::tray_hwnd();
        if !tray.is_null() {
            DestroyWindow(tray);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("skyshot-setup-tests-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_installed_apps_entry_names_the_copy_it_removes() {
        let (dir, dst) = (PathBuf::from("C:\\Users\\u\\AppData\\Local\\Programs\\Skyshot"), PathBuf::from("C:\\Users\\u\\AppData\\Local\\Programs\\Skyshot\\skyshot.exe"));
        let e: std::collections::HashMap<_, _> = uninstall_entry(&dir, &dst).into_iter().collect();
        assert_eq!(e["DisplayName"], "Skyshot");
        assert_eq!(e["DisplayVersion"], env!("CARGO_PKG_VERSION"));
        assert_eq!(e["InstallLocation"], dir.to_string_lossy());
        assert_eq!(e["UninstallString"], format!("\"{}\" --uninstall", dst.display()));
        // (one entry per user is in the user's own folder, as winget's per-user install puts it)
        assert!(old_dir().ends_with("Programs\\Skyshot"));
    }

    #[test]
    fn an_update_replaces_a_portable_copy_where_it_is_and_nothing_else() {
        let d = folder("portable");
        let (new, old) = (d.join("Skyshot-Setup.exe"), d.join("stick").join("skyshot.exe"));
        std::fs::create_dir_all(d.join("stick")).unwrap();
        std::fs::write(&new, b"MZ new").unwrap();
        std::fs::write(&old, b"MZ old").unwrap();
        // (no "Skyshot data" beside it: not a portable copy, and it is left alone)
        assert!(!portable_target(&old) && !replace_portable(&new, &old));
        assert_eq!(std::fs::read(&old).unwrap(), b"MZ old");
        let data = d.join("stick").join(crate::config::PORTABLE_FOLDER);
        std::fs::create_dir(&data).unwrap();
        std::fs::write(data.join("config.json"), b"{}").unwrap();
        // (not a program, not there, not a whole path: never written)
        std::fs::write(d.join("stick").join("notes.txt"), b"mine").unwrap();
        assert!(!portable_target(&d.join("stick").join("notes.txt")) && !portable_target(&d.join("stick").join("other.exe")) && !portable_target(Path::new("skyshot.exe")));
        assert!(!replace_portable(&new, &d.join("stick").join("notes.txt")));
        assert_eq!(std::fs::read(d.join("stick").join("notes.txt")).unwrap(), b"mine");
        // (the copy: replaced in its place, its folder as it was, nothing left beside it)
        assert!(portable_target(&old) && replace_portable(&new, &old));
        assert_eq!(std::fs::read(&old).unwrap(), b"MZ new");
        assert_eq!(std::fs::read(data.join("config.json")).unwrap(), b"{}");
        let mut names: Vec<String> = std::fs::read_dir(d.join("stick")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        names.sort();
        assert_eq!(names, ["Skyshot data", "notes.txt", "skyshot.exe"]);
        // (a new program that is not there: the copy stays as it is)
        assert!(!replace_portable(&d.join("gone.exe"), &old));
        assert_eq!(std::fs::read(&old).unwrap(), b"MZ new");
        let _ = std::fs::remove_dir_all(&d);
    }
}
