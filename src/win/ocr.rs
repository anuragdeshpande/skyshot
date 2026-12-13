//! Reading the text in a picture, with the text recognition that comes with Windows
//! (Windows.Media.Ocr). Nothing leaves the computer. It reads in the languages Windows has
//! recognition for: a language of the user's profile other than English first (its reader
//! knows the English letters too, and its own besides), then any other reader of Latin script
//! that was installed, then the profile's own choice.
//!
//! With "Sharper text recognition" on (Settings > Capture), the Snipping Tool's engine reads
//! instead when it is on this PC (oneocr.rs); Windows' own when it is not, or fails.

use crate::output::Image;
use crate::ui::words::Word;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::System::UserProfile::GlobalizationPreferences;

pub enum Read {
    /// The words found, each with where it stands in the picture (ui/words.rs puts them into
    /// lines).
    Words(Vec<Word>),
    /// The picture has no text that could be read.
    Nothing,
    /// Windows has no text recognition for any of the user's languages, or it failed.
    Unavailable,
}

/// A border put around the picture before it is read, in its own pixels.
const PAD: usize = 12;

/// (any thread; waits for the result) Reads the text in the picture.
pub fn read(img: Image) -> Read {
    // (a test keeps the picture that was read)
    if let Some(f) = crate::test_env("SKYSHOT_OCR_DUMP") {
        if let Some(d) = crate::output::encode_png(&img) {
            let _ = std::fs::write(f, d);
        }
    }
    let sharper = crate::config::get().sharper_ocr;
    super::oneocr::want(sharper);
    if sharper {
        if let Some(r) = read_sharper(&img, ENLARGED, false) {
            return r;
        }
    }
    // On a thread of its own: the recognition is waited for, and the thread of the windows
    // must not wait on Windows' own machinery.
    std::thread::spawn(move || recognise(&img, ENLARGED).unwrap_or(Read::Unavailable)).join().unwrap_or(Read::Unavailable)
}

/// The most pixels a picture is enlarged to before it is read, when the user asked for its
/// text ("Copy text").
const ENLARGED: usize = 40_000_000;
/// The same for a picture of the clipboard history read in the background: less, so that what
/// is given to the reader is never more than 64 MB (a screenshot of up to 2560 x 1440 is still
/// enlarged; a larger one is read as it is).
#[cfg_attr(test, allow(dead_code))]
const ENLARGED_QUIETLY: usize = 16_000_000;

/// (any thread; waits for the result) The words on a picture of the clipboard history (its
/// PNG), in reading order with a space between them, for the search of the history's window:
/// empty when it holds none, None when it could not be read. The same recognition as `read`,
/// on a thread that Windows lets run only while nothing else wants the processor or the disk.
/// What was read is told to nobody but the caller: not to a log, not to a file.
#[cfg_attr(test, allow(dead_code))]
pub fn read_quietly(png: &[u8]) -> Option<String> {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
    std::thread::scope(|s| {
        s.spawn(|| {
            // SAFETY: the calling thread's own handle, and a priority Windows knows.
            unsafe {
                SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
            }
            let img = crate::output::decode_png(png).filter(|i| i.w > 0 && i.h > 0)?;
            let sharper = if super::oneocr::wanted() { read_sharper(&img, ENLARGED_QUIETLY, true) } else { None };
            match sharper.map_or_else(|| recognise(&img, ENLARGED_QUIETLY).ok(), Some)? {
                Read::Words(words) => Some(words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")),
                Read::Nothing => Some(String::new()),
                Read::Unavailable => None,
            }
        })
        .join()
        .ok()
        .flatten()
    })
}

/// How many times larger a picture is given to the sharper engine (it reads screen text well
/// at its own size).
const SHARPER_TIMES: usize = 1;

/// Reads the picture with the Snipping Tool's engine (oneocr.rs): None when it is not there,
/// fails or takes too long, and Windows' own is to read.
pub fn read_sharper(img: &Image, most: usize, quiet: bool) -> Option<Read> {
    let (given, k, pad) = fit(img, super::oneocr::MAX_SIDE, most, super::oneocr::MIN_SIDE, SHARPER_TIMES);
    let words = super::oneocr::words_of(&super::oneocr::read(given, quiet)?, k, pad as f32);
    Some(if words.is_empty() { Read::Nothing } else { Read::Words(words) })
}

/// The reader to use (see the top of this file).
fn engine() -> windows::core::Result<OcrEngine> {
    let english = |l: &Language| l.LanguageTag().map(|t| t.to_string().to_lowercase().starts_with("en")).unwrap_or(true);
    if let Ok(tags) = GlobalizationPreferences::Languages() {
        for tag in tags {
            let Ok(l) = Language::CreateLanguage(&tag) else { continue };
            if !english(&l) && OcrEngine::IsLanguageSupported(&l).unwrap_or(false) {
                if let Ok(e) = OcrEngine::TryCreateFromLanguage(&l) {
                    return Ok(e);
                }
            }
        }
    }
    if let Ok(have) = OcrEngine::AvailableRecognizerLanguages() {
        for l in have {
            if !english(&l) && l.Script().map(|s| s == "Latn").unwrap_or(false) {
                if let Ok(e) = OcrEngine::TryCreateFromLanguage(&l) {
                    return Ok(e);
                }
            }
        }
    }
    OcrEngine::TryCreateFromUserProfileLanguages()
}

/// Reads the picture; enlarged first while that makes no more than `most` pixels of it.
fn recognise(img: &Image, most: usize) -> windows::core::Result<Read> {
    let engine = engine()?;
    if crate::test_env("SKYSHOT_OCR_LANGS").is_some() {
        let have: Vec<String> = OcrEngine::AvailableRecognizerLanguages()?.into_iter().filter_map(|l| l.LanguageTag().ok()).map(|t| t.to_string()).collect();
        let used = engine.RecognizerLanguage().and_then(|l| l.LanguageTag()).map(|t| t.to_string()).unwrap_or_default();
        let text = format!("used {}; available {}", used, have.join(", "));
        return Ok(Read::Words(vec![Word { x: 0.0, y: 0.0, w: 1.0, h: 1.0, text }]));
    }
    let max = OcrEngine::MaxImageDimension()?.max(1) as usize;
    let times = crate::test_env("SKYSHOT_OCR_TIMES").and_then(|v| v.parse::<usize>().ok()).unwrap_or(2).clamp(1, 4);
    let (given, k, _) = fit(img, max, most, 0, times);
    let writer = DataWriter::new()?;
    writer.WriteBytes(&given.px)?;
    let buffer = writer.DetachBuffer()?;
    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(&buffer, BitmapPixelFormat::Bgra8, given.w as i32, given.h as i32, BitmapAlphaMode::Ignore)?;
    let result = engine.RecognizeAsync(&bitmap)?.get()?;
    let mut words = Vec::new();
    for line in result.Lines()? {
        for word in line.Words()? {
            let r = word.BoundingRect()?;
            let text = word.Text()?.to_string();
            if !text.trim().is_empty() {
                // (back to the picture's own pixels)
                words.push(Word { x: r.X / k - PAD as f32, y: r.Y / k - PAD as f32, w: r.Width / k, h: r.Height / k, text });
            }
        }
    }
    Ok(if words.is_empty() { Read::Nothing } else { Read::Words(words) })
}

/// The picture as a reader is given it: with a border, enlarged `times` while no side is more
/// than `max` and the whole no more than `most` pixels, else made smaller where a side is more
/// than `max`. Also how many pixels of it there are to one of the picture (`k`), and how wide
/// the border is: `PAD`, or more where a side would be less than `least`.
fn fit(img: &Image, max: usize, most: usize, least: usize, times: usize) -> (Image, f32, usize) {
    // Letters that touch the edge of the picture are misread: the picture gets a border, each
    // side continued outwards.
    let n = PAD.max(least.saturating_sub(img.w.min(img.h) as usize).div_ceil(2));
    let padded = pad(img, n);
    // Small print reads far better enlarged (text on a screen is small for a reader made for
    // scans); a picture too large for the reader is made smaller instead.
    let (pw, ph) = (padded.w as usize, padded.h as usize);
    if times > 1 && pw.max(ph) * times <= max && pw * ph * times * times <= most {
        (enlarge(&padded, times), times as f32, n)
    } else if pw.max(ph) > max {
        let small = crate::output::shrink(&padded, max as u32, max as u32);
        let k = small.w as f32 / padded.w as f32;
        (small, k, n)
    } else {
        (padded, 1.0, n)
    }
}

/// The picture with `n` more pixels on every side, each the nearest pixel of the picture.
fn pad(img: &Image, n: usize) -> Image {
    let (w, h) = (img.w as usize, img.h as usize);
    let (nw, nh) = (w + 2 * n, h + 2 * n);
    let mut px = vec![255u8; nw * nh * 4];
    for y in 0..nh {
        let sy = y.saturating_sub(n).min(h - 1);
        for x in 0..nw {
            let sx = x.saturating_sub(n).min(w - 1);
            let (o, i) = ((y * nw + x) * 4, (sy * w + sx) * 4);
            px[o..o + 3].copy_from_slice(&img.px[i..i + 3]);
        }
    }
    Image { w: nw as u32, h: nh as u32, px }
}

/// The picture at `k` times its size, smoothly (each new pixel between its neighbours).
fn enlarge(img: &Image, k: usize) -> Image {
    let (w, h) = (img.w as usize, img.h as usize);
    let (nw, nh) = (w * k, h * k);
    let mut px = vec![255u8; nw * nh * 4];
    for y in 0..nh {
        // (the centre of the new pixel, in the old picture)
        let fy = ((y as f32 + 0.5) / k as f32 - 0.5).max(0.0);
        let (y0, ty) = (fy as usize, fy.fract());
        let y1 = (y0 + 1).min(h - 1);
        for x in 0..nw {
            let fx = ((x as f32 + 0.5) / k as f32 - 0.5).max(0.0);
            let (x0, tx) = (fx as usize, fx.fract());
            let x1 = (x0 + 1).min(w - 1);
            let o = (y * nw + x) * 4;
            for c in 0..3 {
                let p = |xx: usize, yy: usize| img.px[(yy * w + xx) * 4 + c] as f32;
                let top = p(x0, y0) + (p(x1, y0) - p(x0, y0)) * tx;
                let bot = p(x0, y1) + (p(x1, y1) - p(x0, y1)) * tx;
                px[o + c] = (top + (bot - top) * ty).round() as u8;
            }
        }
    }
    Image { w: nw as u32, h: nh as u32, px }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up picture of `w` x `h`: black lines of text on white, drawn by Skyshot's own text
    /// (never the screen), and the words on it.
    fn page(w: u32, h: u32, px: f32) -> (Image, Vec<String>) {
        let mut img = Image { w, h, px: vec![255; (w * h * 4) as usize] };
        let lines = ["The quick brown fox jumps over the lazy dog", "Sharper text recognition reads 1234 words", "Copy text from a screenshot with Skyshot"];
        let mut said = Vec::new();
        let (mut y, step) = (20, (px * 1.8) as i32);
        while y + step < h as i32 - 20 {
            let line = lines[said.len() / 8 % lines.len()];
            crate::text::draw_px(&mut img.px, w as i32, h as i32, 24, y, line, px, 0x101010);
            said.extend(line.split(' ').map(String::from));
            y += step;
        }
        (img, said)
    }

    /// The share of the words drawn that were read back.
    fn share(read: &Read, said: &[String]) -> f32 {
        let Read::Words(words) = read else { return 0.0 };
        let mut left: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        let hits = said.iter().filter(|s| left.iter().position(|w| w == s).map(|i| left.swap_remove(i)).is_some()).count();
        hits as f32 / said.len() as f32
    }

    /// With the Snipping Tool's engine on this PC (else nothing to see), it reads a made-up
    /// picture of text: the words come back where they were drawn, in the picture's pixels,
    /// in reading order; a blank picture is "nothing". Also how long both engines take for a
    /// 1920 x 1080 picture full of text (`cargo test --release -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn the_sharper_engine_reads_a_made_up_picture() {
        let (small, said) = page(640, 120, 18.0);
        let t = std::time::Instant::now();
        let Some(read) = read_sharper(&small, ENLARGED, false) else {
            // (also where its files are in a package that Windows will not load them from:
            // `SKYSHOT_TESTS=1 SKYSHOT_ONEOCR_DIR=folder` with the three files tries them)
            eprintln!("the Snipping Tool's engine cannot be used on this PC: nothing to test");
            return;
        };
        let first = t.elapsed();
        assert!(share(&read, &said) > 0.95, "{:.2} of {said:?}", share(&read, &said));
        let Read::Words(words) = &read else { unreachable!() };
        // (the first word stands where it was drawn: at x 24, in the first line)
        let w0 = words.iter().find(|w| w.text == "The").expect("The");
        assert!((w0.x - 24.0).abs() < 6.0 && w0.y > 10.0 && w0.y < 40.0 && w0.h > 8.0 && w0.h < 30.0, "{w0:?}");
        assert_eq!(crate::ui::words::Words::arrange(words.clone()).all().lines().next(), Some("The quick brown fox jumps over the lazy dog"));
        let blank = Image { w: 300, h: 80, px: vec![255; 300 * 80 * 4] };
        assert!(matches!(read_sharper(&blank, ENLARGED, false), Some(Read::Nothing)));
        // (a tiny picture gets a wider border, and is read all the same)
        let (tiny, _) = page(200, 30, 14.0);
        assert!(read_sharper(&tiny, ENLARGED, false).is_some());

        let (full, said) = page(1920, 1080, 16.0);
        let t = std::time::Instant::now();
        let sharp = read_sharper(&full, ENLARGED, false).expect("the engine reads");
        let sharp_ms = t.elapsed().as_secs_f32() * 1000.0;
        let t = std::time::Instant::now();
        let own = recognise(&full, ENLARGED).unwrap_or(Read::Unavailable);
        let own_ms = t.elapsed().as_secs_f32() * 1000.0;
        let t = std::time::Instant::now();
        let quiet = recognise(&full, ENLARGED_QUIETLY).unwrap_or(Read::Unavailable);
        let quiet_ms = t.elapsed().as_secs_f32() * 1000.0;
        let t = std::time::Instant::now();
        let quiet_sharp = read_sharper(&full, ENLARGED_QUIETLY, true).expect("the engine reads");
        let quiet_sharp_ms = t.elapsed().as_secs_f32() * 1000.0;
        eprintln!("sharper: load and a small picture {:.0} ms; 1920 x 1080 {sharp_ms:.0} ms ({:.3} of the words), quietly {quiet_sharp_ms:.0} ms ({:.3})", first.as_secs_f32() * 1000.0, share(&sharp, &said), share(&quiet_sharp, &said));
        eprintln!("Windows' own: 1920 x 1080 {own_ms:.0} ms ({:.3} of the words), quietly {quiet_ms:.0} ms ({:.3})", share(&own, &said), share(&quiet, &said));
        assert!(share(&sharp, &said) > 0.95);
    }
}
