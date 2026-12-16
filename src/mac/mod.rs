//! Skyshot on a Mac: the menu bar icon, the global hotkeys, and what they start.

pub mod audio;
pub mod backdrop;
pub mod byhand;
pub mod capture;
pub mod clip;
pub mod count;
pub mod counttest;
pub mod devices;
pub mod ffi;
pub mod files;
pub mod history;
pub mod markup;
pub mod fly;
pub mod flyout;
pub mod overlay;
pub mod rec;
pub mod thumb;
pub mod quick;
pub mod scroll;
pub mod ocr;
pub mod pick;
pub mod pin;
pub mod print;
pub mod secret;
pub mod settings;
pub mod setside;
pub mod fade;
pub mod perf;
pub mod signal;
pub mod soundtest;
pub mod welcome;
pub mod wholetest;
pub mod selftest;
pub mod setup;
pub mod sound;
pub mod surface;
pub mod text;
pub mod toast;
pub mod trim;
pub mod update;

use crate::{config, draw, icon, output};
use ffi::*;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSObject, NSRect, NSString};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use surface::{Ev, Kind};

/// "⌥⇧4": a shortcut as the Mac writes it. (`mods` holds Carbon's modifier flags, `vk` a
/// virtual key code.)
pub fn hotkey_name(h: config::Hotkey) -> String {
    // (a cleared shortcut: no key)
    if h.is_none() {
        return crate::ui::panel::NO_KEY.to_string();
    }
    let mut s = String::new();
    for (bit, name) in [(0x1000, "⌃"), (0x0800, "⌥"), (0x0200, "⇧"), (0x0100, "⌘")] {
        if h.mods & bit != 0 {
            s.push_str(name);
        }
    }
    s + &key_name(h.vk)
}

/// What is printed on a key (on the U.S. layout), by its virtual key code.
fn key_name(vk: u32) -> String {
    const KEYS: [(u32, &str); 76] = [
        (0, "A"), (1, "S"), (2, "D"), (3, "F"), (4, "H"), (5, "G"), (6, "Z"), (7, "X"), (8, "C"), (9, "V"),
        (11, "B"), (12, "Q"), (13, "W"), (14, "E"), (15, "R"), (16, "Y"), (17, "T"), (18, "1"), (19, "2"), (20, "3"),
        (21, "4"), (22, "6"), (23, "5"), (24, "="), (25, "9"), (26, "7"), (27, "-"), (28, "8"), (29, "0"), (30, "]"),
        (31, "O"), (32, "U"), (33, "["), (34, "I"), (35, "P"), (36, "↩"), (37, "L"), (38, "J"), (39, "'"), (40, "K"),
        (41, ";"), (42, "\\"), (43, ","), (44, "/"), (45, "N"), (46, "M"), (47, "."), (48, "⇥"), (49, "Space"), (50, "`"),
        (51, "⌫"), (53, "Esc"), (96, "F5"), (97, "F6"), (98, "F7"), (99, "F3"), (100, "F8"), (101, "F9"), (103, "F11"), (105, "F13"),
        (107, "F14"), (109, "F10"), (111, "F12"), (113, "F15"), (115, "Home"), (116, "Page Up"), (117, "⌦"), (118, "F4"), (119, "End"), (120, "F2"),
        (121, "Page Down"), (122, "F1"), (123, "←"), (124, "→"), (125, "↓"), (126, "↑"),
    ];
    KEYS.iter().find(|(k, _)| *k == vk).map(|(_, n)| n.to_string()).unwrap_or_else(|| format!("Key {vk}"))
}

/// The switches for trying a build without anyone at the mouse (`SKYSHOT_..._TEST`, the made-up
/// update answer, the test pasteboard, the test install folder) work only when Skyshot is also
/// started with `SKYSHOT_TESTS=1`: an ordinary run ignores them all.
pub fn test_mode() -> bool {
    std::env::var("SKYSHOT_TESTS").map(|v| v == "1").unwrap_or(false)
}

/// A test switch's value, in test mode only.
/// For a test only (`SKYSHOT_FILMED=1`, or `SKYSHOT_FLIGHT_FILMED=1`): Skyshot's moving
/// windows (the card's flying picture, the recording's control and frame) are left in screen
/// captures, so that a film of the screen shows what the eye sees of their motion.
pub fn filmed() -> bool {
    test_env("SKYSHOT_FILMED").is_some() || test_env("SKYSHOT_FLIGHT_FILMED").is_some()
}

pub fn test_env(name: &str) -> Option<String> {
    if test_mode() {
        std::env::var(name).ok()
    } else {
        None
    }
}

/// The timers Skyshot runs: the fade of a note, the clock of a recording.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Timer {
    Note,
    Rec,
    Setup,
    Update,
    Devices,
    Clip,
    History,
    /// The panel's turning mark while an update look is under way.
    Panel,
    /// The Settings window: a slow look at what changed, and its frames while something moves.
    Settings,
    SettingsFrame,
    /// The welcome: a slow look at the permissions, and its frames while something moves.
    Welcome,
    WelcomeFrame,
    /// The overlay's frames while its toolbar glides.
    OverlayFrame,
    /// The history window's frames (turning solid, the sign of a paste).
    HistoryFrame,
    /// The Devices window's frames while the tile under the pointer glides.
    DevicesFrame,
    /// The thumbnail's fade.
    Thumb,
    /// The trim window: a picture read, a film written.
    Trim,
    /// The print window's frames while something glides.
    Print,
    /// For the tests: counts the frames it is given (see `test_frame_rate`).
    Probe,
    /// The control of a whole page scrolled by hand (byhand.rs).
    Hand,
    /// The recording control's frames on its way in from a countdown and on its way out.
    RecFrame,
    /// The frames of the sign that something was done: the chip near the corner, the signs on
    /// pinned pictures (signal.rs).
    Signal,
    /// The frames of windows on their short way out (fade.rs).
    Fade,
    /// The frames of the short list to pick from while something in it moves (pick.rs).
    PickFrame,
}

/// The frames counted by `Timer::Probe`.
static PROBED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

define_class!(
    // The one object the system calls back: the menu bar icon, timers, things put off.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SkyshotTarget"]
    struct Target;

    impl Target {
        #[unsafe(method(statusClicked:))]
        fn status_clicked(&self, _sender: Option<&AnyObject>) {
            status_clicked();
        }

        #[unsafe(method(noteTick:))]
        fn note_tick(&self, _t: Option<&AnyObject>) {
            toast::tick();
        }

        #[unsafe(method(thumbTick:))]
        fn thumb_tick(&self, _t: Option<&AnyObject>) {
            thumb::tick();
        }

        #[unsafe(method(trimTick:))]
        fn trim_tick(&self, _t: Option<&AnyObject>) {
            trim::tick();
        }

        #[unsafe(method(printTick:))]
        fn print_tick(&self, _t: Option<&AnyObject>) {
            print::tick();
        }

        #[unsafe(method(recTick:))]
        fn rec_tick(&self, _t: Option<&AnyObject>) {
            rec::tick();
        }

        #[unsafe(method(recFrame:))]
        fn rec_frame(&self, _t: Option<&AnyObject>) {
            rec::frame();
        }

        #[unsafe(method(signalFrame:))]
        fn signal_frame(&self, _t: Option<&AnyObject>) {
            signal::frame();
        }

        #[unsafe(method(fadeFrame:))]
        fn fade_frame(&self, _t: Option<&AnyObject>) {
            fade::frame();
        }

        #[unsafe(method(pickFrame:))]
        fn pick_frame(&self, _t: Option<&AnyObject>) {
            pick::frame();
        }

        #[unsafe(method(handFrame:))]
        fn hand_frame(&self, _t: Option<&AnyObject>) {
            byhand::frame();
        }

        #[unsafe(method(setupTick:))]
        fn setup_tick(&self, _t: Option<&AnyObject>) {
            setup::tick();
        }

        #[unsafe(method(setupDone:))]
        fn setup_done(&self, ok: &AnyObject) {
            let ok: bool = unsafe { msg_send![ok, boolValue] };
            setup::finished(ok);
        }

        #[unsafe(method(updateTick:))]
        fn update_tick(&self, _t: Option<&AnyObject>) {
            update::tick();
        }

        #[unsafe(method(updateFound:))]
        fn update_found(&self, ptr: &AnyObject) {
            let ptr: usize = unsafe { msg_send![ptr, unsignedLongValue] };
            update::found(ptr);
        }

        #[unsafe(method(updateDone:))]
        fn update_done(&self, ok: &AnyObject) {
            let ok: bool = unsafe { msg_send![ok, boolValue] };
            update::finished(ok);
        }

        #[unsafe(method(historyTick:))]
        fn history_tick(&self, _t: Option<&AnyObject>) {
            history::tick();
        }

        #[unsafe(method(historyFrame:))]
        fn history_frame(&self, _t: Option<&AnyObject>) {
            history::frame();
        }

        #[unsafe(method(devicesFrame:))]
        fn devices_frame(&self, _t: Option<&AnyObject>) {
            devices::frame();
        }

        #[unsafe(method(overlayFrame:))]
        fn overlay_frame(&self, _t: Option<&AnyObject>) {
            overlay::frame();
        }

        #[unsafe(method(probeTick:))]
        fn probe_tick(&self, _t: Option<&AnyObject>) {
            PROBED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }

        #[unsafe(method(welcomeTick:))]
        fn welcome_tick(&self, _t: Option<&AnyObject>) {
            welcome::watch();
        }

        #[unsafe(method(welcomeFrame:))]
        fn welcome_frame(&self, _t: Option<&AnyObject>) {
            welcome::frame();
        }

        #[unsafe(method(settingsTick:))]
        fn settings_tick(&self, _t: Option<&AnyObject>) {
            settings::watch();
        }

        #[unsafe(method(settingsFrame:))]
        fn settings_frame(&self, _t: Option<&AnyObject>) {
            settings::frame();
        }

        #[unsafe(method(panelTick:))]
        fn panel_tick(&self, _t: Option<&AnyObject>) {
            flyout::tick();
        }

        #[unsafe(method(clipTick:))]
        fn clip_tick(&self, _t: Option<&AnyObject>) {
            clip::tick();
        }

        #[unsafe(method(clipArrived:))]
        fn clip_arrived(&self, ptr: &AnyObject) {
            let ptr: usize = unsafe { msg_send![ptr, unsignedLongValue] };
            clip::put(ptr);
        }

        #[unsafe(method(pictureArrived:))]
        fn picture_arrived(&self, ptr: &AnyObject) {
            let ptr: usize = unsafe { msg_send![ptr, unsignedLongValue] };
            clip::put_picture(ptr);
        }

        #[unsafe(method(takenOut:))]
        fn taken_out(&self, ptr: &AnyObject) {
            let ptr: usize = unsafe { msg_send![ptr, unsignedLongValue] };
            devices::taken_out_ask(ptr);
        }

        #[unsafe(method(pinArrived:))]
        fn pin_arrived(&self, ptr: &AnyObject) {
            let ptr: usize = unsafe { msg_send![ptr, unsignedLongValue] };
            pin::arrived(ptr);
        }

        #[unsafe(method(devicesTick:))]
        fn devices_tick(&self, _t: Option<&AnyObject>) {
            devices::tick();
        }

        #[unsafe(method(devicesJoined:))]
        fn devices_joined(&self, ptr: &AnyObject) {
            let ptr: usize = unsafe { msg_send![ptr, unsignedLongValue] };
            devices::joined(ptr);
        }

        #[unsafe(method(recDone:))]
        fn rec_done(&self, ok: &AnyObject) {
            let ok: bool = unsafe { msg_send![ok, boolValue] };
            rec::finished(ok);
        }

        #[unsafe(method(scrollDone:))]
        fn scroll_done(&self, ptr: &AnyObject) {
            let ptr: usize = unsafe { msg_send![ptr, unsignedLongValue] };
            scroll::finished(ptr);
        }

        #[unsafe(method(later:))]
        fn later(&self, id: &AnyObject) {
            let id: isize = unsafe { msg_send![id, integerValue] };
            if let Some(f) = LATER.with(|l| l.borrow_mut().remove(&id)) {
                f();
            }
        }
    }
);

thread_local! {
    /// For the trim test: the span the handles were put on.
    static TRIM_SPAN: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    static TARGET: RefCell<Option<Retained<Target>>> = const { RefCell::new(None) };
    static STATUS: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    static TIMERS: RefCell<HashMap<Timer, Retained<AnyObject>>> = RefCell::new(HashMap::new());
    static LATER: RefCell<HashMap<isize, Box<dyn FnOnce()>>> = RefCell::new(HashMap::new());
    static NEXT: Cell<isize> = const { Cell::new(1) };
    static HOTKEYS: RefCell<Vec<Ref>> = const { RefCell::new(Vec::new()) };
    /// Whether the system's question about seeing the screen was already put in this run.
    static ASKED: Cell<bool> = const { Cell::new(false) };
    static LOCK: RefCell<Option<std::fs::File>> = const { RefCell::new(None) };
    /// Whether the panel was open when a button went down on the menu bar icon (the panel may
    /// be gone by the time the click is let go: that click is to close it, not to open it again).
    static OPEN_AT_PRESS: Cell<Option<bool>> = const { Cell::new(None) };
}

/// The target's address, for the threads that report back to the main one.
static TARGET_PTR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Calls one of the target's methods on the main thread, from any thread.
fn on_main(sel: objc2::runtime::Sel, value: usize) {
    let t = TARGET_PTR.load(std::sync::atomic::Ordering::SeqCst) as *const AnyObject;
    if t.is_null() {
        return;
    }
    unsafe {
        let num: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithUnsignedLong: value];
        let _: () = msg_send![t, performSelectorOnMainThread: sel, withObject: &*num, waitUntilDone: false];
    }
}

/// A recording's file is written (said by the thread that wrote it).
pub fn rec_done(ok: bool) {
    on_main(sel!(recDone:), ok as usize);
}

/// A look for a newer version is over (said by its thread; `ptr` carries what it found).
pub fn update_found(ptr: usize) {
    on_main(sel!(updateFound:), ptr);
}

/// The new version is in place, or is not (said by the thread that fetched it).
pub fn update_done(ok: bool) {
    on_main(sel!(updateDone:), ok as usize);
}

/// Lets go of the single-instance lock, so that the new version can start while this one is
/// still on its way out.
/// Asks macOS for Accessibility (for scrolling capture): it puts Skyshot on that settings
/// page's list, and the first time it shows its own question.
pub fn ask_accessibility() {
    unsafe {
        let key = kAXTrustedCheckOptionPrompt as *const AnyObject;
        let yes: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithBool: true];
        let opts: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionaryWithObject: &*yes, forKey: key];
        AXIsProcessTrustedWithOptions(Retained::as_ptr(&opts) as Ref);
    }
}

/// Starts `app` as the copy that carries on (after an update, or a restart for a permission),
/// and leaves once macOS has taken the request. If it would not start it, this copy stays,
/// keeps being the one that runs, and says so: false then.
pub fn start_successor(app: &std::path::Path, args: &[&str]) -> bool {
    release_instance_lock();
    let ok = std::process::Command::new("/usr/bin/open").arg("-n").arg(app).arg("--args").args(args).status().map(|s| s.success()).unwrap_or(false);
    if ok {
        later(0.3, quit);
        return true;
    }
    single_instance();
    log(&format!("could not start {}", app.display()));
    notify("Skyshot could not start again", "It keeps running as it is. Quit it and open it again by hand.");
    false
}

pub fn release_instance_lock() {
    LOCK.with(|l| *l.borrow_mut() = None);
}

/// Copied text arrived from another computer (said by the connection's thread).
pub fn clip_arrived(ptr: usize) {
    on_main(sel!(clipArrived:), ptr);
}

/// A screenshot arrived from another computer (said by the connection's thread).
pub fn picture_arrived(ptr: usize) {
    on_main(sel!(pictureArrived:), ptr);
}

/// Another computer took this one out of the group (said by a connection's thread; `ptr`
/// carries its name).
pub fn taken_out(ptr: usize) {
    on_main(sel!(takenOut:), ptr);
}

/// A picture came from another computer to be pinned here (said by a connection's thread).
pub fn pin_arrived(ptr: usize) {
    on_main(sel!(pinArrived:), ptr);
}

/// Joining a group is over (said by the thread that joined; `ptr` carries how it went).
pub fn devices_joined(ptr: usize) {
    on_main(sel!(devicesJoined:), ptr);
}

thread_local! {
    /// Tells macOS that Skyshot is busy while sharing runs, so that it does not nap it: a
    /// program without a window is slowed down otherwise, and its announcements come late.
    static AWAKE: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// Starts sharing between computers (announcing, listening, connecting) and keeps macOS from
/// napping Skyshot meanwhile. For a computer in a group, at launch; for any, when the Devices
/// window opens.
pub fn start_sharing() {
    if !crate::sync::start() {
        return;
    }
    AWAKE.with(|a| {
        if a.borrow().is_some() {
            return;
        }
        unsafe {
            let info: Retained<AnyObject> = msg_send![class!(NSProcessInfo), processInfo];
            // (user initiated, but the Mac may still go to sleep when it is idle)
            let opts: u64 = 0x00FF_FFFF & !(1 << 20);
            let token: Retained<AnyObject> = msg_send![&*info, beginActivityWithOptions: opts, reason: &*NSString::from_str("Sharing between computers")];
            *a.borrow_mut() = Some(token);
        }
    });
}

/// Stops sharing between computers and lets macOS nap Skyshot again.
pub fn stop_sharing() {
    crate::sync::stop();
    if let Some(token) = AWAKE.with(|a| a.borrow_mut().take()) {
        unsafe {
            let info: Retained<AnyObject> = msg_send![class!(NSProcessInfo), processInfo];
            let _: () = msg_send![&*info, endActivity: &*token];
        }
    }
}

/// The name other computers see for this Mac: the one in System Settings > General > About
/// (sharing reads it from COMPUTERNAME, as on Windows).
fn name_this_mac() {
    if std::env::var_os("COMPUTERNAME").is_some() {
        return;
    }
    let name: Option<String> = unsafe {
        let host: Retained<AnyObject> = msg_send![class!(NSHost), currentHost];
        let n: Option<Retained<NSString>> = msg_send![&*host, localizedName];
        n.map(|n| n.to_string())
    };
    if let Some(n) = name.filter(|n| !n.trim().is_empty()) {
        // (before any other thread runs: sharing's threads start later)
        unsafe { std::env::set_var("COMPUTERNAME", n) };
    }
}

/// The installer has copied the app, or failed to (said by the thread that did it).
pub fn setup_done(ok: bool) {
    on_main(sel!(setupDone:), ok as usize);
}

/// A scrolling capture is over (said by its thread; `ptr` carries the picture).
pub fn scroll_done(ptr: usize) {
    on_main(sel!(scrollDone:), ptr);
}

fn target() -> Option<Retained<Target>> {
    TARGET.with(|t| t.borrow().clone())
}

/// Sends an event of a window to the part of Skyshot the window belongs to.
pub fn dispatch(kind: Kind, ev: Ev) {
    match kind {
        Kind::Overlay => overlay::event(ev),
        Kind::Panel => flyout::event(ev),
        Kind::Note => toast::event(ev),
        Kind::Pill | Kind::Frame => rec::event(kind, ev),
        Kind::Setup => setup::event(ev),
        Kind::Update => update::event(ev),
        Kind::Devices => devices::event(ev),
        Kind::History => history::event(ev),
        Kind::Settings => settings::event(ev),
        Kind::SettingsLive => settings::side_event(ev),
        Kind::Welcome => welcome::event(ev),
        Kind::Pinned(id) => pin::event(id, ev),
        Kind::Thumb => thumb::event(ev),
        Kind::Flight => thumb::fly_event(ev),
        Kind::Trim => trim::event(ev),
        Kind::Pick => pick::event(ev),
        Kind::Print => print::event(ev),
        Kind::Hand => byhand::event(ev),
        Kind::TestPage => wholetest::event(ev),
        Kind::Count(i) => overlay::count_event(i, ev),
        Kind::Signal => signal::event(ev),
    }
}

/// Runs `f` on the main thread after `secs` seconds.
pub fn later(secs: f64, f: impl FnOnce() + 'static) {
    let Some(t) = target() else { return };
    let id = NEXT.with(|n| n.replace(n.get() + 1));
    LATER.with(|l| l.borrow_mut().insert(id, Box::new(f)));
    unsafe {
        let num: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithInteger: id];
        let _: () = msg_send![&*t, performSelector: sel!(later:), withObject: &*num, afterDelay: secs];
    }
}

/// Starts (or restarts) one of the timers, firing every `secs` seconds.
pub fn start_timer(which: Timer, secs: f64) {
    stop_timer(which);
    let Some(t) = target() else { return };
    let sel = match which {
        Timer::Note => sel!(noteTick:),
        Timer::Rec => sel!(recTick:),
        Timer::Setup => sel!(setupTick:),
        Timer::Update => sel!(updateTick:),
        Timer::Devices => sel!(devicesTick:),
        Timer::Clip => sel!(clipTick:),
        Timer::History => sel!(historyTick:),
        Timer::Panel => sel!(panelTick:),
        Timer::Settings => sel!(settingsTick:),
        Timer::SettingsFrame => sel!(settingsFrame:),
        Timer::Welcome => sel!(welcomeTick:),
        Timer::WelcomeFrame => sel!(welcomeFrame:),
        Timer::OverlayFrame => sel!(overlayFrame:),
        Timer::HistoryFrame => sel!(historyFrame:),
        Timer::DevicesFrame => sel!(devicesFrame:),
        Timer::Thumb => sel!(thumbTick:),
        Timer::Trim => sel!(trimTick:),
        Timer::Print => sel!(printTick:),
        Timer::Probe => sel!(probeTick:),
        Timer::Hand => sel!(handFrame:),
        Timer::RecFrame => sel!(recFrame:),
        Timer::Signal => sel!(signalFrame:),
        Timer::Fade => sel!(fadeFrame:),
        Timer::PickFrame => sel!(pickFrame:),
    };
    // Frames (a timer of a frame's length or less) come with the screen's own refresh, as
    // often as it shows a new picture: 120 times a second on a ProMotion screen, 60 on most
    // others. The rest, and a frame timer where that cannot be had, is an ordinary timer.
    if secs <= FRAME_SECS {
        if let Some(link) = unsafe { frame_link(&t, sel) } {
            TIMERS.with(|m| m.borrow_mut().insert(which, link));
            return;
        }
    }
    unsafe {
        let timer: Retained<AnyObject> = msg_send![class!(NSTimer), timerWithTimeInterval: secs, target: &*t, selector: sel, userInfo: std::ptr::null::<AnyObject>(), repeats: true];
        // (in the common modes, so it also fires while a menu or a drag is being tracked)
        let rl: Retained<AnyObject> = msg_send![class!(NSRunLoop), mainRunLoop];
        let _: () = msg_send![&*rl, addTimer: &*timer, forMode: objc2_foundation::NSRunLoopCommonModes];
        TIMERS.with(|m| m.borrow_mut().insert(which, timer));
    }
}

/// The longest timer that is taken for frames (see `start_timer`).
const FRAME_SECS: f64 = 1.0 / 59.0;

/// The range of frame rates a display link may run at (`CAFrameRateRange`).
#[repr(C)]
#[derive(Clone, Copy)]
struct FrameRateRange {
    minimum: f32,
    maximum: f32,
    preferred: f32,
}

unsafe impl objc2::Encode for FrameRateRange {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CAFrameRateRange", &[f32::ENCODING, f32::ENCODING, f32::ENCODING]);
}

/// The screen the pointer is on (the one a frame timer is started for: what moves is under
/// the pointer), or the main screen.
unsafe fn screen_under_pointer() -> Option<Retained<AnyObject>> {
    let p: objc2_foundation::NSPoint = msg_send![class!(NSEvent), mouseLocation];
    let screens: Retained<objc2_foundation::NSArray<AnyObject>> = msg_send![class!(NSScreen), screens];
    for i in 0..screens.count() {
        let sc = screens.objectAtIndex(i);
        let f: NSRect = msg_send![&*sc, frame];
        if p.x >= f.origin.x && p.x < f.origin.x + f.size.width && p.y >= f.origin.y && p.y < f.origin.y + f.size.height {
            return Some(sc);
        }
    }
    msg_send![class!(NSScreen), mainScreen]
}

/// A display link calling `sel` on `t` at each refresh of the screen under the pointer, at
/// the screen's full rate, in the run loop's common modes (it also runs while a menu or a drag
/// is being tracked). None where the system has none.
unsafe fn frame_link(t: &Target, sel: objc2::runtime::Sel) -> Option<Retained<AnyObject>> {
    let screen = screen_under_pointer()?;
    if !msg_send![&*screen, respondsToSelector: sel!(displayLinkWithTarget:selector:)] {
        return None;
    }
    let link: Option<Retained<AnyObject>> = msg_send![&*screen, displayLinkWithTarget: t, selector: sel];
    let link = link?;
    let most: isize = msg_send![&*screen, maximumFramesPerSecond];
    let most = (most.max(60)) as f32;
    let _: () = msg_send![&*link, setPreferredFrameRateRange: FrameRateRange { minimum: 60.0_f32.min(most), maximum: most, preferred: most }];
    let rl: Retained<AnyObject> = msg_send![class!(NSRunLoop), mainRunLoop];
    let _: () = msg_send![&*link, addToRunLoop: &*rl, forMode: objc2_foundation::NSRunLoopCommonModes];
    Some(link)
}

/// For the tests: how many frames a frame timer gives in `secs` seconds (counted while the
/// main loop runs; read it once that time has passed), and the screen's most per second.
pub fn test_frame_rate(secs: f64) {
    PROBED.store(0, std::sync::atomic::Ordering::Relaxed);
    start_timer(Timer::Probe, 0.015);
    let most: isize = unsafe { screen_under_pointer().map(|s| msg_send![&*s, maximumFramesPerSecond]).unwrap_or(0) };
    later(secs, move || {
        stop_timer(Timer::Probe);
        let n = PROBED.load(std::sync::atomic::Ordering::Relaxed);
        log(&format!("frame rate test: {n} frames in {secs} s ({:.0} per second); the screen shows up to {most} per second", n as f64 / secs));
    });
}

/// For the tests: whether that timer runs.
/// For the idle test: the timers running now.
pub fn timers_running() -> Vec<String> {
    TIMERS.with(|m| m.borrow().keys().map(|t| format!("{t:?}")).collect())
}

pub fn timer_on(which: Timer) -> bool {
    TIMERS.with(|m| m.borrow().contains_key(&which))
}

pub fn stop_timer(which: Timer) {
    if let Some(t) = TIMERS.with(|m| m.borrow_mut().remove(&which)) {
        unsafe {
            let _: () = msg_send![&*t, invalidate];
        }
    }
}

/// A small note on screen, in Skyshot's own look (see toast.rs).
pub fn notify(title: &str, text: &str) {
    toast::show(title, text);
}

/// Whether Skyshot may see the screen; when not, asks for it and says where to allow it.
pub fn ensure_allowed() -> bool {
    if capture::allowed() {
        return true;
    }
    // The first time, macOS puts its own question, with a button to the right settings page.
    // After that it stays quiet, so the page is opened here.
    if ASKED.with(|a| a.replace(true)) || !capture::ask() {
        let _ = std::process::Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture").spawn();
    }
    if capture::allowed() {
        return true;
    }
    notify("Skyshot needs permission", "Allow it under Screen Recording, then start it again");
    false
}

/// The whole screen the mouse is on, straight to a file.
pub fn full_save() {
    // (a cancelled capture still fading away goes first: it is not to be in the picture)
    overlay::end_leave();
    if !ensure_allowed() {
        return;
    }
    let Some((shot, screen)) = overlay::grab_screen() else {
        log("full screen: the screen could not be captured");
        return;
    };
    output::PNG_SCALE.store((screen.scale * 100.0).round() as u32, std::sync::atomic::Ordering::Relaxed);
    let Some(img) = output::crop(&shot, 0, 0, shot.w, shot.h, &[]) else { return };
    let Some(path) = output::target(false, "Screenshot", "png", 0) else {
        log("full screen: no place to save (cancelled)");
        return;
    };
    log(&format!("full screen: saving to {}", path.display()));
    let ok = output::encode_png_at(&img, (screen.scale * 100.0).round() as u32).map(|d| config::write_safely(&path, &d)).unwrap_or(false);
    // Always said, whatever the notification setting: nothing else shows that it happened.
    if ok {
        config::count(config::Counted::Shot);
        crate::sound::play(crate::sound::Sound::Shutter);
        fly::fly_from([screen.x, screen.y, screen.w, screen.h]);
        thumb::show(img, screen.scale, "Saved");
    } else {
        crate::sound::play(crate::sound::Sound::Error);
        notify("Skyshot", "The screenshot could not be saved.");
    }
}

const HOTKEY_SCROLL_ESC: u32 = 100;

thread_local! {
    static SCROLL_ESC_HK: Cell<Ref> = const { Cell::new(std::ptr::null()) };
}

/// Registers a temporary permission-free Carbon `Esc` hotkey while scrolling capture runs.
pub fn register_scroll_esc() {
    unregister_scroll_esc();
    let mut out: Ref = std::ptr::null();
    let id = EventHotKeyID { signature: u32::from_be_bytes(*b"Skys"), id: HOTKEY_SCROLL_ESC };
    let err = unsafe { RegisterEventHotKey(53, 0, id, GetApplicationEventTarget(), 0, &mut out) };
    if err == 0 && !out.is_null() {
        SCROLL_ESC_HK.with(|cell| cell.set(out));
    }
}

/// Unregisters the temporary Carbon `Esc` hotkey used during scrolling capture.
pub fn unregister_scroll_esc() {
    let hk = SCROLL_ESC_HK.with(|cell| cell.replace(std::ptr::null()));
    if !hk.is_null() {
        unsafe {
            UnregisterEventHotKey(hk);
        }
    }
}

/// One of the global shortcuts was pressed: its id is its place in `config::hotkeys` plus one
/// (`ui::panel::ACT_*`).
fn hotkey(id: u32) {
    if id == HOTKEY_SCROLL_ESC {
        scroll::request_stop();
        byhand::cancel_from_key();
        return;
    }
    // While recording, any of the hotkeys stops it.
    if rec::active() {
        rec::stop();
        return;
    }
    flyout::close();
    use crate::ui::panel::*;
    match (id as usize).wrapping_sub(1) {
        ACT_HISTORY => history::toggle(),
        ACT_TEXT => overlay::open_text(),
        ACT_FREE => overlay::open_free(),
        ACT_AREA => overlay::open(false),
        ACT_VIDEO => overlay::open(true),
        ACT_FULL if !overlay::is_open() => full_save(),
        ACT_REPEAT if !overlay::is_open() => quick::repeat_area(),
        ACT_WINDOW if !overlay::is_open() => quick::active_window(),
        _ => {}
    }
}

extern "C" fn hotkey_handler(_next: Ref, event: Ref, _user: *mut c_void) -> i32 {
    let mut id = EventHotKeyID { signature: 0, id: 0 };
    let got = unsafe {
        GetEventParameter(event, kEventParamDirectObject, typeEventHotKeyID, std::ptr::null_mut(), size_of::<EventHotKeyID>(), std::ptr::null_mut(), &mut id as *mut _ as *mut c_void)
    };
    if got == 0 {
        hotkey(id.id);
    }
    0
}

/// (Re)registers the global shortcuts from the settings. False when one is taken.
pub fn register_hotkeys() -> bool {
    unregister_hotkeys();
    let mut ok = true;
    // (a cleared shortcut takes no key, and is no failure)
    for (i, h) in config::hotkeys().iter().enumerate().filter(|(_, h)| !h.is_none()) {
        let mut out: Ref = std::ptr::null();
        let id = EventHotKeyID { signature: u32::from_be_bytes(*b"Skys"), id: i as u32 + 1 };
        let err = unsafe { RegisterEventHotKey(h.vk, h.mods, id, GetApplicationEventTarget(), 0, &mut out) };
        if err == 0 && !out.is_null() {
            HOTKEYS.with(|k| k.borrow_mut().push(out));
        } else {
            ok = false;
        }
    }
    ok
}

pub fn unregister_hotkeys() {
    for hk in HOTKEYS.with(|k| std::mem::take(&mut *k.borrow_mut())) {
        unsafe {
            UnregisterEventHotKey(hk);
        }
    }
}

#[link(name = "ServiceManagement", kind = "framework")]
extern "C" {}

/// Starting at login is the app's own entry under Login Items (it shows in System Settings).
fn login_service() -> Option<Retained<AnyObject>> {
    unsafe { msg_send![class!(SMAppService), mainAppService] }
}

/// What macOS says of the login entry: 0 not registered, 1 enabled, 2 waiting for the user's
/// approval, 3 not found; -1 when it cannot be asked.
pub fn login_status() -> isize {
    login_service().map(|s| unsafe { msg_send![&*s, status] }).unwrap_or(-1)
}

/// The first start of a new version in Applications: when it starts at login, its entry is
/// made again. macOS keeps saying the entry is on after the app was replaced, but then does not
/// start it at the next login (an update by an older Skyshot, whose Update did not sign the new
/// copy up again, left it so). The version that did this last is kept in Skyshot's folder.
fn renew_login_after_update() {
    if test_mode() || !setup::is_installed_copy() {
        return;
    }
    let file = config::dir().join("login-version");
    let this = env!("CARGO_PKG_VERSION");
    if std::fs::read_to_string(&file).map(|v| v.trim() == this).unwrap_or(false) {
        return;
    }
    let st = login_status();
    if st == 1 {
        let ok: bool = login_service().map(|s| unsafe { msg_send![&*s, registerAndReturnError: std::ptr::null_mut::<*mut AnyObject>()] }).unwrap_or(false);
        log(&format!("start at login: made again for {this}: {ok}"));
    }
    let _ = std::fs::write(&file, this);
}

pub fn autostart_on() -> bool {
    // (1 is "enabled")
    login_service().map(|s| unsafe { msg_send![&*s, status] }).map(|st: isize| st == 1).unwrap_or(false)
}

pub fn set_autostart(on: bool) {
    let Some(s) = login_service() else { return };
    let ok: bool = unsafe {
        if on {
            msg_send![&*s, registerAndReturnError: std::ptr::null_mut::<*mut AnyObject>()]
        } else {
            msg_send![&*s, unregisterAndReturnError: std::ptr::null_mut::<*mut AnyObject>()]
        }
    };
    if !ok {
        notify("Skyshot", if on { "Starting at login could not be switched on." } else { "Starting at login could not be switched off." });
        return;
    }
    // (2 is "requires approval": macOS waits for the user in Login Items)
    let st: isize = unsafe { msg_send![&*s, status] };
    if on && st == 2 {
        notify("Allow Skyshot in Login Items", "System Settings > General > Login Items: switch Skyshot on");
        unsafe {
            let _: () = msg_send![class!(SMAppService), openSystemSettingsLoginItems];
        }
    }
}

/// A click on the menu bar icon, as on Windows: the left button starts a capture, the right
/// one (or a click with Ctrl held) opens the panel. While recording, any click stops it.
fn status_clicked() {
    if rec::active() {
        rec::stop();
        return;
    }
    if overlay::is_open() {
        return;
    }
    // (4 is the right button let go; Ctrl is bit 18 of the modifiers)
    let right = unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let ev: Option<Retained<AnyObject>> = msg_send![&*app, currentEvent];
        ev.map(|e| {
            let kind: usize = msg_send![&*e, type];
            let flags: usize = msg_send![&*e, modifierFlags];
            kind == 4 || flags & (1 << 18) != 0
        })
        .unwrap_or(false)
    };
    icon_clicked(right);
}

/// A button went down on the menu bar icon: whether the panel is open then is kept, for the
/// click's end (`icon_clicked`).
fn icon_pressed() {
    OPEN_AT_PRESS.with(|o| o.set(Some(flyout::is_open())));
}

/// The click on the icon, once it is let go (the right button opens or closes the panel).
fn icon_clicked(right: bool) {
    let open_at_press = OPEN_AT_PRESS.with(|o| o.take()).unwrap_or(false);
    if !right {
        flyout::close();
        // (a moment for the icon's highlight to leave the screen before it is captured; the
        // overlay covers the menu bar too, so a second click on the icon's spot closes it)
        let at = capture::mouse();
        later(0.08, move || overlay::open_from_icon(at));
        return;
    }
    // (open when the button went down: this click closes it, however long it was held)
    if flyout::is_open() || open_at_press {
        flyout::dismiss();
        return;
    }
    if flyout::just_closed() {
        return;
    }
    open_panel();
}

/// Watches the buttons going down in Skyshot's own windows: one on the menu bar icon notes
/// whether the panel was open (`icon_pressed`). The event goes on unchanged.
fn watch_icon_presses() {
    // (left and right button down)
    let mask: u64 = (1 << 1) | (1 << 3);
    let block = block2::RcBlock::new(|e: *mut AnyObject| -> *mut AnyObject {
        if let Some(ev) = unsafe { e.as_ref() } {
            let win: Option<Retained<AnyObject>> = unsafe { msg_send![ev, window] };
            let icon_win = STATUS.with(|s| {
                let s = s.borrow();
                let item = s.as_ref()?;
                unsafe {
                    let button: Option<Retained<AnyObject>> = msg_send![&**item, button];
                    msg_send![&*button?, window]
                }
            });
            if let (Some(a), Some(b)) = (win, icon_win) {
                if Retained::as_ptr(&a) == Retained::as_ptr(&b) {
                    icon_pressed();
                }
            }
        }
        e
    });
    unsafe {
        let m: Option<Retained<AnyObject>> = msg_send![class!(NSEvent), addLocalMonitorForEventsMatchingMask: mask, handler: &*block];
        // (kept for the life of the program)
        std::mem::forget(m);
    }
}

thread_local! {
    /// The tap that hears pinches (null while there is none), and whether it was already said
    /// that it could not be made.
    static PINCH_TAP: Cell<Ref> = const { Cell::new(std::ptr::null()) };
    static PINCH_REFUSED: Cell<bool> = const { Cell::new(false) };
    /// The pinch going on: the pinned picture it began over (none: it began elsewhere and is
    /// the other program's), and when it was last heard of.
    static PINCH_TO: Cell<Option<(Option<u32>, std::time::Instant)>> = const { Cell::new(None) };
}

/// Pinches on the trackpad, for a pinned picture under the pointer. macOS sends a pinch to the
/// program in front, and a pinned picture never brings Skyshot forward, so its window would
/// not hear of one: a tap on the gestures of the whole session takes those made over a pinned
/// picture (the program in front does not get them) and lets every other one through as it
/// is. It needs the Accessibility permission; without it (or when no tap can be made) a pinch
/// only reaches a picture while a window of Skyshot's is the active one (`magnifyWithEvent:`
/// in surface.rs). Asked again whenever a picture is pinned, in case the permission came later.
pub(crate) fn watch_pinches() {
    if !PINCH_TAP.with(|t| t.get()).is_null() {
        return;
    }
    let said = PINCH_REFUSED.with(|r| r.get());
    // (asked first: making the tap without the permission could bring up macOS's question)
    if !unsafe { AXIsProcessTrusted() } {
        if !said {
            log("pinch: no tap (no Accessibility permission): a pinned picture hears a pinch only while Skyshot is active");
            PINCH_REFUSED.with(|r| r.set(true));
        }
        return;
    }
    unsafe {
        // The session's events, before the programs get them, and able to keep one back;
        // only gestures (29, which a pinch comes as, and 30).
        let port = CGEventTapCreate(1, 0, 0, (1u64 << 29) | (1u64 << 30), pinch_tapped, std::ptr::null_mut());
        if port.is_null() {
            if !said {
                log("pinch: no tap could be made: a pinned picture hears a pinch only while Skyshot is active");
                PINCH_REFUSED.with(|r| r.set(true));
            }
            return;
        }
        let src = CFMachPortCreateRunLoopSource(std::ptr::null(), port, 0);
        if src.is_null() {
            CFRelease(port);
            log("pinch: the tap could not be put on the run loop");
            return;
        }
        CFRunLoopAddSource(CFRunLoopGetMain(), src, kCFRunLoopCommonModes);
        CFRelease(src);
        CGEventTapEnable(port, true);
        // (the port is kept for as long as Skyshot runs)
        PINCH_TAP.with(|t| t.set(port));
        log("pinch: a tap made: a pinned picture under the pointer hears a pinch whichever program is active");
    }
}

/// (main thread, from the run loop) A gesture of the session. A pinch that began over a pinned
/// picture zooms it and is kept back (null); everything else goes on as it came.
extern "C" fn pinch_tapped(_proxy: Ref, kind: u32, ev: Ref, _user: *mut c_void) -> Ref {
    // macOS switched the tap off (Skyshot was slow to answer, or the user's input did it): on again.
    if kind == 0xFFFF_FFFE || kind == 0xFFFF_FFFF {
        let port = PINCH_TAP.with(|t| t.get());
        if !port.is_null() {
            unsafe { CGEventTapEnable(port, true) };
        }
        PINCH_TO.with(|t| t.set(None));
        log(&format!("pinch: the tap was switched off ({kind:#x}) and is on again"));
        return ev;
    }
    if ev.is_null() || pin::count() == 0 {
        return ev;
    }
    // What kind of gesture it is, as AppKit reads it: only a pinch (30) is looked at, the
    // beginnings and ends of gestures, turning, the smart zoom and the rest are not.
    let (m, phase): (f64, usize) = unsafe {
        let ns: Option<Retained<AnyObject>> = msg_send![class!(NSEvent), eventWithCGEvent: ev];
        let Some(ns) = ns else { return ev };
        let t: usize = msg_send![&*ns, type];
        if t != 30 {
            return ev;
        }
        (msg_send![&*ns, magnification], msg_send![&*ns, phase])
    };
    // Whose pinch it is, is settled where it begins (phase 1) and holds until it ends (8) or
    // is called off (16), so one program gets all of it. A pinch whose beginning was not
    // heard, or one without phases, is judged by where the pointer is now.
    let now = std::time::Instant::now();
    let to = match PINCH_TO.with(|t| t.get()) {
        Some((to, at)) if phase & 1 == 0 && now.duration_since(at).as_secs_f64() < 1.0 => to,
        _ => {
            let (x, y) = capture::mouse();
            pin::at(x, y)
        }
    };
    PINCH_TO.with(|t| t.set(if phase == 0 || phase & (8 | 16) != 0 { None } else { Some((to, now)) }));
    let Some(id) = to else { return ev };
    if m != 0.0 && m.is_finite() {
        pin::pinch(id, m);
    }
    std::ptr::null()
}

/// Opens the panel under the menu bar icon.
fn open_panel() {
    // Under the icon: the middle of its button, and the bottom edge of the menu bar.
    let at = STATUS.with(|s| {
        let s = s.borrow();
        let item = s.as_ref()?;
        unsafe {
            let button: Option<Retained<AnyObject>> = msg_send![&**item, button];
            let win: Option<Retained<AnyObject>> = msg_send![&*button?, window];
            let f: NSRect = msg_send![&*win?, frame];
            let main_h = capture::screens().first().map(|s| s.h)?;
            Some((f.origin.x + f.size.width / 2.0, main_h - f.origin.y))
        }
    });
    let (x, y) = at.unwrap_or_else(capture::mouse);
    flyout::open(x, y);
}

/// The menu bar icon: the feather, drawn in code.
fn add_status_item() {
    unsafe {
        let bar: Retained<AnyObject> = msg_send![class!(NSStatusBar), systemStatusBar];
        let item: Retained<AnyObject> = msg_send![&*bar, statusItemWithLength: -2.0f64];
        let button: Option<Retained<AnyObject>> = msg_send![&*item, button];
        if let (Some(button), Some(t)) = (button, target()) {
            // 18 points high, drawn at three pixels to the point so it is sharp on any screen.
            let (pt, k) = (18.0, 3.0);
            let size = (pt * k) as u32;
            if let Some(mut pix) = tiny_skia::Pixmap::new(size, size) {
                // The feather has air around it on its grid; in the menu bar it fills the square.
                let z = icon::ZOOM;
                let off = -(z - 1.0) / 2.0 * size as f32;
                draw::draw_logo(&mut pix.as_mut(), off, off, size as f32 * z);
                if let Some(img) = surface::image(pix.data(), size as usize, size as usize, k) {
                    let _: () = msg_send![&*button, setImage: &*img];
                }
            }
            let _: () = msg_send![&*button, setTarget: &*t];
            let _: () = msg_send![&*button, setAction: sel!(statusClicked:)];
            // (on the left and on the right button, when it is let go)
            let _: isize = msg_send![&*button, sendActionOn: (1usize << 2) | (1 << 4)];
            let _: () = msg_send![&*button, setToolTip: &*NSString::from_str("Skyshot")];
        }
        STATUS.with(|s| *s.borrow_mut() = Some(item));
    }
    watch_icon_presses();
    watch_pinches();
}

pub fn quit() {
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![&*app, terminate: std::ptr::null::<AnyObject>()];
    }
}

/// True when this is the only Skyshot running (a lock on a file says so).
fn single_instance() -> bool {
    let dir = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support/Skyshot");
    let _ = std::fs::create_dir_all(&dir);
    let Ok(f) = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(dir.join("running.lock")) else { return true };
    let free = f.try_lock().is_ok();
    LOCK.with(|l| *l.borrow_mut() = Some(f));
    free
}

pub fn run() {
    // (a fresh copy asked by the welcome what it is allowed: it answers and leaves at once)
    if std::env::args().nth(1).as_deref() == Some("--access-probe") {
        welcome::access_probe();
        return;
    }
    // (the reader of the history's pictures, in a process of its own: ocr.rs `helper_main`)
    if std::env::args().nth(1).as_deref() == Some(ocr::HELPER_ARG) {
        ocr::helper_main();
        return;
    }
    // (first of all: even a test render of the panel asks sharing for its view, and sharing
    // keeps the name it sees first)
    name_this_mac();
    draw::set_theme(config::get().theme);
    // (the test renders can ask for a theme: SKYSHOT_THEME=0, 1 or 2)
    if let Some(t) = std::env::var("SKYSHOT_THEME").ok().and_then(|v| v.parse().ok()) {
        draw::set_theme(t);
    }
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 && selftest::run(&args[1], &args[2]) {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else { return };
    // (Reduce motion is followed from the start, not only once Settings has been opened; each
    // window looks again when it opens)
    crate::ui::anim::set_reduced(settings::reduce_motion());
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        // No Dock icon and no menu of its own: it lives in the menu bar.
        let _: bool = msg_send![&*app, setActivationPolicy: 1isize];
        let this: Allocated<Target> = Target::alloc(mtm);
        let t: Retained<Target> = msg_send![this, init];
        TARGET_PTR.store(Retained::as_ptr(&t) as usize, std::sync::atomic::Ordering::SeqCst);
        TARGET.with(|c| *c.borrow_mut() = Some(t));
        // Opened from outside Applications: the installer's window comes first. It either
        // starts the installed copy and quits this one, or carries on from here.
        if setup::should_offer() {
            setup::open();
        } else {
            start_in_place();
        }
        let _: () = msg_send![&*app, run];
    }
}

/// Skyshot proper: the menu bar icon, the hotkeys, and what the command line asked for.
pub fn start_in_place() {
    let args: Vec<String> = std::env::args().collect();
    if !single_instance() {
        quit();
        return;
    }
    // (a history that is not kept starts its run here, not at its first use: only in the copy
    // that runs, so a copy whose installer is still open never takes the list over from it)
    crate::history::start();
    // (the sounds made now, while nothing waits: the first is heard on time)
    crate::sound::warm();
    // Skyshot's own folder (settings, the clipboard history and its pictures, the group's key)
    // is for this user only: nothing inside it can be read by another, whatever a file's own
    // permissions say.
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = config::dir();
        let _ = std::fs::create_dir_all(&dir);
        if std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).is_err() {
            log("Skyshot's folder could not be made private");
        }
    }
    unsafe {
        let spec = EventTypeSpec { class: kEventClassKeyboard, kind: kEventHotKeyPressed };
        InstallEventHandler(GetApplicationEventTarget(), hotkey_handler, 1, &spec, std::ptr::null_mut(), std::ptr::null_mut());
    }
    add_status_item();
    let keys_ok = register_hotkeys();
    settings::sync_motion();
    // (the Mac App Store build: the folders picked before are opened again)
    #[cfg(feature = "appstore")]
    {
        let (ok, all) = files::restore_access();
        log(&format!("store build: folders opened again {ok} of {all}"));
    }
    log(&format!("started; hotkeys registered: {keys_ok}; screen access: {}", capture::allowed()));
    if !keys_ok {
        later(0.5, || notify("A shortcut is taken", "Open Settings → Shortcuts to choose a new shortcut."));
    }
    // Started by the installer: it says whether Skyshot is to start at login (only the
    // installed copy can sign itself up for that).
    if args.len() == 3 && args[1] == "--after-install" {
        set_autostart(args[2] == "on");
        let _ = std::fs::write(config::dir().join("login-version"), env!("CARGO_PKG_VERSION"));
    } else {
        renew_login_after_update();
    }
    // The first start after a fresh install: the welcome (it has the permissions as a step of
    // its own). `--welcome N` opens it on step N (after a restart for a permission).
    let welcome_at = if args.len() == 3 && args[1] == "--welcome" {
        args[2].parse().ok()
    } else if crate::ui::welcome::HERE && config::fresh() {
        Some(0)
    } else {
        None
    };
    if let Some(page) = welcome_at {
        later(0.8, move || welcome::open(page));
    }
    // The first run: macOS asks whether Skyshot may see the screen.
    if !capture::allowed() && welcome_at.is_none() {
        later(0.6, || {
            ensure_allowed();
        });
    }
    // A look for a newer version: a little after starting, and then once a day.
    later(4.0, update::daily);
    update::forget_backup();
    // Sharing between computers runs whenever this one is in a group.
    if crate::sync::view().in_group {
        start_sharing();
    }
    clip::start();
    // (a settings file that could not be read was kept aside: the user is told)
    for name in crate::config::take_set_aside() {
        log(&format!("settings: {name} could not be read, kept as {name}.bad"));
        crate::notify("Settings could not be read", &format!("{name} was kept as {name}.bad, and Skyshot started with the usual settings for it."));
    }
    tests(&args);
}

/// The switches for trying a build without anyone at the mouse (see each one).
// (the Mac App Store build leaves out the one test that needed it to be unsafe)
#[cfg_attr(feature = "appstore", allow(unused_unsafe))]
fn tests(args: &[String]) {
    unsafe {
        // `SKYSHOT_DEVICES_TEST=add|join|open` with `SKYSHOT_DEVICES_SHOTS=folder`: the
        // Devices window by itself (see devices::test_drive).
        if let Some(dir) = test_env("SKYSHOT_HISTORY_TEST") {
            let dir = std::path::PathBuf::from(dir);
            // (`SKYSHOT_HISTORY_AFTER=seconds`: later, e.g. once a test group is joined)
            let after = test_env("SKYSHOT_HISTORY_AFTER").and_then(|v| v.parse().ok()).unwrap_or(1.5);
            later(after, move || history::test_drive(dir));
        }
        // `SKYSHOT_HISTORY_SEARCH_TEST=1`: the history's search, typed into (markup.rs).
        if test_env("SKYSHOT_HISTORY_SEARCH_TEST").is_some() {
            later(1.0, markup::test_search);
        }
        // `SKYSHOT_MARKUP_TEST=history|card|pin`: Mark up from there (markup.rs).
        if let Some(from) = test_env("SKYSHOT_MARKUP_TEST") {
            later(1.0, move || markup::test_mark_up(from));
        }
        if let Ok(what) = test_env("SKYSHOT_DEVICES_TEST").ok_or(()) {
            let dir = test_env("SKYSHOT_DEVICES_SHOTS").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
            later(0.5, move || devices::test_drive(what, dir));
        }
        // `SKYSHOT_SCROLL_CARD_TEST=1`: the end of a scrolling capture with a made-up page (the
        // card in the corner); with `SKYSHOT_OUT_DIR` and `SKYSHOT_PASTEBOARD` of the test's own
        if test_env("SKYSHOT_SCROLL_CARD_TEST").is_some() {
            later(1.0, scroll::test_finish);
        }
        // `SKYSHOT_SCROLL_TEST=Safari SKYSHOT_SCROLL_TITLE=words`: a scrolling capture of that
        // app's window with those words in its title (the test's own page, nobody else's).
        // (not in the Mac App Store build: it has no Auto, and no scroller to drive)
        #[cfg(not(feature = "appstore"))]
        if let Some(owner) = test_env("SKYSHOT_SCROLL_TEST").ok_or(()).ok() {
            later(1.0, move || {
                let title = test_env("SKYSHOT_SCROLL_TITLE").ok_or(()).unwrap_or_default();
                if title.is_empty() {
                    log("scroll test: SKYSHOT_SCROLL_TITLE is needed (the title of the test's own window)");
                    return;
                }
                let win = overlay::test_window_of(&owner, &title);
                log(&format!("scroll test; accessibility: {}; window of {owner}: {win:?}", AXIsProcessTrusted()));
                if let Some((x, y, w, h)) = win {
                    let k = capture::screen_at(x + w / 2.0, y + h / 2.0).map(|s| s.scale).unwrap_or(2.0);
                    if test_env("SKYSHOT_SCROLL_TOP").is_some() {
                        scroll::test_to_top(x + w * 0.6, y + h / 2.0);
                    }
                    // (the whole window, as a click on it selects it; SKYSHOT_SCROLL_INSET takes a part)
                    if test_env("SKYSHOT_SCROLL_INSET").is_some() {
                        scroll::start(x + 40.0, y + 140.0, w - 80.0, h - 180.0, k);
                    } else {
                        scroll::start(x, y, w, h, k);
                    }
                }
            });
        }
        // `SKYSHOT_SAVE_TEST=1`: saves the full screen, a selection from the overlay and a short
        // film, one after the other, and says in the log what came of each (for trying "Ask
        // where to save each file" together with SKYSHOT_DIALOG_TEST).
        if test_env("SKYSHOT_SAVE_TEST").is_some() {
            log(&format!("save test; ask where to save: {}", config::get().ask_save));
            // (`SKYSHOT_SAVE_TEST=rec` tries the film only)
            let all = test_env("SKYSHOT_SAVE_TEST").ok_or(()).map(|v| v != "rec").unwrap_or(true);
            later(1.0, move || {
                if all {
                    full_save();
                    log("save test: full screen done");
                    overlay::open(false);
                    overlay::test_select(&std::env::temp_dir().join("skyshot-test-crop.png"));
                    overlay::test_save();
                    log(&format!("save test: overlay save done; overlay still open: {}", overlay::is_open()));
                    overlay::test_close();
                    // (`SKYSHOT_SAVE_TEST=pdf` also saves a selection as a PDF)
                    if test_env("SKYSHOT_SAVE_TEST").ok_or(()).map(|v| v == "pdf").unwrap_or(false) {
                        overlay::open(false);
                        overlay::test_select(&std::env::temp_dir().join("skyshot-test-crop.png"));
                        overlay::test_save_pdf();
                        log(&format!("save test: pdf done; overlay still open: {}; the card {:?}, {:?}", overlay::is_open(), thumb::test_card(), thumb::test_state()));
                        if let Some(d) = test_env("SKYSHOT_PDF_CARD") {
                            thumb::test_save(std::path::Path::new(&d));
                        }
                        overlay::test_close();
                    }
                }
                let s = capture::screens()[0];
                rec::start(s.x + 200.0, s.y + 200.0, 480.0, 300.0, s.scale, false);
                later(2.0, rec::stop);
                later(9.0, || {
                    for f in std::fs::read_dir(output::pictures_dir()).into_iter().flatten().flatten() {
                        log(&format!("file {}", f.file_name().to_string_lossy()));
                    }
                    quit();
                });
            });
        }
        // `SKYSHOT_RING_TEST=1` (with the round menu and a kept area in the settings): the
        // overlay opens with the ring and the mouse left still; the log says whether the ring
        // finished opening by itself, then what Esc and Esc again did.
        if test_env("SKYSHOT_RING_TEST").is_some() {
            later(1.0, || {
                log(&format!("ring test: before: open {} rec {} scroll {} allowed {} screen {}", overlay::is_open(), rec::active(), scroll::active(), capture::allowed(), overlay::grab_screen().map(|(s, _)| format!("{}x{}", s.w, s.h)).unwrap_or("none".into())));
                overlay::open(false);
                log(&format!("ring test: opened (open, moving, frames) {:?}", overlay::test_ring(false)));
            });
            later(2.0, || {
                log(&format!("ring test: still mouse (open, moving, frames) {:?}", overlay::test_ring(false)));
                let (n, ms, most) = overlay::test_draws();
                log(&format!("ring test: opening drawn {n} times over {ms:.0} ms ({:.0} per second), the longest drawing {most:.1} ms", if ms > 0.0 { (n.saturating_sub(1)) as f32 * 1000.0 / ms } else { 0.0 }));
            });
            later(2.5, || log(&format!("ring test: Esc (open, moving, frames) {:?}; overlay open {}", overlay::test_ring(true), overlay::is_open())));
            later(3.5, || log(&format!("ring test: Esc again (open, moving, frames) {:?}; overlay open {}", overlay::test_ring(true), overlay::is_open())));
            later(4.5, || {
                overlay::test_close();
                quit();
            });
        }
        // `SKYSHOT_FPS_TEST=seconds`: frames counted for that long, then Skyshot quits; the log
        // says how many came each second and how many the screen can show.
        if let Some(secs) = test_env("SKYSHOT_FPS_TEST").and_then(|v| v.parse::<f64>().ok()) {
            later(0.5, move || test_frame_rate(secs));
            later(secs + 1.0, quit);
        }
        // `SKYSHOT_WHOLE_PAGE_TEST=1` (or `inside`): Whole page, Auto and By hand, over a page
        // of the test's own window; nothing is sent to any other app (see wholetest.rs).
        if test_env("SKYSHOT_WHOLE_PAGE_TEST").is_some() {
            later(1.0, wholetest::run);
        }
        // `SKYSHOT_RCLICK_TEST=1` (with no kept area): the overlay opens and is right-clicked
        // before an area is chosen (it closes, as Esc); then it opens again and the eyedropper
        // is taken out (its pointer is made and asked for); the log says each.
        // `SKYSHOT_LOGIN_TEST=1`: starting at login switched on and off again (SMAppService);
        // the log says its status before, between and after (0 not registered, 1 enabled, 2
        // waiting for the user's approval in Login Items). For trying the sandboxed build.
        if test_env("SKYSHOT_LOGIN_TEST").is_some() {
            later(0.5, || {
                log(&format!("login test: before {}", login_status()));
                set_autostart(true);
                log(&format!("login test: switched on: {}", login_status()));
                set_autostart(false);
                log(&format!("login test: switched off again: {}", login_status()));
                later(0.5, quit);
            });
        }
        // `SKYSHOT_SOUND_TEST=1`: every sound played silently through NSSound, as the sound
        // thread plays it; the log says for each whether it was taken and playing, and its length.
        if test_env("SKYSHOT_SOUND_TEST").is_some() {
            later(0.5, || {
                for s in crate::sound::ALL {
                    let r = sound::test_play(crate::sound::wav(s));
                    log(&format!("sound test: {s:?} (taken, playing, length s) {r:?}"));
                }
                quit();
            });
        }
        // `SKYSHOT_RISE_TEST=1`: Settings, then the welcome, opened; every 20 ms of their first
        // 300 the log says where each window's top is and how solid it is (they fade in and
        // rise 10 points into place in 160 ms, as on Windows).
        if test_env("SKYSHOT_RISE_TEST").is_some() {
            fn watch(name: &'static str, place: fn() -> Option<(f64, f64)>, t0: std::time::Instant, n: u32) {
                if n > 15 {
                    return;
                }
                if let Some((y, a)) = place() {
                    log(&format!("rise test: {name} at {} ms: top {y:.1}, alpha {a:.2}", t0.elapsed().as_millis()));
                }
                later(0.02, move || watch(name, place, t0, n + 1));
            }
            later(0.5, || {
                settings::open(Some(0));
                watch("settings", settings::test_place, std::time::Instant::now(), 0);
            });
            later(1.5, || {
                settings::close();
                welcome::open(0);
                watch("welcome", welcome::test_place, std::time::Instant::now(), 0);
            });
            later(2.5, quit);
        }
        // `SKYSHOT_RESCALE_TEST=1`: Settings, the history and the welcome told that their screen
        // now has another scale (as when one is dragged to another screen), then the one before;
        // the log says each one's buffer, scale and glass after each.
        if test_env("SKYSHOT_RESCALE_TEST").is_some() {
            later(0.5, || {
                settings::open(Some(0));
                history::open();
                welcome::open(0);
            });
            later(1.5, || {
                let all = || format!("settings {:?}, history {:?}, welcome {:?}", settings::test_size(), history::test_size(), welcome::test_size());
                log(&format!("rescale test: as opened: {}", all()));
                let k = capture::screens().first().map(|s| s.scale).unwrap_or(2.0);
                let other = if k > 1.5 { 1.0 } else { 2.0 };
                for (n, at) in [(other, "other"), (k, "back")] {
                    settings::event(surface::Ev::Rescale(n));
                    history::event(surface::Ev::Rescale(n));
                    welcome::event(surface::Ev::Rescale(n));
                    log(&format!("rescale test: at {n} ({at}): {}", all()));
                }
            });
            later(2.5, || {
                settings::close();

                welcome::close();
                quit();
            });
        }
        // `SKYSHOT_CARD_FLIGHT_TEST=1` (with `SKYSHOT_PASTEBOARD`): an area copied from the
        // overlay, and its card's picture flying in from it; the log says where the flying
        // window starts and ends and whether it is kept out of captures (see fly.rs).
        if test_env("SKYSHOT_CARD_FLIGHT_TEST").is_some() {
            fly::live_test();
        }
        // `SKYSHOT_COUNT_TEST=delay|record|cancel`: Delay capture (or Record) counted down
        // over an area of the overlay, and what came of it; `SKYSHOT_LEAVE_TEST=1`: a cancelled
        // capture leaving, and a new one asked for while it leaves. Both log each check and
        // quit (counttest.rs).
        if let Some(how) = test_env("SKYSHOT_COUNT_TEST") {
            counttest::count(how);
        }
        if test_env("SKYSHOT_LEAVE_TEST").is_some() {
            counttest::leave();
        }
        if test_env("SKYSHOT_RCLICK_TEST").is_some() {
            later(1.0, || {
                overlay::open(false);
                log(&format!("rclick test: opened {}", overlay::is_open()));
            });
            later(2.0, || {
                let sel = overlay::test_rclick();
                log(&format!("rclick test: area chosen before {sel}; open after the right-click {}", overlay::is_open()));
            });
            later(3.0, || overlay::open(false));
            later(3.8, || log(&format!("rclick test: eyedropper (made, asked for) {:?}", overlay::test_dropper())));
            later(4.5, || {
                overlay::test_close();
                let before = clip::test_png().map(|p| p.len());
                log(&format!("rclick test: on the test pasteboard before {before:?}"));
                // (a window of the test's own to light up: Settings)
                settings::open(Some(1));
                settings::test_ordinary();
            });
            later(5.0, || {
                overlay::open(false);
                log(&format!("rclick test: windows lit up under the overlay {}", overlay::test_wins()));
            });
            later(5.5, || {
                let at = overlay::test_rclick_where(true);
                log(&format!("rclick test: right-click on a lit window at {at:?}"));
            });
            later(7.0, || {
                let png = clip::test_png();
                let size = png.as_deref().and_then(|p| (p.len() > 24).then(|| (u32::from_be_bytes(p[16..20].try_into().unwrap()), u32::from_be_bytes(p[20..24].try_into().unwrap()))));
                log(&format!("rclick test: open after it {}; copied picture {size:?}", overlay::is_open()));
                overlay::open(false);
            });
            later(8.0, || {
                let at = overlay::test_rclick_where(false);
                log(&format!("rclick test: right-click under no window at {at:?}; open after it {}", overlay::is_open()));
                settings::close();
            });
            later(9.0, || {
                overlay::test_close();
                log(&format!("rclick test: closed {}", !overlay::is_open()));
                quit();
            });
        }
        // `SKYSHOT_BACKDROP_TEST=area|window`: a backdrop chosen and copied, the pasteboard
        // checked, then quits (see backdrop.rs).
        if let Some(how) = test_env("SKYSHOT_BACKDROP_TEST") {
            backdrop::live_test(&how);
        }
        // `SKYSHOT_SETTINGS_KEYS_TEST=1`: Settings on Capture, then by keyboard: Tab, Space
        // (the guide lines over and back), Tab, Shift+Tab, Shift+Tab (round to the last),
        // Ctrl+Tab (the next tab, nothing reached), Return with nothing reached; the log says
        // each step.
        if test_env("SKYSHOT_SETTINGS_KEYS_TEST").is_some() {
            later(1.0, || {
                settings::open(Some(1));
                let say = |what: &str, r: (Option<crate::ui::settings::Item>, usize)| log(&format!("settings keys: {what}: reached {:?}, tab {}", r.0, r.1));
                say("Tab", settings::test_key(48, false, false));
                let g = config::get().guides;
                let r = settings::test_key(49, false, false);
                log(&format!("settings keys: Space: guide lines {g} -> {}", config::get().guides));
                let _ = settings::test_key(36, false, false);
                log(&format!("settings keys: Return: guide lines back to {}", config::get().guides));
                let _ = r;
                say("Tab", settings::test_key(48, false, false));
                say("Shift+Tab", settings::test_key(48, true, false));
                say("Shift+Tab", settings::test_key(48, true, false));
                say("Ctrl+Tab", settings::test_key(48, false, true));
                let c = config::get();
                say("Return with nothing reached", settings::test_key(36, false, false));
                log(&format!("settings keys: nothing changed by it {}", config::get().guides == c.guides && config::get().capture_menu == c.capture_menu));
            });
            later(2.5, quit);
        }
        // `SKYSHOT_TYPES_TEST=1`: where the history would paste (history.rs `types_test`).
        if test_env("SKYSHOT_TYPES_TEST").is_some() {
            later(0.5, history::types_test);
        }
        // `SKYSHOT_SOAK_TEST=rounds`, `SKYSHOT_IDLE_TEST=seconds`: perf.rs.
        if test_env("SKYSHOT_SOAK_TEST").is_some() {
            later(1.5, perf::soak);
        }
        if test_env("SKYSHOT_IDLE_TEST").is_some() {
            later(0.5, perf::idle);
        }
        if test_env("SKYSHOT_SC_COMPARE").is_some() {
            later(1.5, capture::compare_test);
        }
        // `SKYSHOT_VISION_TEST=1`: pictures read as the history reads them (ocr.rs).
        if test_env("SKYSHOT_VISION_TEST").is_some() {
            later(0.5, ocr::vision_test);
        }
        // `SKYSHOT_WEIGHT_TEST=1`: the work of a day, briefly, then Skyshot stays at rest to be
        // measured from outside (threads, memory): a whole screen saved, an area's text read
        // (Copy text), pictures put in the history and read for its search (Vision), a short
        // recording. The log says when each is done ("weight test: ..."); it quits after 120 s.
        if test_env("SKYSHOT_WEIGHT_TEST").is_some() {
            let say = |s: &str| log(&format!("weight test: {s}"));
            later(1.0, move || {
                crate::full_save();
                say("a whole screen saved");
            });
            later(3.0, move || {
                overlay::open(false);
                overlay::test_select(&std::env::temp_dir().join("skyshot-weight-crop.png"));
                overlay::test_ocr();
                say("an area's text asked for");
            });
            later(9.0, move || {
                overlay::close_for_test();
                for i in 0..4u32 {
                    let img = crate::output::Image { w: 800, h: 500, px: (0..800 * 500).flat_map(|p| [((p + i) % 251) as u8, 90, 200, 255]).collect() };
                    if let Some(png) = crate::output::encode_png(&img) {
                        crate::history::add_image(&img, &png, None);
                    }
                }
                crate::history::add("weight test words", None);
                history::open();
                say("pictures in the history, to be read");
            });
            later(14.0, move || {
                history::test_close();
                if let Some(s) = capture::screens().first().copied() {
                    rec::start(s.x + 200.0, s.y + 200.0, 480.0, 300.0, s.scale, false);
                }
                say("recording");
            });
            later(18.0, move || {
                rec::stop();
                say("recording stopped");
            });
            later(22.0, move || {
                thumb::close();
                say("workload done: at rest from now");
            });
            later(120.0, quit);
        }
        // `SKYSHOT_SIGN_TEST=1`: the sign that something was done, at each place (signal.rs).
        if test_env("SKYSHOT_SIGN_TEST").is_some() {
            later(0.3, signal::test_drive);
        }
        // `SKYSHOT_SOUND_SYNC_TEST=1`: the sound of a recording against its picture (soundtest.rs).
        if test_env("SKYSHOT_SOUND_SYNC_TEST").is_some() {
            later(0.5, soundtest::run);
        }
        if test_env("SKYSHOT_NOTICE_TEST").is_some() {
            later(0.5, signal::notice_test);
        }
        // `SKYSHOT_SIDE_DRAG_TEST=1`: Settings dragged with its preview out (setside.rs).
        if test_env("SKYSHOT_SIDE_DRAG_TEST").is_some() {
            later(0.5, setside::drag_test);
        }
        // `SKYSHOT_SETTINGS_LIVE_TEST=1`: the live preview beside Settings (setside.rs `test`).
        if test_env("SKYSHOT_SETTINGS_LIVE_TEST").is_some() {
            later(1.0, setside::test);
        }
        if let Some(dir) = test_env("SKYSHOT_LIVE_TEST") {
            live_test(std::path::PathBuf::from(dir));
        }
        // `SKYSHOT_WELCOME_TEST=1` (with `--welcome 0`): Next to the permissions step, Next,
        // Back, "Try it now" and the capture closed, then the step it came back on; the log
        // says each one (pictures are taken from outside).
        if test_env("SKYSHOT_WELCOME_TEST").is_some() {
            use crate::ui::welcome::Item as WItem;
            let say = |what: &'static str| log(&format!("welcome test: {what}: {:?}", welcome::test_state()));
            later(2.0, move || say("opened"));
            later(2.5, move || {
                welcome::test_click(WItem::Next);
                welcome::test_click(WItem::Next);
                say("two Next");
            });
            later(4.0, move || {
                welcome::test_click(WItem::Next);
                say("Next on the permissions step");
            });
            later(5.5, move || {
                welcome::test_click(WItem::Back);
                welcome::test_click(WItem::Back);
                welcome::test_click(WItem::Back);
                say("Back to the first step");
            });
            later(7.0, move || {
                welcome::test_click(WItem::Try);
                say("Try it now");
            });
            later(9.0, move || {
                log(&format!("welcome test: overlay open: {}", overlay::is_open()));
                overlay::test_close();
            });
            later(11.5, move || say("after the capture"));
            later(13.0, move || {
                welcome::test_click(WItem::Close);
                log(&format!("welcome test: closed: {}", !welcome::is_open()));
            });
        }
        // `SKYSHOT_WELCOME_MENU_TEST=1` (with `--welcome 3`, the menu step): Tab and the arrows
        // along the menu's tiles, a click on a look, Space on the favourite switch, then Tab to
        // Next and Return; the log says the keyboard's place, the frames and the settings saved.
        if test_env("SKYSHOT_WELCOME_MENU_TEST").is_some() {
            use crate::ui::welcome::Item as WItem;
            fn say(what: &str) {
                let c = crate::config::get();
                log(&format!(
                    "welcome menu test: {what}: focus/frames {:?} step {:?} menu {} look {} focus {} fav {}",
                    welcome::test_focus(),
                    welcome::test_state().map(|s| s.0),
                    c.capture_menu,
                    c.menu_look,
                    c.menu_focus,
                    c.menu_fav
                ));
            }
            later(2.0, || say("opened"));
            later(2.3, || {
                welcome::test_key(48, false);
                say("Tab");
            });
            later(2.6, || {
                welcome::test_key(124, false);
                say("Right");
            });
            later(2.62, || say("a moment after Right"));
            later(3.0, || {
                welcome::test_key(124, false);
                say("Right again");
            });
            later(3.4, || {
                welcome::test_click(WItem::Look(1));
                welcome::test_click(WItem::See(2));
                say("Look 1 and See-through 2 clicked");
            });
            later(3.8, || {
                // (Tab on to the favourite switch, then Space)
                for _ in 0..12 {
                    if welcome::test_focus().and_then(|f| f.0) == Some(WItem::Fav) {
                        break;
                    }
                    welcome::test_key(48, false);
                }
                welcome::test_key(49, false);
                say("Space on the favourite switch");
            });
            later(4.2, || {
                welcome::test_key(48, true);
                say("Shift+Tab");
            });
            later(4.6, || {
                for _ in 0..12 {
                    if welcome::test_focus().and_then(|f| f.0) == Some(WItem::Next) {
                        break;
                    }
                    welcome::test_key(48, false);
                }
                welcome::test_key(36, false);
            });
            later(5.2, || say("Return on Next"));
            later(5.6, || {
                welcome::test_click(WItem::Close);
                log(&format!("welcome menu test: closed: {}", !welcome::is_open()));
            });
        }
        // `SKYSHOT_OCR_TEST=1` (with `SKYSHOT_OCR_OUT=file`): the overlay opens, the middle of
        // the screen is selected, its text is read into the file; then the same selection is
        // pinned and the pinned picture closed.
        // (`SKYSHOT_OCR_TEST=pin`: the selection is pinned instead)
        if let Some(what) = test_env("SKYSHOT_OCR_TEST") {
            later(1.0, move || {
                overlay::open(false);
                overlay::test_select(&std::env::temp_dir().join("skyshot-test-crop.png"));
                if what == "reopen" {
                    overlay::test_reading_after_close();
                } else if what == "empty" {
                    overlay::test_nothing_read();
                    log(&format!("ocr test: nothing read; overlay open {}", overlay::is_open()));
                    log(&format!("ocr test: words read from another selection thrown away {}", overlay::test_stale_read()));
                } else if what == "text" || what == "pick" {
                    overlay::close_for_test();
                    overlay::test_text_drag();
                    // (once the words are shown: all of them copied, or the first two picked)
                    fn wait(pick: bool, n: u32) {
                        if overlay::test_words() > 0 {
                            log(&format!("ocr test: {} words shown", overlay::test_words()));
                            // (`SKYSHOT_OCR_HOLD=seconds`: the words stay shown that long first)
                            let hold = test_env("SKYSHOT_OCR_HOLD").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                            later(hold, move || overlay::test_pick_and_copy(pick));
                        } else if n < 600 {
                            later(0.1, move || wait(pick, n + 1));
                        } else {
                            log(&format!("ocr test: no words shown; overlay open {}", overlay::is_open()));
                        }
                    }
                    let pick = what == "pick";
                    later(0.1, move || wait(pick, 0));
                } else if what == "pin" {
                    overlay::test_pin();
                    log(&format!("ocr test: pinned {}, overlay still open {}", pin::count(), overlay::is_open()));
                } else {
                    overlay::test_ocr();
                    log("ocr test: reading");
                }
            });
        }
        // `SKYSHOT_ICON_TEST=1`: the overlay opened as a click on the icon opens it, then a
        // click on the same spot (it closes) and one 40 points away (it does not).
        if test_env("SKYSHOT_ICON_TEST").is_some() {
            later(1.0, || {
                let at = (capture::screens().first().map(|s| s.w - 120.0).unwrap_or(1300.0), 12.0);
                let same = overlay::test_icon_click(at, 4);
                let far = overlay::test_icon_click(at, 80);
                log(&format!("icon test: a click 2 points from the spot closed it: {same}; one 40 points away: {far}"));
            });
        }
        // `SKYSHOT_LOUPE_TEST=x,y` (overlay pixels, with `SKYSHOT_COLOR_OUT=file`): the overlay
        // opens, the pointer goes there (the magnifier shows), a picture of the screen is
        // taken from outside meanwhile, then C copies the colour into the file.
        if let Some(at) = test_env("SKYSHOT_LOUPE_TEST") {
            let xy: Vec<i32> = at.split(',').filter_map(|v| v.trim().parse().ok()).collect();
            if let [x, y] = xy[..] {
                later(1.0, move || {
                    overlay::open(false);
                    overlay::test_loupe(x, y);
                    log(&format!("loupe test: pointer at {x}, {y}; the pixel there is #{:06X}", overlay::test_colour_at(x, y).unwrap_or(0)));
                });
                later(4.0, || log(&format!("loupe test: C asked to copy the colour: {}; overlay open {}", overlay::test_copy_colour(), overlay::is_open())));
            }
        }
        // `SKYSHOT_ICON_PANEL_TEST=1`: right clicks on the menu bar icon, as its handlers get
        // them: one while the panel is open closes it, even when the panel went before the
        // button was let go and the click was held long; the next opens it again.
        if test_env("SKYSHOT_ICON_PANEL_TEST").is_some() {
            later(1.0, || {
                open_panel();
                log(&format!("icon panel test: opened {}", flyout::is_open()));
                icon_pressed();
                // (the panel loses the keyboard as the button goes down, and goes)
                flyout::close();
            });
            later(1.6, || {
                icon_clicked(true);
                log(&format!("icon panel test: a long right click while it was open: open now {}", flyout::is_open()));
            });
            later(2.2, || {
                icon_pressed();
                icon_clicked(true);
                log(&format!("icon panel test: the next right click: open now {}", flyout::is_open()));
            });
            later(2.8, || {
                icon_pressed();
                icon_clicked(true);
                log(&format!("icon panel test: and one more: open now {}", flyout::is_open()));
            });
            // (a press on the panel's shadow room, over the menu bar, closes it; one on the
            // panel's own edge does not)
            later(3.4, || {
                let open = flyout::is_open() || {
                    open_panel();
                    flyout::is_open()
                };
                let k = capture::screens().first().map(|s| s.scale).unwrap_or(2.0);
                let m = (crate::ui::panel::M as f64 * k) as i32;
                flyout::event(Ev::MouseDown(m + 4, m + 4));
                let after_edge = flyout::is_open();
                flyout::event(Ev::MouseDown(m + 40, m / 2));
                log(&format!("icon panel test: open {open}; a press just inside the panel: open {after_edge}; on the shadow room above it: open {}", flyout::is_open()));
            });
        }
        // `SKYSHOT_PANEL_TEST=folder`: the panel opened and its motion watched (flyout.rs).
        if let Some(dir) = test_env("SKYSHOT_PANEL_TEST") {
            later(1.0, move || flyout::test_motion(std::path::PathBuf::from(dir)));
        }
        // `SKYSHOT_TOOLS_TEST=folder`: every tool and variant picked and used (see
        // overlay::test_tools), then the overlay closed.
        if let Some(dir) = test_env("SKYSHOT_TOOLS_TEST") {
            later(1.0, move || {
                overlay::open(false);
                overlay::test_tools(std::path::Path::new(&dir));
            });
            later(4.0, overlay::test_close);
        }
        // `SKYSHOT_SCROLL_STOP_TEST=1`: whether the scrolling capture would stop with the pointer
        // that far from where it keeps it (see scroll::test_stops; the mouse is not moved).
        if test_env("SKYSHOT_SCROLL_STOP_TEST").is_some() {
            later(1.0, || {
                let r: Vec<String> = [0.0, 6.0, 10.0, 39.0, 41.0, 60.0].iter().map(|&d| format!("{d}: {:?}", scroll::test_stops(d))).collect();
                log(&format!("scroll stop test: {}", r.join(", ")));
            });
        }
        // `SKYSHOT_LASSO_TEST=copy|png|pdf`: a freeform area drawn and copied or saved (see
        // overlay::test_lasso).
        if let Some(how) = test_env("SKYSHOT_LASSO_TEST") {
            later(1.0, move || overlay::test_lasso(&how));
            later(4.0, overlay::test_close);
        }
        // `SKYSHOT_DRAG_COPY_TEST=1`: an area dragged with the middle button is copied at once
        // (see overlay::test_drag_copy).
        if test_env("SKYSHOT_DRAG_COPY_TEST").is_some() {
            later(1.0, || {
                overlay::open(false);
                overlay::test_drag_copy();
            });
            later(3.0, overlay::test_close);
        }
        // `SKYSHOT_PRINT_TEST=file.png` with `SKYSHOT_PRINT_TO=out.pdf` (and
        // `SKYSHOT_PRINT_SHOT=window.png`): the print window opened on that picture, the
        // printers asked, the window saved, Print clicked: the job is written into the PDF file,
        // never to a printer. `SKYSHOT_PRINT_BW=1` prints in black and white,
        // `SKYSHOT_PRINT_COPIES=n` that many.
        if let Some(pic) = test_env("SKYSHOT_PRINT_TEST") {
            later(1.0, move || {
                let Some(img) = std::fs::read(&pic).ok().and_then(|d| output::decode_png(&d)) else { return };
                log(&format!("print test: opened {}", print::open(img)));
            });
            later(2.5, || {
                if test_env("SKYSHOT_PRINT_BW").is_some() {
                    print::test_click(crate::ui::print::Item::Color(false));
                }
                for _ in 1..test_env("SKYSHOT_PRINT_COPIES").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1) {
                    print::test_click(crate::ui::print::Item::More);
                }
                log(&format!("print test: {:?}", print::test_state()));
                if let Some(p) = test_env("SKYSHOT_PRINT_SHOT") {
                    print::test_save(std::path::Path::new(&p));
                }
                print::test_click(crate::ui::print::Item::Print);
            });
            later(6.0, || log(&format!("print test: after Print: open {}; the note {:?}", print::is_open(), toast::test_state())));
        }
        // `SKYSHOT_THUMB_SWIPE=1`: a card shown, then swiped (thumb::test_swipe).
        if test_env("SKYSHOT_THUMB_SWIPE").is_some() {
            later(1.0, || {
                let img = output::Image { w: 400, h: 300, px: vec![200; 400 * 300 * 4] };
                thumb::show(img, 2.0, "Copied");
                thumb::test_swipe();
            });
        }
        // `SKYSHOT_PRIVATE_TEST=picture.png` (with `SKYSHOT_PRIVATE_OUT=out.png`): "Hide
        // private details" on that picture in the overlay (overlay::test_private).
        if let Some(pic) = test_env("SKYSHOT_PRIVATE_TEST") {
            later(1.0, move || {
                overlay::open(false);
                overlay::test_private(std::path::Path::new(&pic));
            });
            later(5.0, || {
                let out = test_env("SKYSHOT_PRIVATE_OUT").map(std::path::PathBuf::from);
                log(&format!("private test: marks {}; the note {:?}", overlay::test_marks(out.as_deref()), toast::test_state()));
                // (Cmd+H again: the details show again, nothing is read; once more: hidden again)
                overlay::test_cmd_h();
                log(&format!("private test: Cmd+H: marks {}", overlay::test_marks(None)));
            });
            later(6.0, || {
                overlay::test_cmd_h();
            });
            later(9.0, || {
                log(&format!("private test: Cmd+H once more: marks {}; the note {:?}", overlay::test_marks(None), toast::test_state()));
                overlay::test_close();
            });
        }
        // `SKYSHOT_PIN_SEND_TEST=file.png` (with `SKYSHOT_PIN_SEND_AT=seconds`, once joined to a
        // test group): that picture pinned and pinned on the other computer too (pin.rs).
        if test_env("SKYSHOT_PIN_SEND_TEST").is_some() {
            let at = test_env("SKYSHOT_PIN_SEND_AT").and_then(|v| v.parse().ok()).unwrap_or(10.0);
            later(at, || {
                pin::test_send();
                log(&format!("pin send test: pinned here {}; the note {:?}", pin::count(), toast::test_state()));
                // (`SKYSHOT_PIN_SEND_ALL=1`, with two computers to pin on: the list that opened
                // has "All computers" first; Down, Return picks it)
                if test_env("SKYSHOT_PIN_SEND_ALL").is_some() {
                    log(&format!("pin send test: the list {:?}", pick::test_state()));
                    pick::test_key(125);
                    pick::test_key(36);
                    log(&format!("pin send test: All computers picked; the note {:?}", toast::test_state()));
                    return;
                }
                // (the same picture comes again, as when the other computer sends it twice: it is
                // not pinned a second time)
                if let Some(png) = test_env("SKYSHOT_PIN_SEND_TEST").and_then(|p| std::fs::read(p).ok()) {
                    let before = pin::count();
                    pin::arrived_elsewhere(png, "TestHost".to_string());
                    pin::arrived(0);
                    log(&format!("pin send test: the same picture again: pinned {before} -> {}; the note {:?}", pin::count(), toast::test_state()));
                }
                // (the list for several computers: Down, Down, Enter picks the second row)
                pick::open("Pin on", &["Office PC".to_string(), "MacBook".to_string(), "Laptop".to_string()], &[false, true, false], |i| log(&format!("pin send test: the list picked row {i}")));
                log(&format!("pin send test: the list {:?}", pick::test_state()));
                pick::test_key(125);
                pick::test_key(125);
                log(&format!("pin send test: after Down, Down {:?}", pick::test_state()));
                pick::test_key(36);
                log(&format!("pin send test: after Enter, open {}", pick::is_open()));
                pick::open("Pin on", &["Office PC".to_string()], &[], |_| log("pin send test: picked after Esc (wrong)"));
                pick::test_key(53);
                log(&format!("pin send test: after Esc, open {}", pick::is_open()));
            });
        }
        // `SKYSHOT_PIN_HOVER_TEST=file.png`: whole or resting while zooming (see pin.rs).
        if test_env("SKYSHOT_PIN_HOVER_TEST").is_some() {
            later(1.0, pin::test_hover);
        }
        // `SKYSHOT_PIN_TEST=file.png`: that picture pinned, made larger, closed (see pin.rs).
        if test_env("SKYSHOT_PIN_TEST").is_some() {
            later(1.0, pin::test_drive);
        }
        // `SKYSHOT_QUICK_CORNER=1`: the screen's bottom right corner taken twice by "Repeat
        // last area", the second time while the first one's thumbnail shows there: the two
        // pictures must be alike (the thumbnail is never in a capture).
        if test_env("SKYSHOT_QUICK_CORNER").is_some() {
            later(1.0, || {
                if let Some(s) = capture::screens().first() {
                    let (w, h) = ((s.w * s.scale) as i32, (s.h * s.scale) as i32);
                    let id = s.id;
                    config::update(|c| {
                        c.last_shot = Some([w - 700, h - 600, w, h]);
                        c.last_shot_display = Some(id);
                    });
                }
                hotkey(6);
                let first = thumb::test_image();
                later(0.6, move || {
                    hotkey(6);
                    let second = thumb::test_image();
                    let differ = match (&first, &second) {
                        (Some(a), Some(b)) if a.px.len() == b.px.len() => a.px.chunks(4).zip(b.px.chunks(4)).filter(|(x, y)| x[..3] != y[..3]).count(),
                        _ => usize::MAX,
                    };
                    let n = first.as_ref().map(|a| a.px.len() / 4).unwrap_or(0);
                    // (where they differ: a thumbnail would fill its own place at the bottom right)
                    let mut bounds = (i32::MAX, i32::MAX, -1, -1);
                    if let (Some(a), Some(b)) = (&first, &second) {
                        if a.px.len() == b.px.len() {
                            for (i, (x, y)) in a.px.chunks(4).zip(b.px.chunks(4)).enumerate() {
                                if x[..3] != y[..3] {
                                    let (px, py) = ((i as u32 % a.w) as i32, (i as u32 / a.w) as i32);
                                    bounds = (bounds.0.min(px), bounds.1.min(py), bounds.2.max(px), bounds.3.max(py));
                                }
                            }
                        }
                    }
                    log(&format!("quick corner test: the thumbnail was showing {}; pixels that differ between the two pictures: {differ} of {n}, within {bounds:?}", thumb::is_open()));
                });
            });
        }
        // `SKYSHOT_TRIM_TEST=mp4|gif` (with `SKYSHOT_TRIM_SHOT=file.png`): a few seconds of the
        // middle of the screen recorded; the Trim button of "Recording saved" clicked; the
        // handles put on the second stop and the one before the end; Enter; the trimmed film
        // read again. The log says each step.
        // (`SKYSHOT_TRIM_TEST=play-mp4|play-gif`: the window opened on the recording plays it
        // with Space, and the log follows where it is until it has played to its end)
        if let Some(kind) = test_env("SKYSHOT_TRIM_TEST").filter(|k| k.starts_with("play-")) {
            let gif = kind.ends_with("gif");
            later(1.0, move || {
                let Some(s) = capture::screens().first().cloned() else { return };
                rec::start(s.x + s.w / 2.0 - 200.0, s.y + s.h / 2.0 - 150.0, 400.0, 300.0, s.scale, gif);
            });
            later(5.5, rec::stop);
            later(8.0, || {
                thumb::test_click(crate::ui::thumb::Item::Trim);
                log(&format!("trim play test: window {}; {:?}", trim::is_open(), trim::test_state().map(|(c, ..)| c.len_ms)));
                trim::test_key(49);
                log(&format!("trim play test: Space: playing {:?}", trim::test_playing()));
            });
            for t in [8.5, 9.5, 10.5, 11.5, 13.5] {
                later(t, move || log(&format!("trim play test: at {t} s playing {:?}; the picture at {:?}", trim::test_playing(), trim::test_shown().map(|s| s.2))));
            }
            later(14.0, || {
                trim::test_key(49);
                log(&format!("trim play test: Space again: playing {:?}", trim::test_playing()));
                trim::test_key(49);
                trim::test_key(124);
                log(&format!("trim play test: Space, then Right: playing {:?}", trim::test_playing()));
            });
        }
        if let Some(kind) = test_env("SKYSHOT_TRIM_TEST").filter(|k| !k.starts_with("play-")) {
            let gif = kind == "gif";
            later(1.0, move || {
                let Some(s) = capture::screens().first().cloned() else { return };
                rec::start(s.x + s.w / 2.0 - 200.0, s.y + s.h / 2.0 - 150.0, 400.0, 300.0, s.scale, gif);
                log(&format!("trim test: recording {}", rec::active()));
            });
            later(5.5, rec::stop);
            later(8.0, || {
                log(&format!("trim test: the card {:?}, {:?}; a drag would carry {:?}", thumb::test_card(), thumb::test_state(), thumb::test_drag_file()));
                if let Some(d) = test_env("SKYSHOT_TRIM_CARD") {
                    thumb::test_save(std::path::Path::new(&d));
                }
                thumb::test_click(crate::ui::thumb::Item::Trim);
                log(&format!("trim test: the window open {}; {:?}", trim::is_open(), trim::test_state().map(|(c, a, b, says, pic, st)| (c.len_ms, c.w, c.h, c.keys, a, b, says, pic, st))));
            });
            later(9.0, || {
                let Some((clip, ..)) = trim::test_state() else { return };
                let stops = clip.stops();
                // (the end on a picture that is no key frame, where there is one: the middle
                // of the ends between the start and the last key frame)
                let ends = trim::test_ends();
                log(&format!("trim test: {} places to begin, {} to end", stops.len(), ends.len()));
                if stops.len() >= 4 {
                    let last = stops[stops.len() - 2];
                    let end = ends.iter().copied().filter(|e| *e > stops[1] && *e < last && !stops.contains(e)).nth(2).unwrap_or(last);
                    trim::test_set(stops[1], end);
                } else {
                    log(&format!("trim test: only {} stops", stops.len()));
                }
            });
            later(10.0, || {
                let set = trim::test_state().map(|(_, a, b, says, pic, _)| (a, b, says, pic));
                if let Some((a, b, ..)) = set {
                    TRIM_SPAN.with(|t| t.set((a, b)));
                }
                log(&format!("trim test: set {set:?}"));
                if let Some(p) = test_env("SKYSHOT_TRIM_SHOT") {
                    trim::test_save(std::path::Path::new(&p));
                }
                // (Tab: the end handle is the active one, and the picture follows it)
                trim::test_key(48);
            });
            later(11.0, || {
                log(&format!("trim test: after Tab: the picture at {:?}", trim::test_shown()));
                trim::test_key(36);
            });
            later(15.0, || {
                let card = thumb::test_card();
                log(&format!("trim test: after Enter: window open {}; the card {card:?}, {:?}", trim::is_open(), thumb::test_state()));
                if let Some((_, Some(p))) = card {
                    log(&format!("trim test: the trimmed film {:?}", trim::test_clip(&p).map(|c| (c.len_ms, c.w, c.h, c.keys.len()))));
                    // (its first picture is the recording's at the start handle)
                    let (a, _) = TRIM_SPAN.with(|t| t.get());
                    let original = p.with_file_name(format!("Recording 1.{}", p.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default()));
                    let (x, y) = (trim::test_frame(&p, 0), trim::test_frame(&original, a));
                    let differ = match (&x, &y) {
                        (Some(x), Some(y)) if x.px.len() == y.px.len() => x.px.chunks(4).zip(y.px.chunks(4)).filter(|(p, q)| (0..3).any(|c| (p[c] as i32 - q[c] as i32).abs() > 8)).count() as i64,
                        _ => -1,
                    };
                    log(&format!("trim test: its first picture against the recording's at {a} ms: {differ} pixels differ"));
                    // (and its last picture: the recording's just before the end handle)
                    let (_, b) = TRIM_SPAN.with(|t| t.get());
                    let len = trim::test_clip(&p).map(|c| c.len_ms).unwrap_or(0);
                    let (x, y) = (trim::test_frame(&p, len.saturating_sub(1)), trim::test_frame(&original, b.saturating_sub(1)));
                    let differ = match (&x, &y) {
                        (Some(x), Some(y)) if x.px.len() == y.px.len() => x.px.chunks(4).zip(y.px.chunks(4)).filter(|(p, q)| (0..3).any(|c| (p[c] as i32 - q[c] as i32).abs() > 8)).count() as i64,
                        _ => -1,
                    };
                    log(&format!("trim test: its last picture against the recording's before {b} ms: {differ} pixels differ"));
                }
            });
        }
        // `SKYSHOT_THUMB_HIDDEN=1`: the place of the thumbnail taken without it, then with it
        // showing: the two pictures must be alike (also with `SKYSHOT_NO_FILTER=1`, the way
        // without ScreenCaptureKit's filter).
        if test_env("SKYSHOT_THUMB_HIDDEN").is_some() {
            later(1.0, || {
                let img = output::Image { w: 64, h: 64, px: vec![255; 64 * 64 * 4] };
                thumb::show(img.clone(), 2.0, "Copied");
                let Some((x, y, w, h)) = thumb::test_rect() else {
                    log("thumb hidden test: no thumbnail");
                    return;
                };
                thumb::close();
                later(0.5, move || {
                    let without = capture::capture_points(x, y, w, h);
                    thumb::show(img, 2.0, "Copied");
                    later(0.8, move || {
                        let with = capture::capture_points(x, y, w, h);
                        let differ = match (&without, &with) {
                            (Some(a), Some(b)) if a.2.len() == b.2.len() => a.2.chunks(4).zip(b.2.chunks(4)).filter(|(p, q)| (0..3).any(|c| (p[c] as i32 - q[c] as i32).abs() > 40)).count(),
                            _ => usize::MAX,
                        };
                        log(&format!("thumb hidden test: the thumbnail showing {}; pixels clearly different at its place: {differ} of {}", thumb::is_open(), without.map(|a| a.2.len() / 4).unwrap_or(0)));
                    });
                });
            });
        }
        // `SKYSHOT_QUICK_CURSOR=1`: the area around the pointer taken again by "Repeat last
        // area", without and then with "Capture the cursor in screenshots": the pictures must
        // differ there (the pointer is drawn only when asked for).
        if test_env("SKYSHOT_QUICK_CURSOR").is_some() {
            later(1.0, || {
                let (mx, my) = capture::mouse();
                let Some(s) = capture::screen_at(mx, my) else { return };
                let (px, py) = (((mx - s.x) * s.scale) as i32, ((my - s.y) * s.scale) as i32);
                let id = s.id;
                config::update(|c| {
                    c.last_shot = Some([px - 60, py - 60, px + 60, py + 60]);
                    c.last_shot_display = Some(id);
                    c.capture_cursor = false;
                });
                hotkey(6);
                let without = thumb::test_image();
                config::update(|c| c.capture_cursor = true);
                hotkey(6);
                let with = thumb::test_image();
                // (the two ways of taking the screen may round colours a little differently:
                // only a clear difference counts, and where it lies)
                let mut differ = 0usize;
                let mut bounds = (i32::MAX, i32::MAX, -1, -1);
                match (&without, &with) {
                    (Some(a), Some(b)) if a.px.len() == b.px.len() => {
                        for (i, (x, y)) in a.px.chunks(4).zip(b.px.chunks(4)).enumerate() {
                            if (0..3).any(|c| (x[c] as i32 - y[c] as i32).abs() > 40) {
                                differ += 1;
                                let (px, py) = ((i as u32 % a.w) as i32, (i as u32 / a.w) as i32);
                                bounds = (bounds.0.min(px), bounds.1.min(py), bounds.2.max(px), bounds.3.max(py));
                            }
                        }
                    }
                    _ => differ = usize::MAX,
                }
                log(&format!("quick cursor test: pixels clearly different with the pointer asked for: {differ} of {}, within {bounds:?} (the pointer's tip at 60, 60)", without.map(|a| a.px.len() / 4).unwrap_or(0)));
            });
        }
        // `SKYSHOT_QUICK_TEST=1`: the last area taken again (its thumbnail shows), the card's
        // Copy, Save and picture (it pins) clicked; then the window in front taken.
        if test_env("SKYSHOT_QUICK_TEST").is_some() {
            later(1.0, || {
                // (no area yet; then one on a screen that is not there; then one on the main one)
                config::update(|c| c.last_shot = None);
                hotkey(6);
                config::update(|c| {
                    c.last_shot = Some([200, 200, 900, 700]);
                    c.last_shot_display = Some(u32::MAX);
                });
                hotkey(6);
                log(&format!("quick test: no area, then a screen that is gone: thumbnails {:?}", thumb::test_state()));
                let id = capture::screens().first().map(|s| s.id);
                config::update(|c| c.last_shot_display = id);
                hotkey(6);
                log(&format!("quick test: last area: thumbnail {:?}", thumb::test_state()));
                // (what a drag of the card would carry: a PNG of the picture, whole)
                let f = thumb::test_drag_file();
                let back = f.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|d| output::decode_png(&d)).map(|i| (i.w, i.h));
                log(&format!("quick test: a drag would carry {f:?}, a picture of {back:?}; the card's {:?}", thumb::test_image().map(|i| (i.w, i.h))));
                if let Some(d) = test_env("SKYSHOT_QUICK_SHOT") {
                    thumb::test_save(std::path::Path::new(&d));
                }
                thumb::test_click(crate::ui::thumb::Item::Copy);
                log(&format!("quick test: Copy: {:?}", thumb::test_state()));
                thumb::test_click(crate::ui::thumb::Item::Save);
                log(&format!("quick test: Save: {:?}; files in the folder {}", thumb::test_state(), std::fs::read_dir(output::pictures_dir()).map(|d| d.count()).unwrap_or(0)));
            });
            later(2.5, || {
                thumb::test_click(crate::ui::thumb::Item::Picture);
                log(&format!("quick test: the picture clicked: pinned {}; thumbnail {:?}", pin::count(), thumb::test_state()));
                hotkey(7);
                log(&format!("quick test: the window in front: thumbnail {:?}", thumb::test_state()));
            });
        }
        // `SKYSHOT_HISTORY_SETTINGS_TEST=1`: the history's two settings used (settings.rs).
        if test_env("SKYSHOT_HISTORY_SETTINGS_TEST").is_some() {
            later(1.0, settings::test_history_settings);
        }
        // `SKYSHOT_SETTINGS_GLIDE=1`: Settings opened on General, then About: the panel's height
        // glides from the one to the other (the log says it at a few moments).
        if test_env("SKYSHOT_SETTINGS_GLIDE").is_some() {
            later(1.0, || {
                settings::open(Some(0));
                log(&format!("settings glide: General {:?}", settings::test_height()));
                settings::test_click(crate::ui::settings::Item::Tab(crate::ui::settings::TABS.len() - 1));
                for (i, t) in [0.03, 0.08, 0.15, 0.3, 0.6].into_iter().enumerate() {
                    later(t, move || log(&format!("settings glide: About after {t} s ({i}) {:?}", settings::test_height())));
                }
            });
            later(2.0, || {
                settings::test_click(crate::ui::settings::Item::Tab(0));
                later(0.6, || log(&format!("settings glide: back on General {:?}", settings::test_height())));
            });
        }
        // `SKYSHOT_ISSUE6_TEST=folder`: a shortcut cleared with Backspace (it says "None" and
        // takes no key), the history turned off in Settings > General, and the history asked
        // for while off and empty (a note, no window); pictures of both tabs into the folder.
        if let Some(dir) = test_env("SKYSHOT_ISSUE6_TEST") {
            use crate::ui::panel::Item as PItem;
            use crate::ui::settings::Item as SItem;
            let dir = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir);
            later(1.0, || settings::open(Some(crate::ui::settings::KEYS_TAB)));
            later(2.0, || {
                settings::test_click(SItem::P(PItem::Key(1)));
                log(&format!("issue 6: waiting for keys: {:?}", crate::ui::panel::capturing()));
            });
            let d = dir.clone();
            later(2.6, move || {
                settings::test_key(51, false, false);
                let h = config::hotkeys()[1];
                log(&format!("issue 6: after Backspace: none {}, named {:?}, still waiting {:?}, others {:?}", h.is_none(), hotkey_name(h), crate::ui::panel::capturing(), config::hotkeys().iter().map(|h| hotkey_name(*h)).collect::<Vec<_>>()));
                log(&format!("issue 6: registering all again: {}", register_hotkeys()));
            });
            later(3.2, move || snap_to(&d, "keys.png"));
            let d = dir.clone();
            later(3.6, move || {
                settings::test_click(SItem::Tab(0));
            });
            later(4.6, move || {
                let before = config::get().history_on;
                settings::test_click(SItem::HistoryOn);
                log(&format!("issue 6: keep a clipboard history {before} -> {}", config::get().history_on));
            });
            later(5.3, move || snap_to(&d, "general.png"));
            later(5.6, || {
                settings::test_click(SItem::Close);
                history::open();
                log(&format!("issue 6: history asked for while off and empty: window open {}", history::is_open()));
            });
            later(6.7, quit);
        }
        // `SKYSHOT_SETTINGS_TEST=1`: opens the panel, its Settings button, goes to Capture,
        // turns the guide lines over, and closes (pictures are taken from outside).
        if test_env("SKYSHOT_SETTINGS_TEST").is_some() {
            use crate::ui::settings::Item as SItem;
            later(1.0, open_panel);
            later(2.0, || flyout::test_click(crate::ui::panel::Item::Settings));
            later(4.0, || settings::test_click(SItem::Tab(1)));
            later(6.0, || {
                let before = config::get().guides;
                settings::test_click(SItem::Guides);
                log(&format!("settings test: guide lines {before} -> {}; window open {}", config::get().guides, settings::is_open()));
            });
            later(7.0, || {
                let before = (config::get().share_clip, config::get().share_pictures);
                settings::test_click(SItem::Tab(crate::ui::settings::DEVICES_TAB));
                settings::test_click(SItem::ShareClip);
                settings::test_click(SItem::SharePictures);
                log(&format!("settings test: share text and screenshots {before:?} -> {:?}", (config::get().share_clip, config::get().share_pictures)));
                settings::test_click(SItem::ShareClip);
                settings::test_click(SItem::SharePictures);
            });
            later(8.0, || {
                settings::test_click(SItem::Guides);
                settings::test_click(SItem::Close);
                log(&format!("settings test: closed: {}", !settings::is_open()));
            });
        }
        // `SKYSHOT_CHECKNOW_TEST=folder`: opens the panel, clicks "Check now", and saves a
        // picture of the screen while it looks and after the answer (with SKYSHOT_UPDATE_URL).
        if let Some(dir) = test_env("SKYSHOT_CHECKNOW_TEST") {
            let dir = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir);
            later(1.0, open_panel);
            later(2.0, || flyout::test_click(crate::ui::panel::Item::CheckNow));
            let d = dir.clone();
            later(2.4, move || {
                log(&format!("check now: panel open {}, checking {}, says {:?}", flyout::is_open(), crate::update::checking(), crate::update::status()));
                snap_to(&d, "checking.png");
            });
            later(8.0, move || {
                log(&format!("check now: panel open {}, checking {}, says {:?}", flyout::is_open(), crate::update::checking(), crate::update::status()));
                snap_to(&dir, "answer.png");
                flyout::close();
            });
        }
        // `skyshot --shot`: opens the overlay right away (for trying it out).
        if args.len() == 2 && args[1] == "--shot" {
            later(0.3, || overlay::open(false));
        }
    }
}

/// `SKYSHOT_LOG=file` appends what Skyshot does, for looking into problems.
pub fn log(what: &str) {
    if let Some(f) = std::env::var_os("SKYSHOT_LOG") {
        use std::io::Write;
        if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = writeln!(out, "{what}");
        }
    }
}

/// `SKYSHOT_LIVE_TEST=folder`: runs through the real windows on the real screen (overlay,
/// panel, note, a short film and a short GIF), saves a picture of the screen after each step
/// into the folder, and quits. For checking a build without anyone at the mouse.
/// For the tests: a picture of the screen the pointer is on, into `dir`.
fn snap_to(dir: &std::path::Path, name: &str) {
    if let Some((shot, _)) = overlay::grab_screen() {
        let img = output::Image { w: shot.w as u32, h: shot.h as u32, px: shot.px };
        let _ = std::fs::write(dir.join(name), output::encode_png(&img).unwrap_or_default());
    }
}

fn live_test(dir: std::path::PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let snap = |dir: &std::path::Path, name: &str| {
        let t = std::time::Instant::now();
        let got = overlay::grab_screen();
        log(&format!("{name}: screen captured: {} in {:.0} ms", got.is_some(), t.elapsed().as_secs_f64() * 1000.0));
        if let Some((shot, _)) = got {
            let img = output::Image { w: shot.w as u32, h: shot.h as u32, px: shot.px };
            let _ = std::fs::write(dir.join(name), output::encode_png(&img).unwrap_or_default());
        }
    };
    log(&format!("live test; screen access: {}", capture::allowed()));
    let d = dir.clone();
    later(1.0, move || {
        overlay::open(false);
        log(&format!("overlay open: {}", overlay::is_open()));
        overlay::test_select(&d.join("2-crop.png"));
    });
    let d = dir.clone();
    later(2.2, move || snap(&d, "1-overlay.png"));
    later(2.8, overlay::test_close);
    later(3.2, || open_panel());
    let d = dir.clone();
    later(4.2, move || {
        log(&format!("panel open: {}", flyout::is_open()));
        snap(&d, "3-panel.png")
    });
    later(4.8, flyout::close);
    let d = dir.clone();
    later(5.2, move || notify("Screenshot saved", &d.join("2-crop.png").to_string_lossy()));
    let d = dir.clone();
    later(6.2, move || snap(&d, "4-note.png"));
    later(6.6, || {
        let s = capture::screens()[0];
        rec::start(s.x + 200.0, s.y + 200.0, 480.0, 300.0, s.scale, false);
        log(&format!("film started: {}", rec::active()));
    });
    let d = dir.clone();
    later(8.2, move || snap(&d, "5-recording.png"));
    later(9.0, rec::stop);
    later(11.0, || {
        log(&format!("film still open: {}", rec::active()));
        let s = capture::screens()[0];
        rec::start(s.x + 200.0, s.y + 200.0, 480.0, 300.0, s.scale, true);
        log(&format!("gif started: {}", rec::active()));
    });
    later(13.0, rec::stop);
    let d = dir.clone();
    later(15.0, move || {
        log(&format!("gif still open: {}", rec::active()));
        for f in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            log(&format!("file {} {} bytes", f.file_name().to_string_lossy(), f.metadata().map(|m| m.len()).unwrap_or(0)));
        }
        quit();
    });
}
