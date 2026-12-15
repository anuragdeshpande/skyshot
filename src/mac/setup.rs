//! Installing on a Mac: when Skyshot.app is opened from anywhere but Applications (the
//! Downloads folder, say), it shows the installer's window (what it looks like: ui/setup.rs),
//! copies itself into Applications, and starts the copy there.
//!
//! There is no "remove" page: a Mac app is removed by dragging it to the Trash.

use super::capture;
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT};
use crate::glass;
use crate::ui::setup::{draw, items, Item, Mode, Page, View, H, M, W};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSArray, NSString};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Instant;
use tiny_skia::Pixmap;

struct Win {
    surface: Surface,
    bd: Option<Pixmap>,
    s: f32,
    view: View,
    started: Instant,
    /// How often the window's timer gives it frames now (s), if it runs: at the screen's rate
    /// while the switch's knob slides, the installed check pops or a failure's words fade in
    /// (`ui::setup::animating`); slower for the travelling bar while it works.
    frames: Option<f64>,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
}

/// The app bundle this program runs from (…/Skyshot.app), if it runs from one.
pub fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let app = exe.parent()?.parent()?.parent()?;
    (app.extension().map(|e| e == "app").unwrap_or(false)).then(|| app.to_path_buf())
}

/// The folder Skyshot is installed into. (`SKYSHOT_INSTALL_DIR` sends a test elsewhere.)
fn apps_dir() -> PathBuf {
    super::test_env("SKYSHOT_INSTALL_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/Applications"))
}

/// Whether this is the copy in Applications (the one that can start at login).
pub fn is_installed_copy() -> bool {
    bundle().map(|b| same(&b, &installed_copy())).unwrap_or(false)
}

fn installed_copy() -> PathBuf {
    apps_dir().join("Skyshot.app")
}

fn same(a: &Path, b: &Path) -> bool {
    a.canonicalize().ok().zip(b.canonicalize().ok()).map(|(a, b)| a == b).unwrap_or(false)
}

/// Whether to show the installer: Skyshot was opened as an app from outside Applications.
/// (`SKYSHOT_NO_SETUP` skips it, for trying a build where it lies.)
pub fn should_offer() -> bool {
    // (the Mac App Store installs and updates it: no installer of its own)
    if cfg!(feature = "appstore") {
        return false;
    }
    if std::env::var_os("SKYSHOT_NO_SETUP").is_some() {
        return false;
    }
    bundle().map(|b| !same(&b, &installed_copy())).unwrap_or(false)
}

/// The window's size and place: in the middle of the screen the pointer is on.
fn place() -> Option<(capture::Screen, f64, f64)> {
    let (mx, my) = capture::mouse();
    let screen = capture::screen_at(mx, my)?;
    let (vx, vy, vw, vh) = screen.visible;
    Some((screen, vx + (vw - W as f64) / 2.0, vy + (vh - H as f64) / 2.0))
}

/// Shows the installer's window. The app's run loop does the rest (see `event`).
pub fn open() {
    let Some((screen, x, y)) = place() else { return };
    let s = screen.scale as f32;
    let (pw, ph) = ((W * s) as i32, (H * s) as i32);
    let bd = capture::allowed()
        .then(|| capture::capture_points(x, y, W as f64, H as f64))
        .flatten()
        .and_then(|(bw, bh, px)| glass::backdrop(&px, bw as usize, bh as usize, 0, 0, pw, ph));
    let m = M as f64;
    let Some(surface) = Surface::new(Kind::Setup, x - m, y - m, W as f64 + 2.0 * m, H as f64 + 2.0 * m, screen.scale, LEVEL_FLOAT, true, false) else { return };
    let view = View { mode: Mode::Install, page: Page::Ask, update: installed_copy().exists(), autostart: true, hover: None, phase: 0.0 };
    // (the switch and the pages start afresh)
    crate::ui::setup::closed();
    let mut w = Win { surface, bd, s, view, started: Instant::now(), frames: None };
    w.render();
    WIN.with(|c| *c.borrow_mut() = Some(w));
    // (it appears as Update does: fading in and rising 8 points, as on Windows)
    WIN.with(|c| {
        if let Some(w) = c.borrow().as_ref() {
            w.surface.appear(true);
        }
    });
    test_drive();
}

impl Win {
    fn render(&mut self) {
        let (lw, lh) = (self.surface.w, self.surface.h);
        draw(&mut self.surface.buf, lw, lh, self.s, &self.view, self.bd.as_ref(), &apps_dir().to_string_lossy());
        self.surface.invalidate(None);
        self.pace();
    }

    /// Keeps the window's timer running for exactly as long as something moves: the switch's
    /// knob, the installed check, a failure's words (`ui::setup::animating`), and the bar while
    /// it works (it stands still with less motion: no frames for it).
    fn pace(&mut self) {
        let want = if crate::ui::setup::animating() {
            Some(1.0 / 60.0)
        } else if self.view.page == Page::Working && !crate::ui::anim::reduced() {
            Some(0.03)
        } else {
            None
        };
        if want != self.frames {
            match want {
                Some(t) => super::start_timer(super::Timer::Setup, t),
                None => super::stop_timer(super::Timer::Setup),
            }
            self.frames = want;
        }
    }

    /// The item under a point of the window, in pixels.
    fn item_at(&self, mx: i32, my: i32) -> Option<Item> {
        let (x, y) = (mx as f32 / self.s - M, my as f32 / self.s - M);
        items(&self.view).into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }
}

/// What a click or a key asked for.
enum Act {
    None,
    /// Copy the app into Applications.
    Work,
    /// Leave the installer and use Skyshot from where it is.
    Skip,
    /// Installed: start the copy in Applications; whether it is to start at login.
    Launch(bool),
}

fn click(w: &mut Win, item: Item) -> Act {
    match (item, w.view.page) {
        (Item::Toggle, _) => {
            w.view.autostart = !w.view.autostart;
            w.render();
            Act::None
        }
        (Item::Primary, Page::Ask | Page::Failed) => Act::Work,
        (Item::Primary, Page::Done) => Act::Launch(w.view.autostart),
        (Item::Secondary, _) => Act::Skip,
        _ => Act::None,
    }
}

pub fn event(ev: Ev) {
    let act = WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return Act::None };
        let Some(w) = g.as_mut() else { return Act::None };
        match ev {
            Ev::Draw(dirty) => {
                w.surface.blit(dirty);
                Act::None
            }
            Ev::MouseMove(x, y) => {
                let h = w.item_at(x, y);
                if h != w.view.hover {
                    w.view.hover = h;
                    w.render();
                }
                Act::None
            }
            Ev::Exited => {
                if w.view.hover.take().is_some() {
                    w.render();
                }
                Act::None
            }
            Ev::MouseUp(x, y) => w.item_at(x, y).map(|i| click(w, i)).unwrap_or(Act::None),
            // Return is the coloured button, Esc the other one (not while the files are copied).
            Ev::Key(k) if w.view.page != Page::Working => match k.code {
                36 | 76 => click(w, Item::Primary),
                53 if w.view.page != Page::Done => Act::Skip,
                _ => Act::None,
            },
            _ => Act::None,
        }
    });
    perform(act);
}

fn perform(act: Act) {
    match act {
        Act::None => {}
        Act::Work => start_work(),
        Act::Skip => {
            close();
            // (not installed: Skyshot carries on from where it was opened)
            super::start_in_place();
        }
        Act::Launch(autostart) => {
            close();
            launch_installed(autostart);
            super::quit();
        }
    }
}

fn close() {
    super::stop_timer(super::Timer::Setup);
    crate::ui::setup::closed();
    if let Some(w) = WIN.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        // (its short way out: fade.rs)
        super::fade::fade_out(w.surface);
    }
}

/// Copies the app on a thread of its own, while the window shows that it is working.
fn start_work() {
    WIN.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(w) = g.as_mut() {
                w.view.page = Page::Working;
                w.view.hover = None;
                // (the bar's phase starts with the working page, each try again too)
                w.started = Instant::now();
                // (the bar's frames come with it: `pace`)
                w.render();
            }
        }
    });
    std::thread::spawn(|| {
        let t0 = Instant::now();
        let ok = install();
        // (long enough to be seen: the copy itself takes a blink)
        std::thread::sleep(std::time::Duration::from_millis(900).saturating_sub(t0.elapsed()));
        super::setup_done(ok);
    });
}

/// The work: the running copy in Applications is asked to quit, the app is copied beside it,
/// and takes its place.
fn install() -> bool {
    let Some(from) = bundle() else { return false };
    // (the copy in Applications is recording: it is not stopped for this, nothing is touched)
    // (looked at before the copying too, to spare it: let go again at once)
    if super::test_env("SKYSHOT_INSTALL_DIR").is_none() {
        match super::rec::claim_busy() {
            Ok(Some(_)) => {}
            held => {
                BUSY.store(if held.is_err() { 1 } else { 2 }, std::sync::atomic::Ordering::SeqCst);
                return false;
            }
        }
    }
    let to = installed_copy();
    let fresh = super::update::unique(&apps_dir(), ".Skyshot.app.installing");
    // (ditto copies an app bundle whole: its signature and attributes stay as they are; the
    // copy is checked whole before anything in Applications is touched)
    let copied = std::process::Command::new("/usr/bin/ditto").arg(&from).arg(&fresh).status().map(|s| s.success()).unwrap_or(false);
    let whole = copied && std::process::Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(&fresh).status().map(|s| s.success()).unwrap_or(false);
    if !whole {
        let _ = std::fs::remove_dir_all(&fresh);
        return false;
    }
    // (looked at again just before the copy in Applications is asked to quit, and held: a
    // recording that began while this copy was being staged refuses this, and none can begin
    // from now until the new copy is in place)
    let _guard = if super::test_env("SKYSHOT_INSTALL_DIR").is_none() {
        // (a guard that cannot be taken or looked at is no guard: the install waits then)
        match super::rec::claim_busy() {
            Ok(Some(g)) => Some(g),
            held => {
                let _ = std::fs::remove_dir_all(&fresh);
                BUSY.store(if held.is_err() { 1 } else { 2 }, std::sync::atomic::Ordering::SeqCst);
                return false;
            }
        }
    } else {
        None
    };
    quit_others();
    // The copy already there steps aside under a name of its own and comes back if the new one
    // cannot take its place; it is thrown away once the new one has started (update.rs,
    // `forget_backup`).
    let mut backup = None;
    if to.exists() {
        let b = super::update::unique(&apps_dir(), ".Skyshot.app.old");
        if std::fs::rename(&to, &b).is_err() {
            let _ = std::fs::remove_dir_all(&fresh);
            return false;
        }
        backup = Some(b);
    }
    if std::fs::rename(&fresh, &to).is_err() {
        if let Some(b) = &backup {
            let _ = std::fs::rename(b, &to);
        }
        let _ = std::fs::remove_dir_all(&fresh);
        return false;
    }
    if let Some(b) = backup {
        super::update::remember_backup(&b, env!("CARGO_PKG_VERSION"));
    }
    true
}

/// The installing stopped because the copy in Applications is recording.
/// (1: it is recording; 2: whether it is could not be found out)
static BUSY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Asks the Skyshot running from Applications to quit and waits a moment for it; a copy
/// running from anywhere else is left alone. (Not in a test that installs somewhere else: the
/// copy in Applications is left alone then.)
fn quit_others() {
    if super::test_env("SKYSHOT_INSTALL_DIR").is_some() {
        return;
    }
    unsafe {
        let id = NSString::from_str("com.zoranmod.skyshot");
        let me = std::process::id() as i32;
        let installed = installed_copy();
        let others = || -> Vec<Retained<AnyObject>> {
            let list: Retained<NSArray<AnyObject>> = msg_send![class!(NSRunningApplication), runningApplicationsWithBundleIdentifier: &*id];
            list.iter()
                .filter(|a| {
                    let pid: i32 = msg_send![&**a, processIdentifier];
                    let url: Option<Retained<AnyObject>> = msg_send![&**a, bundleURL];
                    let path: Option<Retained<NSString>> = url.and_then(|u| msg_send![&*u, path]);
                    pid != me && path.map(|p| same(Path::new(&p.to_string()), &installed)).unwrap_or(false)
                })
                .collect()
        };
        for a in others() {
            let _: bool = msg_send![&*a, terminate];
        }
        for _ in 0..30 {
            if others().is_empty() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        for a in others() {
            let _: bool = msg_send![&*a, forceTerminate];
        }
    }
}

/// The copying is over (said on the main thread).
pub fn finished(ok: bool) {
    // (given up for a recording: the page says so)
    let busy = BUSY.swap(0, std::sync::atomic::Ordering::SeqCst);
    crate::ui::setup::BUSY.store(busy == 1, std::sync::atomic::Ordering::SeqCst);
    // (the bar's frames stop with its page; the check's or the words' come: `pace`)
    WIN.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(w) = g.as_mut() {
                w.view.page = if ok { Page::Done } else { Page::Failed };
                w.render();
            }
        }
    });
    super::log(&format!("setup: installed: {ok}"));
    match busy {
        1 => crate::notify("Skyshot is recording", "Stop the recording, then install again."),
        2 => crate::notify("Skyshot could not check for a recording", "Quit Skyshot from its menu, then install again."),
        _ => {}
    }
}

/// The window's timer: the travelling bar, and whatever else moves (`Win::pace`).
pub fn tick() {
    WIN.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(w) = g.as_mut() {
                if w.view.page == Page::Working {
                    w.view.phase = (w.started.elapsed().as_millis() % 1600) as f32 / 1600.0;
                }
                w.render();
            }
        }
    });
}

/// Starts the copy in Applications and tells it whether to start at login (only the copy
/// itself can sign itself up for that).
fn launch_installed(autostart: bool) {
    let app = installed_copy();
    super::log(&format!("setup: starting {} (start at login: {autostart})", app.display()));
    // (a test that installs somewhere else does not start anything)
    if super::test_env("SKYSHOT_INSTALL_DIR").is_some() {
        return;
    }
    let started = std::process::Command::new("/usr/bin/open").arg("-n").arg(&app).arg("--args").arg("--after-install").arg(if autostart { "on" } else { "off" }).status().map(|s| s.success()).unwrap_or(false);
    if !started {
        super::log("setup: the installed copy would not start");
        crate::notify("Skyshot is installed", "It could not be started from here: open it from Applications.");
    }
}

/// For the tests: `SKYSHOT_SETUP_TEST=folder` presses the buttons by itself (Install, then
/// Done) and saves a picture of the screen at each page into the folder.
fn test_drive() {
    let Some(dir) = super::test_env("SKYSHOT_SETUP_TEST").map(PathBuf::from) else { return };
    let _ = std::fs::create_dir_all(&dir);
    let snap = move |name: &str| {
        if let Some(s) = capture::screens().first() {
            if let Some((w, h, px)) = capture::capture_points(s.x, s.y, s.w, s.h) {
                let img = crate::output::Image { w: w as u32, h: h as u32, px };
                let _ = std::fs::write(dir.join(name), crate::output::encode_png(&img).unwrap_or_default());
            }
        }
    };
    // (`SKYSHOT_SETUP_ANSWER`: "cancel" presses Cancel, "off" switches starting at login off
    // before installing; anything else just installs)
    let answer = super::test_env("SKYSHOT_SETUP_ANSWER").ok_or(()).unwrap_or_default();
    let (a, b, c) = (snap.clone(), snap.clone(), snap);
    super::later(1.2, move || {
        if answer == "off" {
            event(Ev::Key(super::surface::KeyEv { code: 0, chars: String::new(), plain: String::new(), cmd: false, shift: false, ctrl: false, opt: false }));
            let flip = WIN.with(|w| w.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(|w| click(w, Item::Toggle))));
            drop(flip);
        }
        a("setup-1-ask.png");
        if answer == "cancel" {
            perform(Act::Skip);
            super::log("setup test: cancelled");
            super::later(2.0, super::quit);
        } else {
            perform(Act::Work);
        }
    });
    super::later(1.7, move || {
        if WIN.with(|w| w.borrow().is_some()) {
            b("setup-2-working.png")
        }
    });
    super::later(3.5, move || {
        let state = WIN.with(|w| w.borrow().as_ref().map(|w| (w.view.page, w.view.autostart)));
        let Some((page, auto)) = state else { return };
        if page == Page::Done {
            c("setup-3-done.png");
            perform(Act::Launch(auto));
        } else {
            c("setup-3-failed.png");
            super::log("setup test: not installed");
            super::quit();
        }
    });
}
