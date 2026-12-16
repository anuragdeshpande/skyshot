//! Reading the text in a picture on a Mac, with the system's own text recognition (Vision). It
//! runs on this computer; nothing is sent anywhere.

use super::ffi::*;
use crate::output::Image;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use crate::ui::words::{Word, Words};
use objc2_foundation::{NSArray, NSRange, NSRect, NSString};

#[link(name = "Vision", kind = "framework")]
extern "C" {}

pub enum Read {
    /// The words found, each with where it stands in the picture (ui/words.rs puts them into
    /// lines).
    Words(Vec<Word>),
    /// The picture has no text that could be read.
    Nothing,
    /// The text could not be read (the recognition failed).
    Unavailable,
}

/// How sure Vision has to be of a line for it to count (0 to 1). Below it is what an empty
/// part of the screen gives: a few strokes taken for letters.
const SURE: f32 = 0.45;

/// Reads the words in a picture (BGRA, top row first), with where each one is, in pixels from
/// the picture's top-left corner. The languages are found by themselves, so text with č, ć, ž,
/// š keeps its letters (Vision has no Bosnian or Croatian: small print loses some of them).
/// A line Vision is unsure of, or one without a letter or a digit, is left out.
pub fn read(img: Image) -> Read {
    if img.w == 0 || img.h == 0 {
        return Read::Nothing;
    }
    let (iw, ih) = (img.w as f64, img.h as f64);
    unsafe {
        let Some(cg) = cg_image(&img) else { return Read::Unavailable };
        let none: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionary];
        let handler: Allocated<AnyObject> = msg_send![class!(VNImageRequestHandler), alloc];
        let handler: Retained<AnyObject> = msg_send![handler, initWithCGImage: cg as *const CGImage, options: &*none];
        let req: Retained<AnyObject> = msg_send![class!(VNRecognizeTextRequest), new];
        // (accurate, with the language's own spelling, and the language found by itself)
        let _: () = msg_send![&*req, setRecognitionLevel: 0isize];
        let _: () = msg_send![&*req, setUsesLanguageCorrection: true];
        let auto: bool = msg_send![&*req, respondsToSelector: objc2::sel!(setAutomaticallyDetectsLanguage:)];
        if auto {
            let _: () = msg_send![&*req, setAutomaticallyDetectsLanguage: true];
        }
        let reqs = NSArray::from_retained_slice(&[req.clone()]);
        let ok: bool = msg_send![&*handler, performRequests: &*reqs, error: std::ptr::null_mut::<*mut AnyObject>()];
        CGImageRelease(cg);
        if !ok {
            return Read::Unavailable;
        }
        let results: Option<Retained<NSArray<AnyObject>>> = msg_send![&*req, results];
        let mut words = Vec::new();
        for obs in results.iter().flat_map(|r| r.iter()) {
            let cands: Retained<NSArray<AnyObject>> = msg_send![&*obs, topCandidates: 1usize];
            let Some(best) = cands.iter().next() else { continue };
            let sure: f32 = msg_send![&*best, confidence];
            let s: Retained<NSString> = msg_send![&*best, string];
            let line = s.to_string();
            if sure < SURE || !line.chars().any(|c| c.is_alphanumeric()) {
                continue;
            }
            // Each word of the line with its own box (Vision's boxes: 0 to 1, from the bottom
            // left; the ranges count UTF-16 units).
            let line_box: NSRect = msg_send![&*obs, boundingBox];
            let mut at16 = 0usize;
            for (start, word) in split_words(&line) {
                let off16 = line[..start].encode_utf16().count();
                at16 = at16.max(off16);
                let len16 = word.encode_utf16().count();
                let range = NSRange { location: at16, length: len16 };
                at16 += len16;
                let rect: Option<Retained<AnyObject>> = msg_send![&*best, boundingBoxForRange: range, error: std::ptr::null_mut::<*mut AnyObject>()];
                let b: NSRect = match rect {
                    Some(r) => msg_send![&*r, boundingBox],
                    None => line_box,
                };
                words.push(Word {
                    x: (b.origin.x * iw) as f32,
                    y: ((1.0 - b.origin.y - b.size.height) * ih) as f32,
                    w: (b.size.width * iw) as f32,
                    h: (b.size.height * ih) as f32,
                    text: word.to_string(),
                });
            }
        }
        if words.is_empty() {
            Read::Nothing
        } else {
            Read::Words(words)
        }
    }
}

extern "C" {
    /// Sets the calling thread's quality of service (what macOS gives it of the processor).
    fn pthread_set_qos_class_self_np(qos: u32, relative_priority: i32) -> i32;
}

/// The lowest quality of service: work nobody waits for, done when nothing else wants the
/// processor (QOS_CLASS_BACKGROUND).
const QOS_BACKGROUND: u32 = 0x09;

/// The words on a picture (its PNG), in reading order with a space between them, for the
/// search of the history's window (src/history.rs `read_pictures`): empty when it holds none,
/// None when it could not be read. The same recognition as `read`, on a thread of its own that
/// macOS runs only while nothing else wants the processor. What was read is told to nobody but
/// the caller: not to a log, not to a file.
///
/// Read in a process of its own (`Skyshot --read-helper`, kept while pictures come and let go
/// after `HELPER_IDLE` at rest): what Vision keeps after reading (about 20 MB of its models)
/// goes with that process, and Skyshot itself stays light at rest, as Windows' OneOCR is let go
/// after 30 s. When that process cannot be had, read here as before.
#[cfg_attr(test, allow(dead_code))]
pub fn read_quietly(png: &[u8]) -> Option<String> {
    match helper_read(png) {
        Some(got) => got,
        None => read_quietly_here(png),
    }
}

/// The argument that makes this program the reader of the history's pictures.
pub const HELPER_ARG: &str = "--read-helper";

/// How long the reader process stays at rest before it is let go (s), as Windows' OneOCR.
const HELPER_IDLE: u64 = 30;

/// The reader process: its pipes, and when it was last used.
struct Helper {
    child: std::process::Child,
    to: std::process::ChildStdin,
    from: std::io::BufReader<std::process::ChildStdout>,
    used: std::time::Instant,
}

static HELPER: std::sync::Mutex<Option<Helper>> = std::sync::Mutex::new(None);

/// A picture read by the reader process: Some(what `read_quietly` says), or None when the
/// process could not be had or failed (then it is let go, and the next one is made anew).
fn helper_read(png: &[u8]) -> Option<Option<String>> {
    use std::io::{Read as _, Write as _};
    let mut g = HELPER.lock().ok()?;
    if g.is_none() {
        let exe = std::env::current_exe().ok()?;
        let mut child = std::process::Command::new(exe).arg(HELPER_ARG).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().ok()?;
        let to = child.stdin.take()?;
        let from = std::io::BufReader::new(child.stdout.take()?);
        *g = Some(Helper { child, to, from, used: std::time::Instant::now() });
        // (let go after a rest, by a watcher of its own)
        std::thread::spawn(|| loop {
            std::thread::sleep(std::time::Duration::from_secs(5));
            let Ok(mut g) = HELPER.lock() else { return };
            match g.as_ref() {
                None => return,
                Some(h) if h.used.elapsed().as_secs() >= HELPER_IDLE => {
                    if let Some(mut h) = g.take() {
                        drop(h.to);
                        let _ = h.child.wait();
                    }
                    return;
                }
                Some(_) => {}
            }
        });
    }
    let h = g.as_mut()?;
    let asked = (|| -> std::io::Result<Option<String>> {
        h.to.write_all(&(png.len() as u32).to_le_bytes())?;
        h.to.write_all(png)?;
        h.to.flush()?;
        let mut head = [0u8; 5];
        h.from.read_exact(&mut head)?;
        let n = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
        let mut text = vec![0u8; n];
        h.from.read_exact(&mut text)?;
        Ok((head[0] == 1).then(|| String::from_utf8_lossy(&text).into_owned()))
    })();
    match asked {
        Ok(got) => {
            h.used = std::time::Instant::now();
            Some(got)
        }
        Err(_) => {
            if let Some(mut h) = g.take() {
                let _ = h.child.kill();
                let _ = h.child.wait();
            }
            None
        }
    }
}

/// (in the reader process) Pictures in, what was read out, until Skyshot closes the pipe. Each
/// as a length (4 bytes, little endian) and the PNG; each answer as 1 (read) or 0 (could not
/// be read), a length and the words. Nothing goes anywhere else.
pub fn helper_main() {
    use std::io::{Read as _, Write as _};
    let (mut input, mut output) = (std::io::stdin().lock(), std::io::stdout().lock());
    loop {
        let mut len = [0u8; 4];
        if input.read_exact(&mut len).is_err() {
            return;
        }
        let mut png = vec![0u8; u32::from_le_bytes(len) as usize];
        if input.read_exact(&mut png).is_err() {
            return;
        }
        let got = read_quietly_here(&png);
        let text = got.as_deref().unwrap_or("").as_bytes();
        let mut out = vec![got.is_some() as u8];
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(text);
        if output.write_all(&out).and_then(|_| output.flush()).is_err() {
            return;
        }
    }
}

/// For the live test: whether the reader process is there now.
pub fn helper_running() -> bool {
    HELPER.lock().map(|g| g.is_some()).unwrap_or(false)
}

/// The same read, in this process.
fn read_quietly_here(png: &[u8]) -> Option<String> {
    std::thread::scope(|s| {
        s.spawn(|| {
            // SAFETY: a quality of service macOS knows, for the calling thread itself.
            unsafe {
                pthread_set_qos_class_self_np(QOS_BACKGROUND, 0);
            }
            // (Vision's objects let go of here, picture by picture, not at the end of the pass)
            objc2::rc::autoreleasepool(|_| {
                let img = crate::output::decode_png(png).filter(|i| i.w > 0 && i.h > 0)?;
                match read(img) {
                    Read::Words(words) => Some(Words::arrange(words).all()),
                    Read::Nothing => Some(String::new()),
                    Read::Unavailable => None,
                }
            })
        })
        .join()
        .ok()
        .flatten()
    })
}

/// `SKYSHOT_VISION_TEST=1`: pictures with words read as the history reads them
/// (`read_quietly`), one after the other, then the first again after a rest; the log says for
/// each how long it took, how many words, and a fingerprint of what was read (never the words
/// themselves). Skyshot stays at rest after, to be measured from outside; it quits after 90 s.
pub fn vision_test() {
    use std::hash::{Hash, Hasher};
    let pics: Vec<Vec<u8>> = (0..4u32)
        .filter_map(|i| {
            let words = format!("Invoice {} Thursday budget meeting moved {}", 1000 + i, i * 7);
            let mut img = Image { w: 1400, h: 220, px: [255u8, 255, 255, 255].repeat(1400 * 220) };
            super::text::draw_px(&mut img.px, 1400, 220, 30, 60, &words, 48.0, 0x101010);
            crate::output::encode_png(&img)
        })
        .collect();
    let say = |s: String| super::log(&format!("vision test: {s}"));
    say(format!("{} pictures made", pics.len()));
    let read_all = move |when: &str, pics: &[Vec<u8>]| {
        for (i, p) in pics.iter().enumerate() {
            let t = std::time::Instant::now();
            let got = read_quietly(p);
            let ms = t.elapsed().as_millis();
            let (n, fp) = got.as_deref().map(|w| {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                w.hash(&mut h);
                (w.split_whitespace().count(), h.finish() & 0xffff_ffff)
            }).unwrap_or((0, 0));
            super::log(&format!("vision test: {when} picture {i}: {ms} ms, {n} words, fingerprint {fp:08x}; reader process there {}", helper_running()));
        }
    };
    let pics2 = pics.clone();
    super::later(1.0, move || read_all("first", &pics));
    super::later(60.0, move || read_all("after 60 s", &pics2[..1]));
    super::later(90.0, super::quit);
}

/// The words of a line (split at white space), with where each begins (in bytes).
fn split_words(line: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in line.char_indices() {
        match (c.is_whitespace(), start) {
            (true, Some(b)) => {
                out.push((b, &line[b..i]));
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    if let Some(b) = start {
        out.push((b, &line[b..]));
    }
    out
}

/// The picture as a Core Graphics image (the caller releases it).
unsafe fn cg_image(img: &Image) -> Option<Ref> {
    let (w, h) = (img.w as usize, img.h as usize);
    let mut px = img.px.clone();
    // (opaque, whatever the capture left in the fourth byte)
    for p in px.chunks_exact_mut(4) {
        p[3] = 255;
    }
    let ctx = CGBitmapContextCreate(px.as_mut_ptr() as *mut std::ffi::c_void, w, h, 8, w * 4, srgb(), BGRX);
    if ctx.is_null() {
        return None;
    }
    let cg = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    (!cg.is_null()).then_some(cg)
}

/// For the tests: `skyshot --selftest-ocr out.txt` reads the PNG named by `SKYSHOT_OCR_IN` and
/// writes what was found (or "(nothing)" / "(unavailable)"). With `SKYSHOT_OCR_QUIET=1` it is
/// read as the history's search reads it (`read_quietly`, on a thread of its own).
pub fn selftest(out: &str) {
    if std::env::var_os("SKYSHOT_OCR_QUIET").is_some() {
        let Some(png) = std::env::var("SKYSHOT_OCR_IN").ok().and_then(|p| std::fs::read(p).ok()) else { return };
        let t0 = std::time::Instant::now();
        let text = match read_quietly(&png) {
            Some(t) if t.is_empty() => "(nothing)".into(),
            Some(t) => t,
            None => "(unavailable)".into(),
        };
        let _ = std::fs::write(out, format!("{text}\n-- {:.0} ms, quietly\n", t0.elapsed().as_secs_f64() * 1000.0));
        return;
    }
    let Some(img) = std::env::var("SKYSHOT_OCR_IN").ok().and_then(|p| std::fs::read(p).ok()).and_then(|d| crate::output::decode_png(&d)) else { return };
    let t0 = std::time::Instant::now();
    let text = match read(img) {
        Read::Words(w) => Words::arrange(w).all(),
        Read::Nothing => "(nothing)".into(),
        Read::Unavailable => "(unavailable)".into(),
    };
    let _ = std::fs::write(out, format!("{text}\n-- {:.0} ms\n", t0.elapsed().as_secs_f64() * 1000.0));
}
