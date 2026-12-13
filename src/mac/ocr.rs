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
#[cfg_attr(test, allow(dead_code))]
pub fn read_quietly(png: &[u8]) -> Option<String> {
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
