//! What a Skyshot weighs, for the measuring tests: its handles, GDI and USER objects, threads,
//! private memory, and how often each of its threads wakes. Nothing here is used by an ordinary
//! Skyshot: `--selftest-repeat` (repeat.rs) and the probes below read it.

use std::ffi::c_void;

#[link(name = "user32")]
extern "system" {
    fn GetGuiResources(process: *mut c_void, flags: u32) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn CloseHandle(h: *mut c_void) -> i32;
    fn GetProcessHandleCount(process: *mut c_void, count: *mut u32) -> i32;
    fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut MemCounters, size: u32) -> i32;
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, info: *mut c_void, len: u32, ret: *mut u32) -> i32;
}

/// PROCESS_MEMORY_COUNTERS_EX.
#[repr(C)]
#[derive(Default)]
struct MemCounters {
    cb: u32,
    page_faults: u32,
    peak_working_set: usize,
    working_set: usize,
    quota_peak_paged: usize,
    quota_paged: usize,
    quota_peak_nonpaged: usize,
    quota_nonpaged: usize,
    pagefile: usize,
    peak_pagefile: usize,
    private: usize,
}

/// One thread: its id, and how many times it has woken so far.
#[derive(Clone, Debug)]
pub struct Thread {
    pub id: u32,
    pub switches: u32,
}

/// What a process weighs at one moment.
#[derive(Clone, Debug, Default)]
pub struct Weight {
    pub handles: u32,
    pub gdi: u32,
    pub user: u32,
    pub private_kb: u64,
    pub peak_private_kb: u64,
    pub threads: Vec<Thread>,
}

impl Weight {
    /// One line: handles, GDI, USER, threads, private memory (MB).
    pub fn line(&self) -> String {
        format!(
            "{} handles, {} GDI, {} USER, {} threads, {:.1} MB private (peak {:.1} MB)",
            self.handles,
            self.gdi,
            self.user,
            self.threads.len(),
            self.private_kb as f64 / 1024.0,
            self.peak_private_kb as f64 / 1024.0
        )
    }
}

/// This process's private memory now, in KB (cheap: for sampling often).
#[cfg(feature = "measure")]
pub fn private_kb() -> u64 {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
    }
    let mut m = MemCounters { cb: std::mem::size_of::<MemCounters>() as u32, ..Default::default() };
    unsafe {
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, m.cb) == 0 {
            return 0;
        }
    }
    (m.private / 1024) as u64
}

/// The most private memory this process holds while `f` runs, in KB (looked at every
/// millisecond or so, on a thread of its own), and what `f` gives.
#[cfg(feature = "measure")]
pub fn peak_during<T>(f: impl FnOnce() -> T) -> (u64, T) {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Arc;
    let (stop, most) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(private_kb())));
    let (s, m) = (stop.clone(), most.clone());
    let looker = std::thread::spawn(move || {
        while !s.load(Ordering::Relaxed) {
            m.fetch_max(private_kb(), Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    });
    let out = f();
    stop.store(true, Ordering::Relaxed);
    let _ = looker.join();
    (most.load(Ordering::Relaxed), out)
}

/// This process.
pub fn now() -> Weight {
    of(std::process::id()).unwrap_or_default()
}

/// A process by its id (one of this user's).
pub fn of(pid: u32) -> Option<Weight> {
    // PROCESS_QUERY_INFORMATION | PROCESS_VM_READ
    unsafe {
        let h = OpenProcess(0x0400 | 0x0010, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut w = Weight { gdi: GetGuiResources(h, 0), user: GetGuiResources(h, 1), ..Default::default() };
        GetProcessHandleCount(h, &mut w.handles);
        let mut m = MemCounters { cb: std::mem::size_of::<MemCounters>() as u32, ..Default::default() };
        if K32GetProcessMemoryInfo(h, &mut m, m.cb) != 0 {
            w.private_kb = (m.private / 1024) as u64;
            w.peak_private_kb = (m.peak_pagefile / 1024) as u64;
        }
        CloseHandle(h);
        w.threads = threads(pid);
        Some(w)
    }
}

/// The threads of a process, with how often each has woken (SystemProcessInformation).
fn threads(pid: u32) -> Vec<Thread> {
    let mut buf: Vec<u64> = vec![0; 1 << 17];
    unsafe {
        loop {
            let mut ret = 0u32;
            let st = NtQuerySystemInformation(5, buf.as_mut_ptr() as *mut c_void, (buf.len() * 8) as u32, &mut ret);
            // STATUS_INFO_LENGTH_MISMATCH: a larger buffer
            if st == 0xC000_0004u32 as i32 {
                buf = vec![0; buf.len() * 2];
                continue;
            }
            if st != 0 {
                return Vec::new();
            }
            break;
        }
        let base = buf.as_ptr() as *const u8;
        let mut off = 0usize;
        loop {
            let p = base.add(off);
            let next = *(p as *const u32) as usize;
            let count = *(p.add(4) as *const u32) as usize;
            let id = *(p.add(80) as *const usize) as u32;
            if id == pid {
                return (0..count)
                    .map(|i| {
                        let t = p.add(256 + i * 80);
                        Thread { id: *(t.add(48) as *const usize) as u32, switches: *(t.add(64) as *const u32) }
                    })
                    .collect();
            }
            if next == 0 {
                return Vec::new();
            }
            off += next;
        }
    }
}

/// The module a thread of a process started in (its file's name, and the offset in it), when
/// it can be told.
pub fn start_module(pid: u32, tid: u32) -> String {
    #[repr(C)]
    struct ModInfo {
        base: usize,
        size: u32,
        entry: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenThread(access: u32, inherit: i32, tid: u32) -> *mut c_void;
        fn K32EnumProcessModules(p: *mut c_void, mods: *mut usize, size: u32, needed: *mut u32) -> i32;
        fn K32GetModuleInformation(p: *mut c_void, m: usize, info: *mut ModInfo, size: u32) -> i32;
        fn K32GetModuleBaseNameW(p: *mut c_void, m: usize, name: *mut u16, size: u32) -> u32;
        fn GetThreadDescription(h: *mut c_void, desc: *mut *mut u16) -> i32;
        fn LocalFree(p: *mut c_void) -> *mut c_void;
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationThread(h: *mut c_void, class: u32, info: *mut c_void, len: u32, ret: *mut u32) -> i32;
    }
    unsafe {
        // THREAD_QUERY_INFORMATION
        let h = OpenThread(0x0040, 0, tid);
        if h.is_null() {
            return "?".into();
        }
        let mut addr: usize = 0;
        // ThreadQuerySetWin32StartAddress
        let st = NtQueryInformationThread(h, 9, &mut addr as *mut usize as *mut c_void, std::mem::size_of::<usize>() as u32, std::ptr::null_mut());
        // (its name, when it was given one: "rows", "sound")
        let mut desc: *mut u16 = std::ptr::null_mut();
        let named = if GetThreadDescription(h, &mut desc) >= 0 && !desc.is_null() {
            let n = (0..).take_while(|&i| *desc.add(i) != 0).count();
            let name = String::from_utf16_lossy(std::slice::from_raw_parts(desc, n));
            LocalFree(desc as *mut c_void);
            (!name.is_empty()).then(|| format!(" \"{name}\""))
        } else {
            None
        };
        CloseHandle(h);
        if st != 0 || addr == 0 {
            return "?".to_string() + &named.unwrap_or_default();
        }
        let p = OpenProcess(0x0400 | 0x0010, 0, pid);
        if p.is_null() {
            return format!("{addr:#x}") + &named.unwrap_or_default();
        }
        let mut mods = vec![0usize; 1024];
        let mut needed = 0u32;
        let mut found = format!("{addr:#x}");
        if K32EnumProcessModules(p, mods.as_mut_ptr(), (mods.len() * 8) as u32, &mut needed) != 0 {
            for &m in mods.iter().take((needed as usize / 8).min(mods.len())) {
                let mut info = ModInfo { base: 0, size: 0, entry: 0 };
                if K32GetModuleInformation(p, m, &mut info, std::mem::size_of::<ModInfo>() as u32) != 0 && (info.base..info.base + info.size as usize).contains(&addr) {
                    let mut name = [0u16; 260];
                    let n = K32GetModuleBaseNameW(p, m, name.as_mut_ptr(), 260) as usize;
                    found = format!("{}+{:#x}", String::from_utf16_lossy(&name[..n]), addr - info.base);
                    break;
                }
            }
        }
        CloseHandle(p);
        found + &named.unwrap_or_default()
    }
}

/// How often each thread woke between two looks, per second: (thread id, wakes a second),
/// the busiest first; threads that came or went count from zero.
pub fn wakes(a: &Weight, b: &Weight, secs: f64) -> Vec<(u32, f64)> {
    let mut v: Vec<(u32, f64)> = b
        .threads
        .iter()
        .map(|t| {
            let before = a.threads.iter().find(|o| o.id == t.id).map(|o| o.switches).unwrap_or(0);
            (t.id, t.switches.saturating_sub(before) as f64 / secs)
        })
        .collect();
    v.sort_by(|x, y| y.1.total_cmp(&x.1));
    v
}

#[cfg(test)]
mod probe {
    use super::*;

    /// This process is weighed: something of everything, and its own thread among them.
    #[test]
    fn a_process_is_weighed() {
        let w = now();
        assert!(w.handles > 0 && w.private_kb > 0, "{w:?}");
        assert!(!w.threads.is_empty());
        let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        assert!(w.threads.iter().any(|t| t.id == me));
    }

    /// (by hand) How often each thread of a running Skyshot wakes while it rests:
    /// `WEIGH_PID=1234 cargo test --release how_often_a_skyshot_wakes -- --ignored --nocapture`
    /// (`WEIGH_SECS`, 20 if not given).
    #[test]
    #[ignore]
    fn how_often_a_skyshot_wakes() {
        let pid: u32 = std::env::var("WEIGH_PID").expect("WEIGH_PID").parse().unwrap();
        let secs: f64 = std::env::var("WEIGH_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(20.0);
        let a = of(pid).expect("that process");
        std::thread::sleep(std::time::Duration::from_secs_f64(secs));
        let b = of(pid).expect("that process");
        eprintln!("before: {}\nafter:  {}", a.line(), b.line());
        for (id, rate) in wakes(&a, &b, secs) {
            eprintln!("thread {id}: {rate:.2} wakes/s, started in {}", start_module(pid, id));
        }
    }
}
