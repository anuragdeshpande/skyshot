//! Measuring Skyshot on a Mac, from inside, for the soak and idle tests: its threads, its memory
//! (phys_footprint, as Activity Monitor's "Memory"), its open files, its Mach ports, its windows
//! and how often it wakes up (`SKYSHOT_SOAK_TEST`, `SKYSHOT_IDLE_TEST`). Nothing here runs
//! outside test mode.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use std::ffi::c_void;

extern "C" {
    static mach_task_self_: u32;
    fn task_threads(task: u32, list: *mut *mut u32, count: *mut u32) -> i32;
    fn mach_port_names(task: u32, names: *mut *mut u32, ncount: *mut u32, types: *mut *mut u32, tcount: *mut u32) -> i32;
    fn vm_deallocate(task: u32, addr: usize, size: usize) -> i32;
    fn mach_port_deallocate(task: u32, name: u32) -> i32;
    fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut c_void) -> i32;
    fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
}

/// Gives back what the allocator's zones hold and need not (the system's purgeable caches of
/// pictures among them, kept after a capture). The bytes given back.
pub fn relieve() -> usize {
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) }
}

/// `rusage_info_v0`, as libproc fills it.
#[repr(C)]
#[derive(Default)]
struct Rusage {
    uuid: [u8; 16],
    user_time: u64,
    system_time: u64,
    pkg_idle_wkups: u64,
    interrupt_wkups: u64,
    pageins: u64,
    wired_size: u64,
    resident_size: u64,
    phys_footprint: u64,
    start_abstime: u64,
    exit_abstime: u64,
}

/// What Skyshot holds now.
#[derive(Clone, Copy, Debug, Default)]
pub struct Held {
    pub threads: u32,
    /// phys_footprint, MB.
    pub mb: f64,
    pub fds: usize,
    pub ports: u32,
    pub windows: usize,
    /// Wakeups so far (idle and interrupt), and processor time so far (ms).
    pub wakeups: u64,
    pub cpu_ms: u64,
}

/// Counts what Skyshot holds now.
pub fn held() -> Held {
    let mut h = Held::default();
    unsafe {
        let me = mach_task_self_;
        let (mut list, mut n) = (std::ptr::null_mut::<u32>(), 0u32);
        if task_threads(me, &mut list, &mut n) == 0 {
            h.threads = n;
            for i in 0..n as usize {
                mach_port_deallocate(me, *list.add(i));
            }
            vm_deallocate(me, list as usize, n as usize * 4);
        }
        let (mut names, mut nn, mut types, mut tn) = (std::ptr::null_mut::<u32>(), 0u32, std::ptr::null_mut::<u32>(), 0u32);
        if mach_port_names(me, &mut names, &mut nn, &mut types, &mut tn) == 0 {
            h.ports = nn;
            vm_deallocate(me, names as usize, nn as usize * 4);
            vm_deallocate(me, types as usize, tn as usize * 4);
        }
        let mut r = Rusage::default();
        if proc_pid_rusage(std::process::id() as i32, 0, &mut r as *mut Rusage as *mut c_void) == 0 {
            h.mb = r.phys_footprint as f64 / 1_048_576.0;
            h.wakeups = r.pkg_idle_wkups + r.interrupt_wkups;
            // (in Mach absolute time units: nanoseconds on Apple silicon are 125/3 of them)
            h.cpu_ms = (r.user_time + r.system_time) * 125 / 3 / 1_000_000;
        }
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let wins: Retained<AnyObject> = msg_send![&*app, windows];
        let n: usize = msg_send![&*wins, count];
        h.windows = n;
    }
    h.fds = std::fs::read_dir("/dev/fd").map(|d| d.count()).unwrap_or(0);
    h
}

impl Held {
    pub fn line(&self) -> String {
        format!("threads {}, {:.1} MB, fds {}, ports {}, windows {}", self.threads, self.mb, self.fds, self.ports, self.windows)
    }
}

/// One action of the soak, done once (it may take a moment: `then` is called when it is over).
type Step = fn(u32);

/// The actions of the soak, by name: what one round does, and how long a round is given (s).
fn actions() -> Vec<(&'static str, Step, f64)> {
    use super::*;
    fn img() -> crate::output::Image {
        crate::output::Image { w: 600, h: 400, px: (0..600 * 400).flat_map(|p| [(p % 251) as u8, 120, 200, 255]).collect() }
    }
    vec![
        ("overlay", |_| {
            overlay::open(false);
            later(0.25, overlay::close_for_test);
        }, 0.5),
        ("copy", |_| {
            overlay::open(false);
            later(0.25, || {
                overlay::test_drag_copy();
                later(0.6, thumb::close);
            });
        }, 1.0),
        ("save", |_| {
            overlay::open(false);
            later(0.25, || {
                overlay::test_select(&std::env::temp_dir().join("skyshot-soak-crop.png"));
                overlay::test_save();
                later(0.5, thumb::close);
            });
        }, 1.0),
        ("pin", |_| {
            let _ = pin::open(img(), 300.0, 300.0, 2.0);
            later(0.3, pin::close_all);
        }, 0.5),
        ("history", |_| {
            history::open();
            later(0.2, || history::test_key(0, "a"));
            later(0.35, history::test_close);
        }, 0.6),
        ("settings", |r| {
            settings::open(Some(if r % 2 == 0 { crate::ui::settings::LOOK_TAB } else { 0 }));
            later(0.4, settings::close);
        }, 0.7),
        ("devices", |_| {
            devices::open();
            later(0.3, devices::test_close);
        }, 0.6),
        ("note", |_| {
            toast::show("Soak", "a note");
            later(0.3, toast::close);
        }, 0.5),
        ("panel", |_| {
            let (x, y) = capture::mouse();
            flyout::open(x, y);
            later(0.3, flyout::close);
        }, 0.5),
        ("card", |_| {
            thumb::show(img(), 2.0, "Copied");
            later(0.6, thumb::close);
        }, 0.9),
        ("recording", |_| {
            if let Some(s) = capture::screens().first().copied() {
                rec::start(s.x + 200.0, s.y + 200.0, 320.0, 200.0, s.scale, false);
            }
            later(0.8, rec::stop);
            later(1.6, thumb::close);
        }, 2.0),
    ]
}

/// `SKYSHOT_SOAK_TEST=rounds` (default 100; `SKYSHOT_SOAK_ONLY=name,name` for some actions): every
/// action of `actions` done that many times in a row; the log says ("soak: ...") what Skyshot
/// holds before each action, after a tenth of its rounds and after all of them, so that
/// anything that grows per round shows. Then Skyshot quits.
pub fn soak() {
    let rounds: u32 = super::test_env("SKYSHOT_SOAK_TEST").and_then(|v| v.parse().ok()).unwrap_or(100);
    let only = super::test_env("SKYSHOT_SOAK_ONLY");
    let list: Vec<_> = actions().into_iter().filter(|a| only.as_deref().is_none_or(|o| o.split(',').any(|n| n == a.0))).collect();
    super::log(&format!("soak: {} rounds of {} actions; at the start {}", rounds, list.len(), held().line()));
    run(list, 0, rounds);
}

fn run(list: Vec<(&'static str, Step, f64)>, i: usize, rounds: u32) {
    let Some(&(name, step, secs)) = list.get(i) else {
        super::later(2.0, || {
            super::log(&format!("soak: done; at rest {}", held().line()));
            super::later(30.0, || {
                super::log(&format!("soak: 30 s later {}", held().line()));
                let back = relieve();
                super::log(&format!("soak: the allocator relieved of {:.1} MB: {}", back as f64 / 1_048_576.0, held().line()));
                // (`SKYSHOT_SOAK_STAY=1`: it stays, to be looked at from outside)
                if super::test_env("SKYSHOT_SOAK_STAY").is_none() {
                    super::quit();
                }
            });
        });
        return;
    };
    let before = held();
    super::log(&format!("soak: {name}: before {}", before.line()));
    fn round(list: Vec<(&'static str, Step, f64)>, i: usize, r: u32, rounds: u32) {
        let (name, step, secs) = list[i];
        if r == rounds {
            super::later(1.5, move || {
                super::log(&format!("soak: {name}: after {rounds} rounds {}", held().line()));
                run(list, i + 1, rounds);
            });
            return;
        }
        if r == rounds / 10 {
            super::log(&format!("soak: {name}: after {r} rounds {}", held().line()));
        }
        step(r);
        super::later(secs, move || round(list, i, r + 1, rounds));
    }
    let _ = secs;
    let _ = step;
    round(list, i, 0, rounds);
}

/// `SKYSHOT_IDLE_TEST=seconds` (default 60): Skyshot at rest that long, nothing open; the log
/// says how often it woke up and how much processor it took meanwhile. Then it quits.
pub fn idle() {
    let secs: f64 = super::test_env("SKYSHOT_IDLE_TEST").and_then(|v| v.parse().ok()).unwrap_or(60.0);
    // (a moment to settle after the start first)
    super::later(5.0, move || {
        let a = held();
        super::later(secs, move || {
            let b = held();
            super::log(&format!("idle: {secs} s at rest: {:.1} wakeups a second, {} ms of processor; {}; timers running {:?}", (b.wakeups - a.wakeups) as f64 / secs, b.cpu_ms - a.cpu_ms, b.line(), super::timers_running()));
            super::quit();
        });
    });
}
