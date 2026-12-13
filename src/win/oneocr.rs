//! The sharper text recognition (Settings > Capture, off by default): OneOCR, the engine that
//! comes with Windows 11's Snipping Tool (and its Photos app). Nothing of it is in Skyshot:
//! its three files are used where they already are, in the Snipping Tool's (or Photos')
//! installed package, found through the package API, or in a folder "oneocr" beside
//! skyshot.exe (a portable copy: also in "Skyshot data") where the user keeps them.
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

/// A line of what was read: its words, each with its four corners (x, y each, clockwise from
/// the top left) in pixels of the picture given.
pub type Line = Vec<(String, [f32; 8])>;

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
        macro_rules! f {
            ($n:literal) => {{
                let p = find($n);
                if p.is_null() {
                    note(&format!("its {} is missing", $n.to_string_lossy()));
                    return None;
                }
                // SAFETY: an export of that name, of the type the field is (see the top).
                unsafe { std::mem::transmute::<*const c_void, _>(p) }
            }};
        }
        Some(Api {
            create_init: f!(c"CreateOcrInitOptions"),
            delay_load: f!(c"OcrInitOptionsSetUseModelDelayLoad"),
            create_pipeline: f!(c"CreateOcrPipeline"),
            create_process: f!(c"CreateOcrProcessOptions"),
            max_lines: f!(c"OcrProcessOptionsSetMaxRecognitionLineCount"),
            run: f!(c"RunOcrPipeline"),
            line_count: f!(c"GetOcrLineCount"),
            line: f!(c"GetOcrLine"),
            word_count: f!(c"GetOcrLineWordCount"),
            word: f!(c"GetOcrWord"),
            word_text: f!(c"GetOcrWordContent"),
            word_box: f!(c"GetOcrWordBoundingBox"),
            release_result: f!(c"ReleaseOcrResult"),
            release_init: f!(c"ReleaseOcrInitOptions"),
            release_pipeline: f!(c"ReleaseOcrPipeline"),
            release_process: f!(c"ReleaseOcrProcessOptions"),
        })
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
    fn read(&self, img: &Image) -> Option<Vec<Line>> {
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
            let lines = if ok { self.lines(result) } else { None };
            (a.release_result)(result);
            lines
        }
    }

    unsafe fn lines(&self, result: Handle) -> Option<Vec<Line>> {
        let a = &self.api;
        let mut n = 0i64;
        if (a.line_count)(result, &mut n) != 0 || !(0..=100_000).contains(&n) {
            return None;
        }
        let mut lines = Vec::new();
        for i in 0..n {
            let mut line: Handle = std::ptr::null_mut();
            if (a.line)(result, i, &mut line) != 0 || line.is_null() {
                continue;
            }
            let mut m = 0i64;
            if (a.word_count)(line, &mut m) != 0 || !(0..=100_000).contains(&m) {
                continue;
            }
            let mut words = Vec::new();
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
            lines.push(words);
        }
        Some(lines)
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
pub fn words_of(lines: &[Line], k: f32, pad: f32) -> Vec<crate::ui::words::Word> {
    let mut out = Vec::new();
    for (text, b) in lines.iter().flatten() {
        let text = text.trim();
        if text.is_empty() || b.iter().any(|v| !v.is_finite()) || k <= 0.0 {
            continue;
        }
        let xs = [b[0], b[2], b[4], b[6]];
        let ys = [b[1], b[3], b[5], b[7]];
        let (x0, x1) = (xs.iter().copied().fold(f32::MAX, f32::min), xs.iter().copied().fold(f32::MIN, f32::max));
        let (y0, y1) = (ys.iter().copied().fold(f32::MAX, f32::min), ys.iter().copied().fold(f32::MIN, f32::max));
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
static HELD: Mutex<Option<Instant>> = Mutex::new(None);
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

/// The folders to look in, in order: the user's own, then the packages'.
fn places() -> Vec<PathBuf> {
    let mut at = Vec::new();
    // (a test's own folder of the files)
    if let Some(d) = crate::test_env("SKYSHOT_ONEOCR_DIR") {
        at.push(PathBuf::from(d));
    }
    if let Some(d) = crate::config::portable() {
        at.push(d.join(FOLDER));
    }
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        at.push(d.join(FOLDER));
    }
    for (family, sub) in PACKAGES {
        for p in package_paths(family) {
            at.push(if sub.is_empty() { p } else { p.join(sub) });
        }
    }
    at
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
    let s = p.to_string_lossy();
    if s.is_ascii() && p.to_str().is_some() {
        return std::ffi::CString::new(s.as_bytes()).ok();
    }
    let w = crate::win::wide(&p.to_string_lossy());
    let mut buf = vec![0u16; 1024];
    // SAFETY: a wide path ending in 0 and a buffer of the length given.
    let n = unsafe { windows_sys::Win32::Storage::FileSystem::GetShortPathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let short = String::from_utf16(buf.get(..n).filter(|_| n > 0)?).ok()?;
    short.is_ascii().then(|| std::ffi::CString::new(short).ok()).flatten()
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
        let fail = |e: &Engine| {
            if !e.process.is_null() {
                (e.api.release_process)(e.process);
            }
            if !e.pipeline.is_null() {
                (e.api.release_pipeline)(e.pipeline);
            }
            if !e.init.is_null() {
                (e.api.release_init)(e.init);
            }
        };
        if (a.create_init)(&mut e.init) != 0 || e.init.is_null() || (a.delay_load)(e.init, 0) != 0 {
            fail(&e);
            return Err("its options could not be made");
        }
        if (a.create_pipeline)(model.as_ptr(), KEY.as_ptr(), e.init, &mut e.pipeline) != 0 || e.pipeline.is_null() {
            fail(&e);
            return Err("its model could not be opened");
        }
        if (a.create_process)(&mut e.process) != 0 || e.process.is_null() || (a.max_lines)(e.process, 1000) != 0 {
            fail(&e);
            return Err("its options could not be made");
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
                let _ = std::thread::Builder::new().name("sharper text recognition".into()).spawn(|| ensure(&mut slot()));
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
pub fn read(img: Image, quiet: bool) -> Option<Vec<Line>> {
    // (not loaded yet, or held by another reading that may be loading it: room for the load)
    let ready = match SLOT.try_lock().as_deref() {
        Ok(Slot::Gone) => return None,
        Ok(Slot::Ready(_)) => true,
        _ => false,
    };
    // (a reading that has held it far too long: it is not waited for again)
    if HELD.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() > READ_WAIT) {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("sharper text recognition".into())
        .spawn(move || {
            if quiet {
                use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
                // SAFETY: the calling thread's own handle, and a priority Windows knows.
                unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
            }
            let _ = tx.send(read_now(&img));
        })
        .ok()?;
    let wait = if ready { READ_WAIT } else { LOAD_WAIT + READ_WAIT };
    match rx.recv_timeout(wait) {
        Ok(r) => r,
        Err(_) => {
            note("it took too long");
            None
        }
    }
}

/// The engine loaded, the first time it is asked for: found or gone for good.
fn ensure(s: &mut Slot) {
    if matches!(*s, Slot::Untried) {
        *s = match folder_in(&places()).ok_or("it is not on this PC").and_then(|d| load(&d)) {
            Ok(e) => Slot::Ready(e),
            Err(why) => {
                note(why);
                Slot::Gone
            }
        };
    }
}

/// Reads on this thread, loading the engine the first time.
fn read_now(img: &Image) -> Option<Vec<Line>> {
    let mut s = slot();
    ensure(&mut s);
    let Slot::Ready(e) = &*s else { return None };
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    let r = e.read(img);
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = None;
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
        let lines: Vec<Line> = vec![
            vec![("Hello ".into(), quad(44.0, 24.0, 100.0, 30.0)), ("world".into(), quad(164.0, 24.0, 110.0, 30.0))],
            vec![(" ".into(), quad(0.0, 0.0, 5.0, 5.0)), ("bad".into(), [f32::NAN; 8])],
            // (a slanted box: its corners are not in order of size)
            vec![("tilt".into(), [60.0, 110.0, 140.0, 100.0, 144.0, 130.0, 64.0, 140.0])],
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
