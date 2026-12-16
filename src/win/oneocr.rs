//! The sharper text recognition (Settings > Capture, off by default): OneOCR, the engine that
//! comes with Windows 11's Snipping Tool (and its Photos app). Nothing of it is in Skyshot.
//! Its three files are used from a folder "oneocr" beside skyshot.exe where the user keeps
//! them; else Skyshot copies them once from the Snipping Tool's (or Photos') installed package,
//! found through the package API, into a folder of its own on this PC (Windows does not let a
//! program load them inside the package), and again when the package was updated. They go
//! nowhere else.
//!
//! Its functions are not documented: each is looked up by name and every answer checked.
//! Whatever is missing or fails, Windows' own recognition (ocr.rs) reads instead.

use crate::output::Image;
use std::ffi::{c_char, c_void, CStr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR};

/// The files that make the engine, all in one folder.
pub const FILES: [&str; 3] = ["oneocr.dll", "oneocr.onemodel", "onnxruntime.dll"];
/// The folder beside skyshot.exe (or in "Skyshot data") where a user may keep them.
pub const FOLDER: &str = "oneocr";
/// The packages that bring the engine (family names), and the folder in each that holds it.
const PACKAGES: [(&str, &str); 3] = [("Microsoft.ScreenSketch_8wekyb3d8bbwe", "SnippingTool"), ("Microsoft.ScreenSketch_8wekyb3d8bbwe", ""), ("Microsoft.Windows.Photos_8wekyb3d8bbwe", "")];
/// What its model is opened with (the same in every copy of it).
const KEY: &CStr = c"kj)TGtrK>f]b[Piow.gU+nC@s\"\"\"\"\"\"4";
/// The largest side of a picture it is given (larger ones are made smaller first).
pub const MAX_SIDE: usize = 10_000;
/// The smallest side: a smaller picture gets a wider border.
pub const MIN_SIDE: usize = 50;
/// How long a reading may take before Windows' own is asked instead; the first also loads the
/// model.
const READ_WAIT: Duration = Duration::from_secs(10);
const LOAD_WAIT: Duration = Duration::from_secs(15);
/// How long the engine may sit unused before it lets go of its models and its threads (about
/// 150 threads and 120 MB once it has read a few pictures; 0.1 s to load it again): Skyshot
/// rests light between readings (owner's report of 179 threads, 16 Dec 2026).
const IDLE: Duration = Duration::from_secs(30);
/// When the engine was last used, by `ms`.
static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Whether the thread that puts an idle engine to rest is running.
static RESTER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether an engine last used at `last`, and held by a reading since `held` (0: not), is
/// to be put to rest at `now` (all in `ms`).
fn rests(now: u64, last: u64, held: u64) -> bool {
    held == 0 && now.saturating_sub(last) >= IDLE.as_millis() as u64
}

/// Puts the engine to rest once it has been unused for `IDLE`: it is released and loaded
/// again by the next reading. One such thread while the engine is loaded; it ends with it.
fn rest_when_idle() {
    if RESTER.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new().spawn(|| loop {
        std::thread::sleep(Duration::from_secs(5));
        let Ok(mut s) = SLOT.try_lock() else { continue };
        match &*s {
            Slot::Ready(_) if rests(ms(), LAST.load(Ordering::Relaxed), HELD.load(Ordering::Relaxed)) => {
                if let Slot::Ready(e) = std::mem::replace(&mut *s, Slot::Untried) {
                    e.release();
                }
                WARMING.store(false, Ordering::SeqCst);
                RESTER.store(false, Ordering::SeqCst);
                return;
            }
            Slot::Ready(_) => {}
            _ => {
                RESTER.store(false, Ordering::SeqCst);
                return;
            }
        }
    });
    if spawned.is_err() {
        RESTER.store(false, Ordering::SeqCst);
    }
}

/// A word read, with its four corners (x, y each, clockwise from the top left) in pixels of
/// the picture given. They come line after line, each line's words in its order.
pub type Found = (String, [f32; 8]);

type Status = i32;
type Handle = *mut c_void;
#[repr(C)]
struct RawImage {
    /// 3: four bytes a pixel, blue first.
    kind: i32,
    w: i32,
    h: i32,
    _reserved: i32,
    step: i64,
    data: *const u8,
}

/// The engine's functions, each found by name.
struct Api {
    create_init: unsafe extern "C" fn(*mut Handle) -> Status,
    delay_load: unsafe extern "C" fn(Handle, u8) -> Status,
    create_pipeline: unsafe extern "C" fn(*const c_char, *const c_char, Handle, *mut Handle) -> Status,
    create_process: unsafe extern "C" fn(*mut Handle) -> Status,
    max_lines: unsafe extern "C" fn(Handle, i64) -> Status,
    run: unsafe extern "C" fn(Handle, *const RawImage, Handle, *mut Handle) -> Status,
    line_count: unsafe extern "C" fn(Handle, *mut i64) -> Status,
    line: unsafe extern "C" fn(Handle, i64, *mut Handle) -> Status,
    word_count: unsafe extern "C" fn(Handle, *mut i64) -> Status,
    word: unsafe extern "C" fn(Handle, i64, *mut Handle) -> Status,
    word_text: unsafe extern "C" fn(Handle, *mut *const c_char) -> Status,
    word_box: unsafe extern "C" fn(Handle, *mut *const [f32; 8]) -> Status,
    release_result: unsafe extern "C" fn(Handle),
    release_init: unsafe extern "C" fn(Handle),
    release_pipeline: unsafe extern "C" fn(Handle),
    release_process: unsafe extern "C" fn(Handle),
}

impl Api {
    /// Every function by its name from `find`; None if one is missing.
    fn resolve(find: impl Fn(&CStr) -> *const c_void) -> Option<Api> {
        const NAMES: [&CStr; 16] = [
            c"CreateOcrInitOptions",
            c"OcrInitOptionsSetUseModelDelayLoad",
            c"CreateOcrPipeline",
            c"CreateOcrProcessOptions",
            c"OcrProcessOptionsSetMaxRecognitionLineCount",
            c"RunOcrPipeline",
            c"GetOcrLineCount",
            c"GetOcrLine",
            c"GetOcrLineWordCount",
            c"GetOcrWord",
            c"GetOcrWordContent",
            c"GetOcrWordBoundingBox",
            c"ReleaseOcrResult",
            c"ReleaseOcrInitOptions",
            c"ReleaseOcrPipeline",
            c"ReleaseOcrProcessOptions",
        ];
        let mut p = [std::ptr::null(); 16];
        for (at, name) in p.iter_mut().zip(NAMES) {
            *at = find(name);
            if at.is_null() {
                note("it lacks a function");
                return None;
            }
        }
        // SAFETY: each an export of that name (none null), of the type its field is (see the top).
        unsafe {
            use std::mem::transmute as t;
            Some(Api {
                create_init: t(p[0]),
                delay_load: t(p[1]),
                create_pipeline: t(p[2]),
                create_process: t(p[3]),
                max_lines: t(p[4]),
                run: t(p[5]),
                line_count: t(p[6]),
                line: t(p[7]),
                word_count: t(p[8]),
                word: t(p[9]),
                word_text: t(p[10]),
                word_box: t(p[11]),
                release_result: t(p[12]),
                release_init: t(p[13]),
                release_pipeline: t(p[14]),
                release_process: t(p[15]),
            })
        }
    }
}

/// The engine, loaded once and kept.
struct Engine {
    api: Api,
    init: Handle,
    pipeline: Handle,
    process: Handle,
}

// SAFETY: its handles are used by one thread at a time (`SLOT`'s lock).
unsafe impl Send for Engine {}

impl Engine {
    /// The words in the picture, line by line; None when the engine failed.
    fn read(&self, img: &Image) -> Option<Vec<Found>> {
        let raw = RawImage { kind: 3, w: img.w as i32, h: img.h as i32, _reserved: 0, step: img.w as i64 * 4, data: img.px.as_ptr() };
        if img.px.len() < img.w as usize * img.h as usize * 4 {
            return None;
        }
        let a = &self.api;
        let mut result: Handle = std::ptr::null_mut();
        // SAFETY: the handles are the engine's own; `raw` points at the picture, which outlives
        // the call; each answer is checked before it is used and the result released once.
        unsafe {
            let ok = (a.run)(self.pipeline, &raw, self.process, &mut result) == 0;
            if result.is_null() {
                return None;
            }
            let words = if ok { self.words(result) } else { None };
            (a.release_result)(result);
            words
        }
    }

    unsafe fn words(&self, result: Handle) -> Option<Vec<Found>> {
        let a = &self.api;
        let mut n = 0i64;
        if (a.line_count)(result, &mut n) != 0 || !(0..=100_000).contains(&n) {
            return None;
        }
        let mut words = Vec::new();
        for i in 0..n {
            let mut line: Handle = std::ptr::null_mut();
            if (a.line)(result, i, &mut line) != 0 || line.is_null() {
                continue;
            }
            let mut m = 0i64;
            if (a.word_count)(line, &mut m) != 0 || !(0..=100_000).contains(&m) {
                continue;
            }
            for j in 0..m {
                let mut word: Handle = std::ptr::null_mut();
                if (a.word)(line, j, &mut word) != 0 || word.is_null() {
                    continue;
                }
                let (mut text, mut b): (*const c_char, *const [f32; 8]) = (std::ptr::null(), std::ptr::null());
                if (a.word_text)(word, &mut text) != 0 || text.is_null() || (a.word_box)(word, &mut b) != 0 || b.is_null() {
                    continue;
                }
                words.push((CStr::from_ptr(text).to_string_lossy().into_owned(), b.read_unaligned()));
            }
        }
        Some(words)
    }

    fn release(self) {
        // SAFETY: each handle was made by the engine and is released once.
        unsafe {
            (self.api.release_process)(self.process);
            (self.api.release_pipeline)(self.pipeline);
            (self.api.release_init)(self.init);
        }
    }
}

/// The words of what was read as Skyshot's list, in reading order: each word's box (the
/// smallest upright one around its corners) in pixels of the picture before it was given,
/// `k` pixels given to one of it and `pad` pixels of border taken off each side. Words of no
/// text, or of no sensible box, are left out.
pub fn words_of(found: &[Found], k: f32, pad: f32) -> Vec<crate::ui::words::Word> {
    let mut out = Vec::new();
    for (text, b) in found {
        let text = text.trim();
        if text.is_empty() || b.iter().any(|v| !v.is_finite()) || k <= 0.0 {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (b[0], b[1], b[0], b[1]);
        for c in b.chunks_exact(2) {
            (x0, y0, x1, y1) = (x0.min(c[0]), y0.min(c[1]), x1.max(c[0]), y1.max(c[1]));
        }
        out.push(crate::ui::words::Word { x: x0 / k - pad, y: y0 / k - pad, w: (x1 - x0) / k, h: (y1 - y0) / k, text: text.to_string() });
    }
    out
}

enum Slot {
    /// Not looked for yet.
    Untried,
    Ready(Engine),
    /// Not found, failed to load, or released at the exit.
    Gone,
}

static SLOT: Mutex<Slot> = Mutex::new(Slot::Untried);
/// Since when a reading has held the engine (a reading that never ends is not waited for again).
static HELD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The clock of `HELD`, in milliseconds.
fn ms() -> u64 {
    // SAFETY: no arguments.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}
/// Whether the user wants it: 0 not yet told (each thread's settings say), 1 no, 2 yes. The
/// settings are each thread's own copy; this is the newest, for the history's reading thread.
static WANT: AtomicU8 = AtomicU8::new(0);

fn slot() -> std::sync::MutexGuard<'static, Slot> {
    SLOT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Told whether the user wants the sharper recognition (the settings of the thread that knows).
pub fn want(on: bool) {
    WANT.store(1 + on as u8, Ordering::Relaxed);
}

/// Whether the user wants it: as last told, else as this thread's settings say.
pub fn wanted() -> bool {
    match WANT.load(Ordering::Relaxed) {
        0 => crate::config::get().sharper_ocr,
        w => w == 2,
    }
}

/// One line for whoever reads `SKYSHOT_LOG` (never what was read).
fn note(line: &str) {
    if let Some(f) = std::env::var_os("SKYSHOT_LOG") {
        use std::io::Write;
        if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = writeln!(out, "ocr: sharper recognition: {line}; Windows' own reads instead");
        }
    }
}

/// The folders where the user keeps the files: beside skyshot.exe (and a test's own).
fn own_places() -> Vec<PathBuf> {
    let mut at = Vec::new();
    if let Some(d) = crate::test_env("SKYSHOT_ONEOCR_DIR") {
        at.push(PathBuf::from(d));
    }
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        at.push(d.join(FOLDER));
    }
    at
}

/// The packages' folders that hold the files.
fn sources() -> Vec<PathBuf> {
    let mut at = Vec::new();
    for (family, sub) in PACKAGES {
        for p in package_paths(family) {
            at.push(if sub.is_empty() { p } else { p.join(sub) });
        }
    }
    at
}

/// Where Skyshot keeps its copy: a portable copy's "Skyshot data\oneocr" (where its user may
/// also keep the files: then they are used as they are), else Skyshot\oneocr in this PC's
/// local app data (a Store copy's is its package's own, where Windows puts it). In tests only
/// where a test says.
fn copy_dir() -> Option<PathBuf> {
    #[cfg(test)]
    return std::env::var_os("SKYSHOT_ONEOCR_COPY").map(PathBuf::from);
    #[cfg(not(test))]
    {
        if crate::test_mode() {
            return crate::test_env("SKYSHOT_ONEOCR_COPY").map(PathBuf::from);
        }
        if let Some(d) = crate::config::portable() {
            return Some(d.join(FOLDER));
        }
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        local.is_absolute().then(|| local.join("Skyshot").join(FOLDER))
    }
}

/// The folder the engine is loaded from: the user's own; else Skyshot's copy, made or brought
/// up to date first.
fn folder() -> Result<PathBuf, &'static str> {
    if let Some(d) = folder_in(&own_places()) {
        return Ok(d);
    }
    let dest = copy_dir().ok_or("it is not on this PC")?;
    refresh(&dest, folder_in(&sources()).as_deref())?;
    Ok(dest)
}

/// The file in Skyshot's copy that says where it came from and which files they were.
pub const MARK: &str = "copied-by-skyshot.txt";

/// Where the files of `src` came from and which they are (size and time of each).
fn stamp(src: &Path) -> Option<String> {
    let mut s = src.to_string_lossy().into_owned();
    for f in FILES {
        use std::os::windows::fs::MetadataExt;
        let m = std::fs::metadata(src.join(f)).ok()?;
        s += &format!("\n{f} {} {}", m.len(), m.last_write_time());
    }
    Some(s)
}

/// Brings Skyshot's copy in `dest` up to date with the package's files in `src` (None: none
/// on this PC): copied when it is missing or they differ, each file under a name of its own
/// first, then put in place; true when it copied. Files the user put there (no `MARK`) are
/// never touched, and a copy kept stays when the package is gone.
pub fn refresh(dest: &Path, src: Option<&Path>) -> Result<bool, &'static str> {
    let have = FILES.iter().all(|f| dest.join(f).is_file());
    let mark = std::fs::read_to_string(dest.join(MARK)).ok();
    if have && mark.is_none() {
        return Ok(false);
    }
    let Some(src) = src else {
        return if have { Ok(false) } else { Err("it is not on this PC") };
    };
    let stamp = stamp(src).ok_or("its files cannot be read")?;
    if have && mark.as_deref() == Some(stamp.as_str()) {
        return Ok(false);
    }
    let part = |f: &str| dest.join(format!("{f}.part"));
    let copied = std::fs::create_dir_all(dest).is_ok()
        // (the folder is Skyshot's, and its copy not whole, until the end)
        && crate::config::write_safely(&dest.join(MARK), b"copying")
        && FILES.iter().all(|f| std::fs::copy(src.join(f), part(f)).is_ok())
        && FILES.iter().all(|f| std::fs::rename(part(f), dest.join(f)).is_ok())
        && crate::config::write_safely(&dest.join(MARK), stamp.as_bytes());
    if !copied {
        for f in FILES {
            let _ = std::fs::remove_file(part(f));
        }
        return Err("it could not be copied");
    }
    Ok(true)
}

/// The first of `places` that holds all three files.
pub fn folder_in(places: &[PathBuf]) -> Option<PathBuf> {
    places.iter().find(|d| FILES.iter().all(|f| d.join(f).is_file())).cloned()
}

/// Where the packages of a family are installed for this user (documented: appmodel.h).
fn package_paths(family: &str) -> Vec<PathBuf> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetPackagesByPackageFamily(family: *const u16, count: *mut u32, names: *mut *mut u16, len: *mut u32, buf: *mut u16) -> u32;
        fn GetPackagePathByFullName(name: *const u16, len: *mut u32, path: *mut u16) -> u32;
    }
    let fam = crate::win::wide(family);
    let (mut count, mut len) = (0u32, 0u32);
    let mut out = Vec::new();
    // SAFETY: sizes asked for first, then buffers of those sizes; every answer checked.
    unsafe {
        if GetPackagesByPackageFamily(fam.as_ptr(), &mut count, std::ptr::null_mut(), &mut len, std::ptr::null_mut()) != 122 || count == 0 || count > 64 || len > 65_536 {
            return out;
        }
        let mut names = vec![std::ptr::null_mut::<u16>(); count as usize];
        let mut buf = vec![0u16; len as usize];
        if GetPackagesByPackageFamily(fam.as_ptr(), &mut count, names.as_mut_ptr(), &mut len, buf.as_mut_ptr()) != 0 {
            return out;
        }
        for &name in names.iter().take(count as usize).filter(|n| !n.is_null()) {
            let mut n = 0u32;
            if GetPackagePathByFullName(name, &mut n, std::ptr::null_mut()) != 122 || n == 0 || n > 32_768 {
                continue;
            }
            let mut p = vec![0u16; n as usize];
            if GetPackagePathByFullName(name, &mut n, p.as_mut_ptr()) == 0 {
                let end = p.iter().position(|c| *c == 0).unwrap_or(p.len());
                out.push(PathBuf::from(String::from_utf16_lossy(&p[..end])));
            }
        }
    }
    out
}

/// A path the engine can be given (it takes 8-bit text): as it is when plain ASCII, else its
/// short form, if that is.
fn narrow(p: &Path) -> Option<std::ffi::CString> {
    let mut s = p.to_string_lossy().into_owned();
    if !s.is_ascii() {
        let w = crate::win::wide(&s);
        let mut buf = [0u16; 1024];
        // SAFETY: a wide path ending in 0 and a buffer of the length given.
        let n = unsafe { windows_sys::Win32::Storage::FileSystem::GetShortPathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
        s = String::from_utf16_lossy(buf.get(..n).filter(|_| n > 0)?);
    }
    s.is_ascii().then(|| std::ffi::CString::new(s).ok()).flatten()
}

/// Loads the engine from `dir`: Err says why not.
fn load(dir: &Path) -> Result<Engine, &'static str> {
    if !FILES.iter().all(|f| dir.join(f).is_file()) {
        return Err("a file is missing");
    }
    let model = narrow(&dir.join(FILES[1])).ok_or("its folder's path cannot be given to it")?;
    let dll = crate::win::wide(&dir.join(FILES[0]).to_string_lossy());
    // (its onnxruntime.dll from the same folder, not one of another program)
    // SAFETY: a wide path ending in 0.
    let lib: HMODULE = unsafe { LoadLibraryExW(dll.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) };
    if lib.is_null() {
        return Err("it could not be loaded");
    }
    // SAFETY: a module that is loaded, asked for names ending in 0.
    let Some(api) = Api::resolve(|n| unsafe { GetProcAddress(lib, n.as_ptr().cast()) }.map_or(std::ptr::null(), |f| f as *const c_void)) else {
        // (none of its code was run but its start: it can go)
        unsafe { FreeLibrary(lib) };
        return Err("it lacks a function");
    };
    let mut e = Engine { api, init: std::ptr::null_mut(), pipeline: std::ptr::null_mut(), process: std::ptr::null_mut() };
    // SAFETY: each call with what it was found to take; each answer checked; what was made
    // is released if a later step fails. (The library stays: its threads may have started.)
    unsafe {
        let a = &e.api;
        let started = (a.create_init)(&mut e.init) == 0
            && !e.init.is_null()
            // (its models are loaded when first needed: the same words, about 60 MB less, and
            // a load of 0.1 s instead of 0.37 s, measured 16 Dec 2026)
            && (a.delay_load)(e.init, 1) == 0
            && (a.create_pipeline)(model.as_ptr(), KEY.as_ptr(), e.init, &mut e.pipeline) == 0
            && !e.pipeline.is_null()
            && (a.create_process)(&mut e.process) == 0
            && !e.process.is_null()
            && (a.max_lines)(e.process, 1000) == 0;
        if !started {
            for (h, release) in [(e.process, a.release_process), (e.pipeline, a.release_pipeline), (e.init, a.release_init)] {
                if !h.is_null() {
                    release(h);
                }
            }
            return Err("its model or options could not be made");
        }
    }
    Ok(e)
}

/// The engine is being loaded ahead (`found`).
static WARMING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the engine is here, for what Settings says under its switch while it is on. Not
/// tried yet, it is loaded now on a thread of its own (as the first reading would; its files
/// may be there and still refused), and is taken to be here meanwhile.
pub fn found() -> bool {
    match SLOT.try_lock().as_deref() {
        Ok(Slot::Gone) => false,
        Ok(Slot::Untried) => {
            if !WARMING.swap(true, Ordering::SeqCst) {
                start(None, false);
            }
            true
        }
        // (loaded, or held while it loads or reads)
        _ => true,
    }
}

/// (any thread; waits at most a few seconds) Reads the picture with the engine, loaded the
/// first time: its lines, or None when it is not there, failed, or took too long (then
/// Windows' own reads). `quiet`: for the history, on a thread that runs only while nothing else
/// wants the processor.
pub fn read(img: Image, quiet: bool) -> Option<Vec<Found>> {
    // (not loaded yet, or held by another reading that may be loading it: room for the load)
    let ready = match SLOT.try_lock().as_deref() {
        Ok(Slot::Gone) => return None,
        Ok(Slot::Ready(_)) => true,
        _ => false,
    };
    // (a reading that has held it far too long: it is not waited for again)
    let held = HELD.load(Ordering::Relaxed);
    if held != 0 && ms().saturating_sub(held) > READ_WAIT.as_millis() as u64 {
        return None;
    }
    let answer = start(Some(img), quiet)?;
    let wait = if ready { READ_WAIT } else { LOAD_WAIT + READ_WAIT };
    let got = answer.0.lock().unwrap_or_else(|e| e.into_inner());
    let (mut got, _) = answer.1.wait_timeout_while(got, wait, |r| r.is_none()).unwrap_or_else(|e| e.into_inner());
    got.take().unwrap_or_else(|| {
        note("it took too long");
        None
    })
}

/// What a reading's thread answers, when it has.
type Answer = std::sync::Arc<(Mutex<Option<Option<Vec<Found>>>>, std::sync::Condvar)>;

/// Reads `img` on a thread of its own (only loads the engine, without one).
fn start(img: Option<Image>, quiet: bool) -> Option<Answer> {
    let answer = Answer::default();
    let a = answer.clone();
    std::thread::Builder::new()
        .spawn(move || {
            if quiet {
                use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
                // SAFETY: the calling thread's own handle, and a priority Windows knows.
                unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
            }
            let r = read_now(img.as_ref());
            *a.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            a.1.notify_all();
        })
        .ok()?;
    Some(answer)
}

/// The engine loaded, the first time it is asked for: found or gone for good.
fn ensure(s: &mut Slot) {
    if matches!(*s, Slot::Untried) {
        *s = match folder().and_then(|d| load(&d)) {
            Ok(e) => {
                LAST.store(ms(), Ordering::Relaxed);
                rest_when_idle();
                Slot::Ready(e)
            }
            Err(why) => {
                note(why);
                Slot::Gone
            }
        };
    }
}

/// Reads on this thread, loading the engine the first time (without a picture, only that).
fn read_now(img: Option<&Image>) -> Option<Vec<Found>> {
    let mut s = slot();
    ensure(&mut s);
    let (Slot::Ready(e), Some(img)) = (&*s, img) else { return None };
    HELD.store(ms().max(1), Ordering::Relaxed);
    let r = e.read(img);
    HELD.store(0, Ordering::Relaxed);
    LAST.store(ms(), Ordering::Relaxed);
    if r.is_none() {
        note("it failed to read a picture");
    }
    r
}

/// At the exit: the engine lets go of what it holds (unless a reading still holds it: then
/// Windows does, as the process ends).
pub fn release() {
    let start = Instant::now();
    loop {
        if let Ok(mut s) = SLOT.try_lock() {
            if let Slot::Ready(e) = std::mem::replace(&mut *s, Slot::Gone) {
                e.release();
            }
            return;
        }
        if start.elapsed() > Duration::from_millis(300) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("skyshot-oneocr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// No folder, a folder short of a file, a folder of files that are no engine: each is
    /// refused without a crash, and the first folder that holds all three is the one used.
    #[test]
    fn the_loader_refuses_what_is_not_the_engine() {
        let none = std::env::temp_dir().join("skyshot-oneocr-no-such-folder");
        assert!(folder_in(&[none.clone()]).is_none());
        assert_eq!(load(&none).err(), Some("a file is missing"));
        let short = temp("short");
        for f in &FILES[..2] {
            std::fs::write(short.join(f), b"not it").unwrap();
        }
        assert!(folder_in(&[short.clone()]).is_none());
        assert_eq!(load(&short).err(), Some("a file is missing"));
        let fake = temp("fake");
        for f in FILES {
            std::fs::write(fake.join(f), b"not a library").unwrap();
        }
        assert_eq!(folder_in(&[none, short.clone(), fake.clone()]), Some(fake.clone()));
        assert_eq!(load(&fake).err(), Some("it could not be loaded"));
        let _ = std::fs::remove_dir_all(short);
        let _ = std::fs::remove_dir_all(fake);
    }

    /// Skyshot's copy of a package's files (made-up folders, never the real package): made
    /// whole the first time, with a note of where from; left alone while the files are the
    /// same; made again when they changed (an updated package); kept when the package is gone;
    /// never made of a package short of a file; and files the user put there are never touched.
    #[test]
    fn the_copy_is_made_once_and_again_when_the_package_changes() {
        let src = temp("src");
        let dest = temp("copy").join("oneocr");
        for f in FILES {
            std::fs::write(src.join(f), format!("{f} one")).unwrap();
        }
        assert_eq!(refresh(&dest, None), Err("it is not on this PC"));
        assert_eq!(refresh(&dest, Some(&src)), Ok(true));
        for f in FILES {
            assert_eq!(std::fs::read_to_string(dest.join(f)).unwrap(), format!("{f} one"));
            assert!(!dest.join(format!("{f}.part")).exists());
        }
        assert!(std::fs::read_to_string(dest.join(MARK)).unwrap().contains("oneocr.onemodel 19 "));
        assert_eq!(folder_in(&[dest.clone()]), Some(dest.clone()));
        assert_eq!(refresh(&dest, Some(&src)), Ok(false));
        // (the package updated: another size)
        std::fs::write(src.join(FILES[1]), "oneocr.onemodel two, larger").unwrap();
        assert_eq!(refresh(&dest, Some(&src)), Ok(true));
        assert_eq!(std::fs::read_to_string(dest.join(FILES[1])).unwrap(), "oneocr.onemodel two, larger");
        assert_eq!(refresh(&dest, Some(&src)), Ok(false));
        // (the package gone: the copy stays and is used)
        assert_eq!(refresh(&dest, None), Ok(false));
        // (a package short of a file: no copy, and nothing half made is trusted)
        let short = temp("short-src");
        std::fs::write(short.join(FILES[0]), "x").unwrap();
        let other = temp("copy2").join("oneocr");
        assert_eq!(refresh(&other, Some(&short)), Err("its files cannot be read"));
        assert!(folder_in(&[other.clone()]).is_none());
        // (the user's own files, without the note: never touched)
        let own = temp("own");
        for f in FILES {
            std::fs::write(own.join(f), "mine").unwrap();
        }
        assert_eq!(refresh(&own, Some(&src)), Ok(false));
        assert!(FILES.iter().all(|f| std::fs::read_to_string(own.join(f)).unwrap() == "mine") && !own.join(MARK).exists());
        // (a copy cut off halfway: its note does not match, so it is made again)
        std::fs::write(dest.join(MARK), "copying").unwrap();
        assert_eq!(refresh(&dest, Some(&src)), Ok(true));
        for d in [src, dest.parent().unwrap().to_path_buf(), short, other.parent().unwrap().to_path_buf(), own] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// A library without one of the functions is refused; with all of them, each is found.
    #[test]
    fn a_missing_function_is_refused() {
        extern "C" fn stub() {}
        let all = |_: &CStr| stub as *const c_void;
        assert!(Api::resolve(all).is_some());
        for gone in [c"CreateOcrPipeline", c"GetOcrWordBoundingBox", c"ReleaseOcrResult"] {
            assert!(Api::resolve(|n| if n == gone { std::ptr::null() } else { stub as *const c_void }).is_none(), "{gone:?}");
        }
    }

    /// The engine's words become Skyshot's: line after line, in its order; boxes upright
    /// around the corners, back in the picture's own pixels; empty words and broken boxes left
    /// out; spaces around a word trimmed.
    #[test]
    fn its_words_become_skyshots() {
        let quad = |x: f32, y: f32, w: f32, h: f32| [x, y, x + w, y, x + w, y + h, x, y + h];
        let lines: Vec<Found> = vec![
            ("Hello ".into(), quad(44.0, 24.0, 100.0, 30.0)),
            ("world".into(), quad(164.0, 24.0, 110.0, 30.0)),
            (" ".into(), quad(0.0, 0.0, 5.0, 5.0)),
            ("bad".into(), [f32::NAN; 8]),
            // (a slanted box: its corners are not in order of size)
            ("tilt".into(), [60.0, 110.0, 140.0, 100.0, 144.0, 130.0, 64.0, 140.0]),
        ];
        let w = words_of(&lines, 2.0, 12.0);
        let texts: Vec<&str> = w.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(texts, ["Hello", "world", "tilt"]);
        assert_eq!((w[0].x, w[0].y, w[0].w, w[0].h), (10.0, 0.0, 50.0, 15.0));
        assert_eq!((w[1].x, w[1].w), (70.0, 55.0));
        assert_eq!((w[2].x, w[2].y, w[2].w, w[2].h), (18.0, 38.0, 42.0, 20.0));
        assert!(words_of(&lines, 0.0, 12.0).is_empty());
        // (and they go into the same lines and text as Windows' own)
        assert_eq!(crate::ui::words::Words::arrange(w).all(), "Hello world\ntilt");
    }
}

#[cfg(test)]
mod rest_tests {
    use super::*;

    /// An engine rests only once unused for `IDLE`, and never while a reading holds it.
    #[test]
    fn the_engine_rests_only_when_unused_for_a_while() {
        let idle = IDLE.as_millis() as u64;
        assert!(!rests(10_000, 10_000, 0));
        assert!(!rests(10_000 + idle - 1, 10_000, 0));
        assert!(rests(10_000 + idle, 10_000, 0));
        assert!(!rests(10_000 + 10 * idle, 10_000, 9_000), "held by a reading");
        // (a clock that went back counts as just used)
        assert!(!rests(5_000, 10_000, 0));
    }
}

#[cfg(test)]
mod probe {
    use super::*;

    /// (by hand only) What the engine costs the process: its threads and private memory before
    /// it is loaded, once it is, after a reading, and once released. `ONEOCR_DIR` is its folder.
    #[test]
    #[ignore]
    fn what_the_engine_costs() {
        let dir = PathBuf::from(std::env::var("ONEOCR_DIR").expect("ONEOCR_DIR"));
        let delay = std::env::var("ONEOCR_DELAY").is_ok();
        let show = |at: &str| {
            let pid = std::process::id();
            let out = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-Command", &format!("$p=Get-Process -Id {pid}; '{{0}} threads, {{1:N1}} MB private' -f $p.Threads.Count, ($p.PrivateMemorySize64/1MB)")])
                .output()
                .unwrap();
            eprintln!("{at}: {}", String::from_utf8_lossy(&out.stdout).trim());
        };
        show("before");
        let t = Instant::now();
        let e = load(&dir).expect("loaded");
        eprintln!("load took {:?}", t.elapsed());
        if delay {
            eprintln!("(delay load asked)");
        }
        show("loaded");
        let mut px = vec![255u8; 800 * 200 * 4];
        for y in 80..120 {
            for x in 100..700 {
                if (x / 12) % 2 == 0 {
                    let i = (y * 800 + x) * 4;
                    px[i..i + 3].copy_from_slice(&[0, 0, 0]);
                }
            }
        }
        let img = Image { w: 800, h: 200, px };
        let t = Instant::now();
        let _ = e.read(&img);
        eprintln!("first reading took {:?}", t.elapsed());
        show("after a reading");
        // (the same pictures read with and without delay load must give the same words: only
        // how many, never what, is printed)
        if let Ok(pics) = std::env::var("ONEOCR_PICS") {
            let mut total = 0usize;
            let mut hash = 0u64;
            for f in std::fs::read_dir(pics).unwrap().flatten().map(|d| d.path()).filter(|p| p.extension().is_some_and(|x| x == "png") && !p.to_string_lossy().ends_with("-t.png")).take(12) {
                if let Some(img) = std::fs::read(&f).ok().and_then(|d| crate::output::decode_png(&d)) {
                    let words = e.read(&img).unwrap_or_default();
                    total += words.len();
                    for (w, _) in &words {
                        for c in w.bytes() {
                            hash = hash.wrapping_mul(31).wrapping_add(c as u64);
                        }
                    }
                }
            }
            eprintln!("words read: {total}, fingerprint {hash:x}");
            show("after the pictures");
        }
        e.release();
        show("released");
        for round in 2..=3 {
            let e = load(&dir).expect("loaded again");
            let _ = e.read(&img);
            e.release();
            show(&format!("loaded, read and released, round {round}"));
        }
        std::thread::sleep(Duration::from_millis(500));
        show("released, half a second later");
    }
}
