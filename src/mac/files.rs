//! Output on a Mac: the clipboard, the usual folders, the folder picker.

use crate::output::{encode_png, Image};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSString;
use std::path::{Path, PathBuf};

/// Puts the picture on the clipboard, as a PNG (what the system's own screenshots are).
pub fn copy_to_clipboard(img: &Image) -> bool {
    encode_png(img).map(|png| copy_png(&png)).unwrap_or(false)
}

/// Puts an already encoded PNG on the clipboard.
pub fn copy_png(png: &[u8]) -> bool {
    unsafe {
        let data: Retained<AnyObject> = msg_send![class!(NSData), dataWithBytes: png.as_ptr() as *const std::ffi::c_void, length: png.len()];
        // (in a test, a pasteboard of its own: the owner's clipboard is not touched)
        let pb = super::clip::pasteboard();
        let _: isize = msg_send![&*pb, clearContents];
        let kind = NSString::from_str("public.png");
        msg_send![&*pb, setData: &*data, forType: &*kind]
    }
}

/// Skyshot's own folder in Pictures, or in Movies for recordings.
pub fn default_dir(videos: bool) -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    // (sandboxed, the Mac App Store build's home is its container, whose Pictures stands for
    // the user's own: the user's own is the one it writes to and names)
    #[cfg(feature = "appstore")]
    let home = match home.to_string_lossy().split_once("/Library/Containers/") {
        Some((own, _)) => PathBuf::from(own),
        None => home,
    };
    // (a test run with a settings folder of its own saves into that folder, never into the
    // user's Pictures or Movies)
    let home = match super::test_env("SKYSHOT_CONFIG_DIR") {
        Some(d) => PathBuf::from(d),
        None => home,
    };
    // (the Mac App Store build may write only in Pictures by itself: recordings go there too,
    // until the user picks another folder)
    let videos = videos && !cfg!(feature = "appstore");
    let dir = home.join(if videos { "Movies" } else { "Pictures" }).join("Skyshot");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// The system's folder picker, opened at `start`.
pub fn pick_folder(title: &str, start: &Path) -> Option<PathBuf> {
    unsafe {
        let panel: Retained<AnyObject> = msg_send![class!(NSOpenPanel), openPanel];
        let _: () = msg_send![&*panel, setCanChooseDirectories: true];
        let _: () = msg_send![&*panel, setCanChooseFiles: false];
        let _: () = msg_send![&*panel, setCanCreateDirectories: true];
        let _: () = msg_send![&*panel, setAllowsMultipleSelection: false];
        let _: () = msg_send![&*panel, setMessage: &*NSString::from_str(title)];
        let _: () = msg_send![&*panel, setPrompt: &*NSString::from_str("Choose")];
        let url: Retained<AnyObject> = msg_send![class!(NSURL), fileURLWithPath: &*NSString::from_str(&start.to_string_lossy()), isDirectory: true];
        let _: () = msg_send![&*panel, setDirectoryURL: &*url];
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![&*app, activateIgnoringOtherApps: true];
        let ok: isize = msg_send![&*panel, runModal];
        if ok != 1 {
            return None;
        }
        let url: Option<Retained<AnyObject>> = msg_send![&*panel, URL];
        let url = url?;
        let path: Option<Retained<NSString>> = msg_send![&*url, path];
        let path = PathBuf::from(path?.to_string());
        #[cfg(feature = "appstore")]
        keep_bookmark(&url, &path);
        Some(path)
    }
}

/// The Mac App Store build is sandboxed: a folder the user picked may be written to only while
/// this run lasts, unless it is kept as a security-scoped bookmark and opened again at the
/// next start (`restore_access`). Kept in Skyshot's folder, one line per folder: its path and
/// the bookmark in hex. A folder picked again replaces its line.
#[cfg(feature = "appstore")]
fn bookmarks_file() -> PathBuf {
    crate::config::dir().join("folders.bookmarks")
}

#[cfg(feature = "appstore")]
fn keep_bookmark(url: &AnyObject, path: &Path) {
    unsafe {
        // (NSURLBookmarkCreationWithSecurityScope)
        let data: Option<Retained<AnyObject>> = msg_send![url, bookmarkDataWithOptions: 1usize << 11, includingResourceValuesForKeys: std::ptr::null::<AnyObject>(), relativeToURL: std::ptr::null::<AnyObject>(), error: std::ptr::null_mut::<*mut AnyObject>()];
        let Some(data) = data else { return };
        let len: usize = msg_send![&*data, length];
        let bytes: *const u8 = msg_send![&*data, bytes];
        let hex: String = std::slice::from_raw_parts(bytes, len).iter().map(|b| format!("{b:02x}")).collect();
        let key = path.to_string_lossy().to_string();
        let mut lines: Vec<String> = std::fs::read_to_string(bookmarks_file()).unwrap_or_default().lines().filter(|l| l.split('\t').next() != Some(key.as_str())).map(String::from).collect();
        lines.push(format!("{key}\t{hex}"));
        let _ = std::fs::write(bookmarks_file(), lines.join("\n") + "\n");
        // (and open for this run, as the picker left it)
        let _: bool = msg_send![url, startAccessingSecurityScopedResource];
    }
}

/// At the start of the Mac App Store build: the folders the user picked before are opened
/// again (their bookmarks resolved, their access started); it says how many could be.
#[cfg(feature = "appstore")]
pub fn restore_access() -> (usize, usize) {
    let text = std::fs::read_to_string(bookmarks_file()).unwrap_or_default();
    let (mut ok, mut all) = (0, 0);
    for line in text.lines() {
        let Some((_, hex)) = line.split_once('\t') else { continue };
        all += 1;
        let bytes: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()).collect();
        unsafe {
            let data: Retained<AnyObject> = msg_send![class!(NSData), dataWithBytes: bytes.as_ptr() as *const std::ffi::c_void, length: bytes.len()];
            let mut stale = objc2::runtime::Bool::NO;
            // (NSURLBookmarkResolutionWithSecurityScope)
            let url: Option<Retained<AnyObject>> = msg_send![class!(NSURL), URLByResolvingBookmarkData: &*data, options: 1usize << 10, relativeToURL: std::ptr::null::<AnyObject>(), bookmarkDataIsStale: &mut stale, error: std::ptr::null_mut::<*mut AnyObject>()];
            if let Some(url) = url {
                let started: bool = msg_send![&*url, startAccessingSecurityScopedResource];
                if started {
                    ok += 1;
                }
            }
        }
    }
    (ok, all)
}

/// Shows a file in the Finder, selected in its folder.
pub fn reveal(file: &Path) {
    let _ = std::process::Command::new("open").arg("-R").arg(file).spawn();
}

/// Opens a folder in the Finder.
pub fn open_folder(dir: &Path) {
    let _ = std::process::Command::new("open").arg(dir).spawn();
}

#[link(name = "UniformTypeIdentifiers", kind = "framework")]
extern "C" {}

/// The system's save dialog, opened in `dir` with `name` filled in and the file's kind set by
/// `ext`; None when cancelled. `owner` is not 0 when the capture overlay is open: the dialog
/// then floats above it.
pub fn save_dialog(dir: &Path, name: &str, ext: &str, owner: isize) -> crate::output::Saved {
    use crate::output::Saved;
    match save_dialog_inner(dir, name, ext, owner) {
        Some(Some(p)) => Saved::To(p),
        Some(None) => Saved::Cancelled,
        None => Saved::Failed,
    }
}

/// Some(None) when the user chose Cancel; None when the dialog gave no place.
fn save_dialog_inner(dir: &Path, name: &str, ext: &str, owner: isize) -> Option<Option<PathBuf>> {
    unsafe {
        let panel: Retained<AnyObject> = msg_send![class!(NSSavePanel), savePanel];
        let url: Retained<AnyObject> = msg_send![class!(NSURL), fileURLWithPath: &*NSString::from_str(&dir.to_string_lossy()), isDirectory: true];
        let _: () = msg_send![&*panel, setDirectoryURL: &*url];
        let _: () = msg_send![&*panel, setNameFieldStringValue: &*NSString::from_str(name)];
        let _: () = msg_send![&*panel, setCanCreateDirectories: true];
        // (the kind keeps the ending on the name, whatever is typed)
        let kind: Option<Retained<AnyObject>> = msg_send![class!(UTType), typeWithFilenameExtension: &*NSString::from_str(ext)];
        if let Some(kind) = kind {
            let kinds: Retained<AnyObject> = msg_send![class!(NSArray), arrayWithObject: &*kind];
            let _: () = msg_send![&*panel, setAllowedContentTypes: &*kinds];
        }
        if owner != 0 {
            let _: () = msg_send![&*panel, setLevel: super::surface::LEVEL_OVERLAY + 1];
        }
        // The dialog needs Skyshot in front; afterwards the keyboard goes back to the app that
        // had it (the overlay sees to that itself).
        let before: Option<Retained<AnyObject>> = if owner == 0 {
            let ws: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
            msg_send![&*ws, frontmostApplication]
        } else {
            None
        };
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![&*app, activateIgnoringOtherApps: true];
        test_answer(&panel);
        let ok: isize = msg_send![&*panel, runModal];
        if let Some(b) = &before {
            let _: bool = msg_send![&**b, activateWithOptions: 0usize];
        }
        if ok != 1 {
            return Some(None);
        }
        let url: Option<Retained<AnyObject>> = msg_send![&*panel, URL];
        let path: Option<Retained<NSString>> = msg_send![&*url?, path];
        Some(Some(PathBuf::from(path?.to_string())))
    }
}

/// For the tests: `SKYSHOT_DIALOG_TEST=ok` (or `cancel`, or `rename`) answers the save dialog by itself
/// after a moment, and first saves a picture of the screen with the dialog on it into the
/// test's folder. Without it nothing happens here.
fn test_answer(panel: &AnyObject) {
    let Ok(answer) = super::test_env("SKYSHOT_DIALOG_TEST").ok_or(()) else { return };
    let _ = panel;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1800));
        if let Some(s) = super::capture::screens().first() {
            if let Some((w, h, px)) = super::capture::capture_points(s.x, s.y, s.w, s.h) {
                static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
                let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let img = Image { w: w as u32, h: h as u32, px };
                let _ = std::fs::write(crate::output::pictures_dir().join(format!("dialog-{n}.png")), encode_png(&img).unwrap_or_default());
            }
        }
        unsafe {
            // The answer is a key press, as a person gives it: Return for Save, Esc for Cancel.
            // ("rename" types another name first: X, then Return)
            let keys: &[u16] = match answer.as_str() {
                "ok" => &[36],
                "rename" => &[7, 36],
                _ => &[53],
            };
            for (key, down) in keys.iter().flat_map(|k| [(*k, true), (*k, false)]) {
                let e = super::ffi::CGEventCreateKeyboardEvent(std::ptr::null(), key, down);
                if !e.is_null() {
                    super::ffi::CGEventPost(1, e);
                    super::ffi::CFRelease(e);
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
        }
    });
}
