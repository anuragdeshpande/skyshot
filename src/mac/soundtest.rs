//! `SKYSHOT_SOUND_SYNC_TEST=1`, for the live tests: whether the sound of a recording stays
//! with its picture, as on Windows (`sound_stays_with_the_picture`). A window of the test's
//! own, black, is recorded with "Computer sound in recordings" on (and Skyshot's own sound let
//! into the recording: `SKYSHOT_REC_OWN`); it flashes white with a short beep at once, three
//! times, then once more after a pause. The film is read back: the moments the picture turns
//! white and the moments the beeps begin, side by side, in the log ("sound test: ...").

use super::later;
use super::surface::{Kind, Surface, LEVEL_FLOAT};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSString;
use std::cell::RefCell;

thread_local! {
    static WIN: RefCell<Option<Surface>> = const { RefCell::new(None) };
    static BEEP: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// A beep: 1 kHz, 80 ms, as a WAV file (`SKYSHOT_SOUND_SYNC_TEST=tone`: a steady 440 Hz tone
/// of 3 s instead, whose film must have no click in it).
fn beep_wav() -> Vec<u8> {
    let rate = 48_000u32;
    let (ms, hz) = if tone() { (3000, 440.0) } else { (80, 1000.0) };
    let n = rate as usize * ms / 1000;
    let mut data = Vec::with_capacity(n * 2);
    for i in 0..n {
        let v = ((i as f32 / rate as f32) * hz * std::f32::consts::TAU).sin() * 0.8;
        data.extend_from_slice(&((v * 32767.0) as i16).to_le_bytes());
    }
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(data.len() as u32).to_le_bytes());
    w.extend_from_slice(&data);
    w
}

fn paint(white: bool) {
    WIN.with(|w| {
        if let Some(s) = w.borrow_mut().as_mut() {
            let v = if white { 255 } else { 0 };
            for p in s.buf.chunks_exact_mut(4) {
                p.copy_from_slice(&[v, v, v, 255]);
            }
            s.invalidate(None);
        }
    });
}

/// White and a beep at once; black again 200 ms later.
fn flash() {
    paint(true);
    BEEP.with(|b| {
        if let Some(s) = b.borrow().as_ref() {
            unsafe {
                let _: bool = msg_send![&**s, stop];
                let _: bool = msg_send![&**s, play];
            }
        }
    });
    later(0.2, || paint(false));
}

/// Draws the test's window (it is a test page: wholetest.rs `event`).
pub fn draw(dirty: objc2_foundation::NSRect) {
    WIN.with(|w| {
        if let Ok(g) = w.try_borrow() {
            if let Some(s) = g.as_ref() {
                s.blit(dirty);
            }
        }
    });
}

fn tone() -> bool {
    super::test_env("SKYSHOT_SOUND_SYNC_TEST").as_deref() == Some("tone")
}

pub fn run() {
    let Some(s) = super::capture::screens().first().cloned() else { return super::log("sound test: no screen") };
    let (w, h) = (240.0, 160.0);
    let (x, y) = (s.x + s.w / 2.0 - w / 2.0, s.y + s.h / 2.0 - h / 2.0);
    let Some(win) = Surface::new(Kind::TestPage, x, y, w, h, s.scale, LEVEL_FLOAT, false, true) else { return super::log("sound test: no window") };
    win.show(false);
    WIN.with(|c| *c.borrow_mut() = Some(win));
    paint(false);
    unsafe {
        let wav = beep_wav();
        let data: Retained<AnyObject> = msg_send![class!(NSData), dataWithBytes: wav.as_ptr() as *const std::ffi::c_void, length: wav.len()];
        let fresh: objc2::rc::Allocated<AnyObject> = msg_send![class!(NSSound), alloc];
        let sound: Option<Retained<AnyObject>> = msg_send![fresh, initWithData: &*data];
        if let Some(sound) = &sound {
            // (quiet for whoever sits there; the recording hears it as it is played)
            let _: () = msg_send![&**sound, setVolume: 0.35f32];
        }
        BEEP.with(|b| *b.borrow_mut() = sound);
    }
    crate::config::update(|c| {
        c.rec_sound = true;
        c.rec_mic = false;
    });
    let scale = s.scale;
    later(0.6, move || {
        super::rec::start(x + 20.0, y + 20.0, w - 40.0, h - 40.0, scale, false);
        super::log(&format!("sound test: recording {}", super::rec::active()));
    });
    for t in if tone() { vec![1.5] } else { vec![1.8, 2.8, 3.8] } {
        later(t, flash);
    }
    later(1.9, move || {
        let px = super::capture::capture_points(x + w / 2.0 - 2.0, y + h / 2.0 - 2.0, 4.0, 4.0).map(|(_, _, p)| p[..4].to_vec());
        if let (Some(d), Some((pw, ph, p))) = (super::test_env("SKYSHOT_OUT_DIR"), super::capture::capture_points(x - 100.0, y - 100.0, w + 200.0, h + 200.0)) {
            let img = crate::output::Image { w: pw as u32, h: ph as u32, px: p };
            let _ = std::fs::write(std::path::Path::new(&d).join("../flash.png"), crate::output::encode_png(&img).unwrap_or_default());
        }
        let frame: Option<objc2_foundation::NSRect> = WIN.with(|c| c.borrow().as_ref().map(|s| unsafe { msg_send![&*s.win, frame] }));
        let alpha: f64 = WIN.with(|c| c.borrow().as_ref().map(|s| unsafe { msg_send![&*s.win, alphaValue] }).unwrap_or(-1.0));
        super::log(&format!("sound test: the window's frame {:?}, alpha {alpha}; asked at {x},{y} {w}x{h}", frame.map(|f| (f.origin.x, f.origin.y, f.size.width, f.size.height))));
        let shown: bool = WIN.with(|c| c.borrow().as_ref().map(|s| unsafe { msg_send![&*s.win, isVisible] }).unwrap_or(false));
        super::log(&format!("sound test: during the first flash the screen there is {px:?}; the window shown {shown}"));
    });
    // (`mute`: the computer's sound muted from its button just before the third beep, and
    // back before the fourth: that one beep is not in the film; the control's width and the
    // bars' level are in the log)
    if super::test_env("SKYSHOT_SOUND_SYNC_TEST").as_deref() == Some("mute") {
        later(3.6, || {
            super::rec::test_click_sound(0);
            super::log(&format!("sound test: muted: {}; the control {:?}", crate::ui::recpill::SOUNDS.is_muted(0), super::rec::test_pill()));
        });
        later(4.2, || {
            super::rec::test_click_sound(0);
            super::log(&format!("sound test: muted again: {}", crate::ui::recpill::SOUNDS.is_muted(0)));
        });
        later(2.0, || super::log(&format!("sound test: during the first beep the level {:.2}; the control {:?}", crate::ui::recpill::SOUNDS.level(0), super::rec::test_pill())));
    }
    later(4.4, super::rec::toggle_pause);
    later(5.6, super::rec::toggle_pause);
    if !tone() {
        later(6.2, flash);
    }
    later(7.2, super::rec::stop);
    later(10.0, || {
        let file = super::thumb::test_card().and_then(|(_, f)| f);
        super::log(&format!("sound test: the film {file:?}"));
        if let Some(f) = file {
            read_back(&f);
        }
        WIN.with(|w| {
            if let Some(s) = w.borrow_mut().take() {
                s.close();
            }
        });
        super::quit();
    });
}

/// A reader of one track of the film, with what it gives as `settings`.
unsafe fn reader(asset: &AnyObject, media: &str, settings: &AnyObject) -> Option<(Retained<AnyObject>, Retained<AnyObject>)> {
    let tracks: Retained<objc2_foundation::NSArray<AnyObject>> = msg_send![asset, tracksWithMediaType: &*NSString::from_str(media)];
    let track = tracks.firstObject()?;
    let r: Option<Retained<AnyObject>> = msg_send![class!(AVAssetReader), assetReaderWithAsset: asset, error: std::ptr::null_mut::<*mut AnyObject>()];
    let r = r?;
    let out: Retained<AnyObject> = msg_send![class!(AVAssetReaderTrackOutput), assetReaderTrackOutputWithTrack: &*track, outputSettings: settings];
    let _: () = msg_send![&*r, addOutput: &*out];
    let ok: bool = msg_send![&*r, startReading];
    ok.then_some((r, out))
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMSampleBufferGetImageBuffer(b: *mut super::ffi::CMSampleBuffer) -> *mut super::ffi::CVBuffer;
}
#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferLockBaseAddress(b: *mut super::ffi::CVBuffer, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(b: *mut super::ffi::CVBuffer, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddress(b: *mut super::ffi::CVBuffer) -> *const u8;
    fn CVPixelBufferGetBytesPerRow(b: *mut super::ffi::CVBuffer) -> usize;
    fn CVPixelBufferGetWidth(b: *mut super::ffi::CVBuffer) -> usize;
    fn CVPixelBufferGetHeight(b: *mut super::ffi::CVBuffer) -> usize;
}

fn read_back(path: &std::path::Path) {
    unsafe {
        let url: Retained<AnyObject> = msg_send![class!(NSURL), fileURLWithPath: &*NSString::from_str(&path.to_string_lossy())];
        let asset: Retained<AnyObject> = msg_send![class!(AVURLAsset), URLAssetWithURL: &*url, options: std::ptr::null::<AnyObject>()];
        let num = |v: i64| -> Retained<AnyObject> { msg_send![class!(NSNumber), numberWithLongLong: v] };
        let yes: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithBool: true];
        let no: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithBool: false];
        // The picture: when it turns white (the middle pixel).
        let vs: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), dictionary];
        let _: () = msg_send![&*vs, setObject: &*num(u32::from_be_bytes(*b"BGRA") as i64), forKey: &*NSString::from_str("PixelFormatType")];
        let mut flashes = Vec::new();
        let mut frames = 0;
        if let Some((_r, out)) = reader(&asset, "vide", &vs) {
            let mut white = false;
            loop {
                let sb: *mut super::ffi::CMSampleBuffer = msg_send![&*out, copyNextSampleBuffer];
                if sb.is_null() {
                    break;
                }
                let t = super::audio::heard_at(sb).unwrap_or(0.0);
                let pb = CMSampleBufferGetImageBuffer(sb);
                if !pb.is_null() && CVPixelBufferLockBaseAddress(pb, 1) == 0 {
                    let (w, h, row) = (CVPixelBufferGetWidth(pb), CVPixelBufferGetHeight(pb), CVPixelBufferGetBytesPerRow(pb));
                    let base = CVPixelBufferGetBaseAddress(pb);
                    if !base.is_null() && w > 0 && h > 0 {
                        let v = *base.add((h / 2) * row + (w / 2) * 4);
                        frames += 1;
                        if v > 128 && !white {
                            flashes.push(t);
                        }
                        white = v > 128;
                    }
                    CVPixelBufferUnlockBaseAddress(pb, 1);
                }
                super::ffi::CFRelease(sb as super::ffi::Ref);
            }
        }
        // The sound: when each beep begins (after a quiet moment).
        let aset: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), dictionary];
        let _: () = msg_send![&*aset, setObject: &*num(u32::from_be_bytes(*b"lpcm") as i64), forKey: &*NSString::from_str("AVFormatIDKey")];
        let _: () = msg_send![&*aset, setObject: &*num(32), forKey: &*NSString::from_str("AVLinearPCMBitDepthKey")];
        let _: () = msg_send![&*aset, setObject: &*yes, forKey: &*NSString::from_str("AVLinearPCMIsFloatKey")];
        let _: () = msg_send![&*aset, setObject: &*no, forKey: &*NSString::from_str("AVLinearPCMIsNonInterleaved")];
        let _: () = msg_send![&*aset, setObject: &*no, forKey: &*NSString::from_str("AVLinearPCMIsBigEndianKey")];
        let mut beeps = Vec::new();
        let (mut samples, mut quiet, mut loudest) = (0usize, 1_000_000usize, 0f32);
        let (mut prev, mut clicks, mut biggest): (Option<f32>, Vec<f64>, f32) = (None, Vec::new(), 0.0);
        let mut env: Vec<f32> = Vec::new();
        let mut steps: Vec<(f64, f32)> = Vec::new();
        let has_sound = match reader(&asset, "soun", &aset) {
            Some((_r, out)) => {
                loop {
                    let sb: *mut super::ffi::CMSampleBuffer = msg_send![&*out, copyNextSampleBuffer];
                    if sb.is_null() {
                        break;
                    }
                    let t0 = super::audio::heard_at(sb).unwrap_or(0.0);
                    if samples == 0 && loudest == 0.0 && beeps.is_empty() && super::test_env("SKYSHOT_SOUND_DESCRIBE").is_some() {
                        super::log(&format!("sound test: the first sound buffer: {}", super::audio::describe(sb)));
                    }
                    if let Some(s) = super::audio::samples_of(sb) {
                        for (i, f) in s.chunks_exact(2).enumerate() {
                            let v = f[0].abs().max(f[1].abs());
                            // (a jump between two samples far beyond what a 440 Hz tone makes:
                            // a click, where packets met badly)
                            if let Some(p) = prev {
                                let d: f32 = (f[0] - p).abs();
                                if d > 0.15 && v > 0.01 {
                                    clicks.push(t0 + i as f64 / super::audio::RATE as f64);
                                }
                                if v > 0.01 && d > biggest {
                                    steps.push((t0 + i as f64 / super::audio::RATE as f64, d));
                                }
                                biggest = biggest.max(if v > 0.01 { d } else { 0.0 });
                            }
                            prev = Some(f[0]);
                            let k = ((t0 + i as f64 / super::audio::RATE as f64) * 10.0) as usize;
                            if env.len() <= k {
                                env.resize(k + 1, 0.0);
                            }
                            env[k] = env[k].max(v);
                            loudest = loudest.max(v);
                            if v > 0.05 {
                                if quiet > 2400 {
                                    beeps.push(t0 + i as f64 / super::audio::RATE as f64);
                                }
                                quiet = 0;
                            } else {
                                quiet += 1;
                            }
                        }
                        samples += s.len() / 2;
                    }
                    super::ffi::CFRelease(sb as super::ffi::Ref);
                }
                true
            }
            None => false,
        };
        let ms = |v: &[f64]| v.iter().map(|t| (t * 1000.0).round() as i64).collect::<Vec<_>>();
        super::log(&format!("sound test: {frames} frames, the picture turns white at {:?} ms", ms(&flashes)));
        super::log(&format!("sound test: a sound track {has_sound}, {:.2} s of it, loudest {loudest:.2}; beeps begin at {:?} ms", samples as f64 / super::audio::RATE as f64, ms(&beeps)));
        super::log(&format!("sound test: the biggest step between two samples where there is sound {biggest:.3}; clicks at {:?} ms", ms(&clicks)));
        super::log(&format!("sound test: loudest in each tenth of a second {:?}", env.iter().map(|v| (v * 100.0).round() as i32).collect::<Vec<_>>()));
        super::log(&format!("sound test: where the step grew {:?}", steps.iter().rev().take(4).map(|(t, d)| ((t * 1000.0).round() as i64, (d * 1000.0).round() as i32)).collect::<Vec<_>>()));
        let gaps: Vec<i64> = flashes.iter().zip(&beeps).map(|(f, b)| ((b - f) * 1000.0).round() as i64).collect();
        super::log(&format!("sound test: each beep after its flash by {gaps:?} ms"));
    }
}
