//! Updating on a Mac: Skyshot asks GitHub what the latest release is (when it starts, once a
//! day, and when asked in the panel), offers a newer one in its own window (ui/update.rs), and
//! on "Update" downloads it, checks that it is Skyshot's own, puts it in the place of this
//! copy and starts it.
//!
//! "Skyshot's own" means signed by the same signer as the copy that is running: a download
//! that is not is refused. (A build without a real signature can therefore not update itself.)
#![cfg_attr(feature = "appstore", allow(unreachable_code, unused))]

use super::capture;
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT};
use crate::glass;
use crate::ui::update::{draw_with, height, items_in, lay_out, scroll_max, Item, NewsLine, Page, View, M, W};
use crate::update::{self as upd, Release};
use crate::config;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tiny_skia::Pixmap;

struct Win {
    surface: Surface,
    bd: Option<Pixmap>,
    s: f32,
    view: View,
    release: Release,
    started: Instant,
    /// What is new, laid out for this window's scale (empty when the notes do not say), and
    /// the first line of it shown.
    news: Vec<NewsLine>,
    scroll: usize,
    /// The wheel's fine movement not yet a whole line (a trackpad's).
    wheel: f64,
    /// How often the window's timer gives it frames now (s), if it runs: at the screen's rate
    /// while a failure's words fade in (`ui::update::animating`); slower for the travelling
    /// bar while it works.
    frames: Option<f64>,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
}

/// A look is under way (one at a time).
static LOOKING: AtomicBool = AtomicBool::new(false);
/// Whether this copy starts at login, as it was before the new version took its place: the
/// new copy signs itself up again (macOS lets go of the entry when the app is replaced, and
/// Skyshot then did not start after the next restart).
static AUTOSTART: AtomicBool = AtomicBool::new(false);

/// What a look came to, handed from its thread to the main one.
struct Found {
    manual: bool,
    /// None when GitHub could not be asked.
    release: Option<Release>,
}

/// The look Skyshot takes by itself: now, and again in a day. (Not with the switch off.)
pub fn daily() {
    // (the Mac App Store build has no updater: the App Store updates it. Nothing here runs
    // there, and what only this called is left out of it)
    #[cfg(feature = "appstore")]
    return;
    if config::get().check_updates {
        check(false);
    }
    super::later(24.0 * 3600.0, daily);
}

/// Asks GitHub, on a thread of its own, what the latest release is. `manual` when the user
/// asked for it in the panel: then the answer is always said, whatever it is.
pub fn check(manual: bool) {
    #[cfg(feature = "appstore")]
    {
        let _ = manual;
        return;
    }
    if WIN.with(|w| w.borrow().is_some()) || LOOKING.swap(true, Ordering::SeqCst) {
        return;
    }
    upd::begin();
    std::thread::spawn(move || {
        let release = ask();
        let ptr = Box::into_raw(Box::new(Found { manual, release })) as usize;
        super::update_found(ptr);
    });
}

/// Plain requests for public pages: nothing about the user or this Mac goes with them. The
/// latest release; when it is newer than this program, also the list of releases, for what is
/// new in every version since this one (without it, the latest one's notes are shown).
/// (`SKYSHOT_UPDATE_URL` points a test at a made-up answer, `SKYSHOT_RELEASES_URL` at a
/// made-up list.)
fn ask() -> Option<Release> {
    let url = super::test_env("SKYSHOT_UPDATE_URL").ok_or(()).unwrap_or_else(|_| upd::LATEST.to_string());
    let mut release = upd::parse(&get(&url)?, "Skyshot-mac.zip")?;
    if upd::newer(&release.version, upd::current()) {
        let list = super::test_env("SKYSHOT_RELEASES_URL").unwrap_or_else(|| upd::RELEASES.to_string());
        let news = get(&list).map(|j| upd::news_since(&j, upd::current(), &release.version, upd::SYSTEM)).unwrap_or_default();
        if !news.is_empty() {
            release.news = news;
        }
    }
    Some(release)
}

/// GitHub's answer at `url` as text; None when it could not be had. (At most 2 MB; https all
/// the way, redirects included, unless a test points at its own made-up answer.)
fn get(url: &str) -> Option<String> {
    let mut cmd = Command::new("/usr/bin/curl");
    cmd.args(["-fsSL", "--max-time", "15", "--max-filesize", "2000000", "-A", "Skyshot", "-H", "Accept: application/vnd.github+json"]);
    if url.starts_with("https://") {
        cmd.args(["--proto", "=https", "--proto-redir", "=https"]);
    }
    let out = cmd.arg(url).output().ok()?;
    if out.stdout.len() > 2_000_000 || !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The look is over (on the main thread).
pub fn found(ptr: usize) {
    // (the Mac App Store build has no updater: the App Store updates it. Nothing here runs
    // there, and what only this called is left out of it)
    #[cfg(feature = "appstore")]
    return;
    LOOKING.store(false, Ordering::SeqCst);
    if ptr == 0 {
        return;
    }
    let Found { manual, release } = unsafe { *Box::from_raw(ptr as *mut Found) };
    upd::done(release.is_some());
    upd::note_found(release.as_ref().map(|r| r.version.as_str()));
    // (an open panel or Settings window shows the answer itself)
    let quiet = super::flyout::is_open() || super::settings::is_open();
    if quiet {
        super::flyout::refresh();
        super::settings::refresh();
    }
    super::log(&format!("update: found {:?} (this is {}; asked by hand: {manual})", release.as_ref().map(|r| r.version.as_str()), upd::current()));
    match release {
        // A copy that cannot be replaced in place (not in an app bundle, or signed without a
        // signer: an ad hoc build) is not offered a download that would fail at the end.
        Some(r) if upd::worth_offering(&r.version, manual) && !in_place() => {
            super::log("update: this copy cannot be updated in place (no bundle, or no signer)");
            if manual {
                crate::notify(&format!("Skyshot {} is out", r.version), "This copy cannot update itself: download it from the GitHub page in Settings > About.");
            }
        }
        Some(r) if upd::worth_offering(&r.version, manual) => {
            // (not over a capture or a recording: then a little later)
            if super::overlay::is_open() || super::rec::active() || super::scroll::active() {
                // (a look Skyshot took by itself asks again only if the switch is still on)
                super::later(600.0, move || {
                    if manual || config::get().check_updates {
                        check(manual);
                    }
                });
            } else {
                open(r);
            }
        }
        // A look by hand always gets an answer; one Skyshot took by itself stays quiet. (An
        // open panel shows the answer itself, in its update row: no note on top of it.)
        Some(_) if manual && !quiet => crate::notify("Skyshot is up to date", concat!("Version ", env!("CARGO_PKG_VERSION"))),
        None if manual && !quiet => crate::notify("Skyshot", "Could not check for updates."),
        _ => {}
    }
}

/// Shows the window that offers the release, in the middle of the screen the pointer is on.
fn open(release: Release) {
    let (mx, my) = capture::mouse();
    let Some(screen) = capture::screen_at(mx, my) else { return };
    let (vx, vy, vw, vh) = screen.visible;
    let s = screen.scale as f32;
    // (taller when the release says what is new)
    let news = lay_out(&release.news, s);
    let h = height(!news.is_empty());
    let (x, y) = (vx + (vw - W as f64) / 2.0, (vy + (vh - h as f64) / 2.0).max(vy));
    let (pw, ph) = ((W * s) as i32, (h * s) as i32);
    let bd = capture::allowed()
        .then(|| capture::capture_points(x, y, W as f64, h as f64))
        .flatten()
        .and_then(|(bw, bh, px)| glass::backdrop(&px, bw as usize, bh as usize, 0, 0, pw, ph));
    let m = M as f64;
    let Some(surface) = Surface::new(Kind::Update, x - m, y - m, W as f64 + 2.0 * m, h as f64 + 2.0 * m, screen.scale, LEVEL_FLOAT, true, false) else { return };
    let view = View { page: Page::Offer, hover: None, phase: 0.0 };
    // (the pages start afresh)
    crate::ui::update::closed();
    let mut w = Win { surface, bd, s, view, release, started: Instant::now(), news, scroll: 0, wheel: 0.0, frames: None };
    w.render();
    WIN.with(|c| *c.borrow_mut() = Some(w));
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
        let news = (!self.news.is_empty()).then_some((&self.news[..], self.scroll));
        draw_with(&mut self.surface.buf, lw, lh, self.s, &self.view, self.bd.as_ref(), &self.release.version, news);
        self.surface.invalidate(None);
        self.pace();
    }

    /// Keeps the window's timer running for exactly as long as something moves: a failure's
    /// words fading in (`ui::update::animating`), and the bar while it works (it stands still
    /// with less motion: no frames for it).
    fn pace(&mut self) {
        let want = if crate::ui::update::animating() {
            Some(1.0 / 60.0)
        } else if self.view.page == Page::Working && !crate::ui::anim::reduced() {
            Some(0.03)
        } else {
            None
        };
        if want != self.frames {
            match want {
                Some(t) => super::start_timer(super::Timer::Update, t),
                None => super::stop_timer(super::Timer::Update),
            }
            self.frames = want;
        }
    }

    /// Scrolls what is new by `lines` (up when below zero), within its lines.
    fn scroll_by(&mut self, lines: i32) {
        let to = (self.scroll as i32 + lines).clamp(0, scroll_max(&self.news) as i32) as usize;
        if to != self.scroll {
            self.scroll = to;
            self.render();
        }
    }

    /// The item under a point of the window, in pixels.
    fn item_at(&self, mx: i32, my: i32) -> Option<Item> {
        let (x, y) = (mx as f32 / self.s - M, my as f32 / self.s - M);
        items_in(&self.view, !self.news.is_empty()).into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }
}

/// What a click or a key asked for.
enum Act {
    None,
    /// Download the release and put it in place.
    Work,
    /// "Skip this version": this version is not offered again by itself.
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

pub fn event(ev: Ev) {
    // (the Mac App Store build has no updater: the App Store updates it. Nothing here runs
    // there, and what only this called is left out of it)
    #[cfg(feature = "appstore")]
    return;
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
            // Return is the coloured button, Esc the other one (not while it is downloading).
            Ev::Key(k) if w.view.page != Page::Working => match k.code {
                36 | 76 => click(w, Item::Primary),
                53 => click(w, Item::Secondary),
                // (the arrows, Page Up and Down, Home and End scroll what is new)
                126 => {
                    w.scroll_by(-1);
                    Act::None
                }
                125 => {
                    w.scroll_by(1);
                    Act::None
                }
                116 => {
                    w.scroll_by(-6);
                    Act::None
                }
                121 => {
                    w.scroll_by(6);
                    Act::None
                }
                115 => {
                    w.scroll_by(-10_000);
                    Act::None
                }
                119 => {
                    w.scroll_by(10_000);
                    Act::None
                }
                _ => Act::None,
            },
            // The wheel scrolls what is new, anywhere on the window (two lines a notch; a
            // trackpad's fine movement adds up to lines). Up is positive.
            Ev::Wheel(dy, precise) => {
                w.wheel += if precise { -dy / 16.0 } else { -2.0 * dy.signum() };
                let whole = w.wheel.trunc();
                if whole != 0.0 {
                    w.wheel -= whole;
                    w.scroll_by(whole as i32);
                }
                Act::None
            }
            _ => Act::None,
        }
    });
    perform(act);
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

fn close() {
    super::stop_timer(super::Timer::Update);
    crate::ui::update::closed();
    if let Some(w) = WIN.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        // (its short way out: fade.rs)
        super::fade::fade_out(w.surface);
    }
}

/// Downloads and installs on a thread of its own, while the window shows that it is working.
fn start_work() {
    let url = WIN.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let w = g.as_mut()?;
        w.view.page = Page::Working;
        w.view.hover = None;
        w.started = Instant::now();
        // (the bar's frames come with it: `pace`)
        w.render();
        Some(w.release.clone())
    });
    let Some(release) = url else { return };
    AUTOSTART.store(super::autostart_on(), Ordering::SeqCst);
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let ok = fetch_and_replace(&release);
        // (long enough to be seen, when the download takes a blink)
        std::thread::sleep(std::time::Duration::from_millis(900).saturating_sub(t0.elapsed()));
        super::update_done(ok);
    });
}

/// Who signed an app, as macOS writes it ("identifier … and certificate leaf = H"…"").
fn signer(app: &Path) -> Option<String> {
    let out = Command::new("/usr/bin/codesign").args(["-d", "-r-"]).arg(app).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    let req = text.lines().find_map(|l| l.split_once("designated => ").map(|(_, r)| r.trim().to_string()))?;
    // (a signature that is only a hash of the program itself names no signer)
    (!req.starts_with("cdhash")).then_some(req)
}

/// Whether this copy can be replaced by a downloaded one: it is an app bundle signed by a
/// signer (an update must come from the same one).
fn in_place() -> bool {
    super::setup::bundle().map(|me| signer(&me).is_some()).unwrap_or(false)
}

/// The SHA-256 of a file, as 64 hex digits.
fn sha256(file: &Path) -> Option<String> {
    let out = Command::new("/usr/bin/shasum").args(["-a", "256"]).arg(file).output().ok().filter(|o| o.status.success())?;
    String::from_utf8_lossy(&out.stdout).split_whitespace().next().map(|h| h.to_string())
}

/// The work: download the zip, check it against the release's checksum, unpack it, check that
/// the app in it is whole and signed by the signer of this copy, and put it where this copy is.
fn fetch_and_replace(release: &Release) -> bool {
    let url = release.url.as_str();
    let Some(me) = super::setup::bundle() else { return false };
    // (a folder of its own, that only this user may enter)
    let dir = unique(&std::env::temp_dir(), "skyshot-update");
    {
        use std::os::unix::fs::DirBuilderExt;
        if std::fs::DirBuilder::new().mode(0o700).create(&dir).is_err() {
            return false;
        }
    }
    let ok = (|| -> Option<()> {
        let zip = dir.join("Skyshot-mac.zip");
        // (at most 100 MB, over https only, redirects included)
        Command::new("/usr/bin/curl")
            .args(["-fsSL", "--max-time", "180", "--max-filesize", "100000000", "--proto", "=https", "--proto-redir", "=https", "-A", "Skyshot", "-o"])
            .arg(&zip)
            .arg(url)
            .status()
            .ok()
            .filter(|s| s.success())?;
        // The file is the one GitHub lists for the release: its checksum is the listed one.
        if !upd::digest_matches(release, sha256(&zip).as_deref()) {
            super::log("update: the download's checksum is not the release's: refused");
            return None;
        }
        // Only an app, and not too much of it, is unpacked: every entry inside Skyshot.app,
        // none climbing out, and at most 300 MB in all.
        if !zip_is_sound(&zip) {
            super::log("update: the download holds something other than the app, or too much: refused");
            return None;
        }
        Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(&zip).arg(&dir).status().ok().filter(|s| s.success())?;
        let new = dir.join("Skyshot.app");
        // Whole, and Skyshot's own: nothing else is ever put in this copy's place.
        Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(&new).status().ok().filter(|s| s.success())?;
        let (mine, theirs) = (signer(&me)?, signer(&new)?);
        if mine != theirs {
            super::log("update: the download is not signed by this copy's signer: refused");
            return None;
        }
        // And it is the version that was offered, of this app.
        let (id, version) = (plist(&new, "CFBundleIdentifier")?, plist(&new, "CFBundleShortVersionString")?);
        if id != "com.zoranmod.skyshot" || version != release.version {
            super::log(&format!("update: the download is {id} {version}, not com.zoranmod.skyshot {}: refused", release.version));
            return None;
        }
        replace(&me, &new, &mine, &release.version).then_some(())
    })()
    .is_some();
    let _ = std::fs::remove_dir_all(&dir);
    ok
}

/// A value from an app's Info.plist.
fn plist(app: &Path, key: &str) -> Option<String> {
    let out = Command::new("/usr/libexec/PlistBuddy").arg("-c").arg(format!("Print :{key}")).arg(app.join("Contents/Info.plist")).output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Whether the zip holds only Skyshot.app and not too much of it (looked at before unpacking).
fn zip_is_sound(zip: &Path) -> bool {
    let Ok(list) = Command::new("/usr/bin/zipinfo").arg("-1").arg(zip).output() else { return false };
    if !list.status.success() {
        return false;
    }
    let names = String::from_utf8_lossy(&list.stdout);
    let mut n = 0;
    for name in names.lines() {
        n += 1;
        if !name.starts_with("Skyshot.app/") || name.split('/').any(|part| part == "..") || n > 10_000 {
            return false;
        }
    }
    // (the last line of `zipinfo -t`: "N files, X bytes uncompressed, ...")
    let Ok(t) = Command::new("/usr/bin/zipinfo").arg("-t").arg(zip).output() else { return false };
    let total = String::from_utf8_lossy(&t.stdout);
    let bytes = total.split(',').find(|p| p.contains("bytes uncompressed")).and_then(|p| p.split_whitespace().next()).and_then(|v| v.parse::<u64>().ok());
    n > 0 && matches!(bytes, Some(b) if b <= 300_000_000)
}

/// A path beside `parent` that nothing else has: `base` and a random part.
pub fn unique(parent: &Path, base: &str) -> std::path::PathBuf {
    loop {
        let p = parent.join(format!("{base}-{}", crate::sync::proto::hex(&crate::sync::proto::random::<8>())));
        if !p.exists() {
            return p;
        }
    }
}

/// Where Skyshot writes down which copy stepped aside for which version (see `forget_backup`).
fn record() -> std::path::PathBuf {
    config::dir().join("replaced.txt")
}

/// Remembers the copy that stepped aside (`old`) and the version that took its place: once
/// that version has started, the old copy is thrown away, and only that one.
pub fn remember_backup(old: &Path, version: &str) {
    let _ = std::fs::create_dir_all(config::dir());
    config::write_safely(&record(), format!("{}\n{version}\n", old.display()).as_bytes());
}

/// Puts the new app where this copy is. The old one steps aside first, under a name of its
/// own, and stays there until the new one has started (see `forget_backup`); it comes back if
/// the new one cannot take its place or is not whole and Skyshot's own once it is there.
fn replace(me: &Path, new: &Path, signer_of_me: &str, version: &str) -> bool {
    let Some(parent) = me.parent() else { return false };
    let fresh = unique(parent, ".Skyshot.app.updating");
    let old = unique(parent, ".Skyshot.app.old");
    let copied = Command::new("/usr/bin/ditto").arg(new).arg(&fresh).status().map(|s| s.success()).unwrap_or(false);
    if !copied || std::fs::rename(me, &old).is_err() {
        let _ = std::fs::remove_dir_all(&fresh);
        return false;
    }
    let back = || {
        let _ = std::fs::remove_dir_all(me);
        let _ = std::fs::rename(&old, me);
        let _ = std::fs::remove_dir_all(&fresh);
    };
    if std::fs::rename(&fresh, me).is_err() {
        back();
        return false;
    }
    // (checked again where it now is: the copy that will run)
    let whole = Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(me).status().map(|s| s.success()).unwrap_or(false);
    // (and it is still this app, in the version that was offered)
    let same = plist(me, "CFBundleIdentifier").as_deref() == Some("com.zoranmod.skyshot") && plist(me, "CFBundleShortVersionString").as_deref() == Some(version);
    if !whole || !same || signer(me).as_deref() != Some(signer_of_me) {
        super::log("update: the copy in place is not whole or not Skyshot's own: put back");
        back();
        return false;
    }
    remember_backup(&old, version);
    true
}

/// The copy that an update or the installer replaced is thrown away once the version that
/// took its place has started (called when Skyshot starts): only the one written down for
/// this version, beside this copy. (An older Skyshot's fixed-name backup goes too, but only if
/// it is an older Skyshot.)
pub fn forget_backup() {
    // (the Mac App Store build has no updater: the App Store updates it. Nothing here runs
    // there, and what only this called is left out of it)
    #[cfg(feature = "appstore")]
    return;
    let Some(me) = super::setup::bundle() else { return };
    let Some(parent) = me.parent() else { return };
    if let Ok(t) = std::fs::read_to_string(record()) {
        let mut lines = t.lines();
        let (old, version) = (std::path::PathBuf::from(lines.next().unwrap_or_default()), lines.next().unwrap_or_default().to_string());
        if version == upd::current() {
            let ours = old.parent() == Some(parent) && old.file_name().map(|n| n.to_string_lossy().starts_with(".Skyshot.app.old-")).unwrap_or(false);
            if ours && old.exists() {
                let _ = std::fs::remove_dir_all(&old);
                super::log("update: the replaced copy is gone now that this one runs");
            }
            let _ = std::fs::remove_file(record());
        }
    }
    let legacy = parent.join(".Skyshot.app.old");
    if legacy.exists() && plist(&legacy, "CFBundleIdentifier").as_deref() == Some("com.zoranmod.skyshot") {
        if plist(&legacy, "CFBundleShortVersionString").map(|v| upd::newer(upd::current(), &v)).unwrap_or(false) {
            let _ = std::fs::remove_dir_all(&legacy);
            super::log("update: an older Skyshot's replaced copy is gone");
        }
    }
}

/// The download is over (on the main thread): the new version starts, or the window says
/// that it could not be done.
pub fn finished(ok: bool) {
    // (the Mac App Store build has no updater: the App Store updates it. Nothing here runs
    // there, and what only this called is left out of it)
    #[cfg(feature = "appstore")]
    return;
    super::log(&format!("update: new version in place: {ok}"));
    if !ok {
        WIN.with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                if let Some(w) = g.as_mut() {
                    w.view.page = Page::Failed;
                    w.render();
                }
            }
        });
        return;
    }
    close();
    restart();
}

/// Starts the copy that is now in this one's place, and leaves.
fn restart() {
    let Some(me) = super::setup::bundle() else { return };
    // (a test only says so, unless SKYSHOT_UPDATE_RESTART asks for the real thing)
    if super::test_env("SKYSHOT_UPDATE_TEST").is_some() && super::test_env("SKYSHOT_UPDATE_RESTART").is_none() {
        super::log(&format!("update: would restart {} (start at login: {})", me.display(), AUTOSTART.load(Ordering::SeqCst)));
        super::later(0.5, super::quit);
        return;
    }
    // (as the installer starts it: the new copy signs itself up to start at login again;
    // when it did not start at login, nothing about that is touched)
    if AUTOSTART.load(Ordering::SeqCst) {
        super::start_successor(&me, &["--after-install", "on"]);
    } else {
        super::start_successor(&me, &[]);
    }
}

/// The timer of the travelling bar.
pub fn tick() {
    // (the Mac App Store build has no updater: the App Store updates it. Nothing here runs
    // there, and what only this called is left out of it)
    #[cfg(feature = "appstore")]
    return;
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

/// For the tests: `SKYSHOT_UPDATE_TEST=folder` answers the window by itself (Update, or Later
/// with `SKYSHOT_UPDATE_ANSWER=later`) and saves a picture of the screen at each page.
fn test_drive() {
    // (`SKYSHOT_UPDATE_NEWS=1`: what is new, scrolled by the wheel and the keys, then closed)
    if super::test_env("SKYSHOT_UPDATE_NEWS").is_some() {
        let say = |what: &str| {
            let st = WIN.with(|c| c.borrow().as_ref().map(|w| (w.release.news.len(), w.news.len(), scroll_max(&w.news), w.scroll, w.surface.h)));
            super::log(&format!("update news test: {what}: (versions, lines, last first line, scrolled, window px) {st:?}"));
        };
        say("opened");
        let key = |code: u16| event(Ev::Key(super::surface::KeyEv { code, chars: String::new(), plain: String::new(), cmd: false, shift: false, ctrl: false, opt: false }));
        event(Ev::Wheel(-1.0, false));
        say("a notch of the wheel down");
        for _ in 0..8 {
            event(Ev::Wheel(-3.0, true));
        }
        say("a trackpad down");
        key(119);
        say("End");
        key(126);
        say("Up");
        key(115);
        say("Home");
        super::later(0.5, || {
            close();
            super::log(&format!("update news test: closed {}", WIN.with(|c| c.borrow().is_none())));
        });
        return;
    }
    let Some(dir) = super::test_env("SKYSHOT_UPDATE_TEST").map(PathBuf::from) else { return };
    let _ = std::fs::create_dir_all(&dir);
    let snap = move |name: &str| {
        if let Some(s) = capture::screens().first() {
            if let Some((w, h, px)) = capture::capture_points(s.x, s.y, s.w, s.h) {
                let img = crate::output::Image { w: w as u32, h: h as u32, px };
                let _ = std::fs::write(dir.join(name), crate::output::encode_png(&img).unwrap_or_default());
            }
        }
    };
    let later_answer = super::test_env("SKYSHOT_UPDATE_ANSWER").ok_or(()).map(|a| a == "later").unwrap_or(false);
    let (a, b, c) = (snap.clone(), snap.clone(), snap);
    super::later(1.2, move || {
        a("update-1-offer.png");
        if later_answer {
            perform(Act::Later);
            super::log(&format!("update test: later; skipped version is now {:?}", config::get().skipped_version));
            super::later(0.5, super::quit);
        } else {
            perform(Act::Work);
        }
    });
    super::later(1.7, move || {
        if WIN.with(|w| w.borrow().as_ref().map(|w| w.view.page == Page::Working).unwrap_or(false)) {
            b("update-2-working.png")
        }
    });
    super::later(4.0, move || {
        if WIN.with(|w| w.borrow().as_ref().map(|w| w.view.page == Page::Failed).unwrap_or(false)) {
            c("update-3-failed.png");
            super::log("update test: failed page");
            super::quit();
        }
    });
}
