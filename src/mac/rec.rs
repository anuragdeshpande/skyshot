//! Screen recording on a Mac: the selected area to an H.264 MP4 or an animated GIF, with a
//! frame around the area and a small stop control while it runs. ScreenCaptureKit delivers the
//! frames (leaving Skyshot's own windows out of them), AVFoundation writes the film.

use super::audio;
use super::capture::{self, Screen};
use super::ffi::*;
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT};
use crate::output;
use crate::ui::overlay::count::{self, Handoff};
use crate::ui::recpill::{self, button_at_xy, Button, PH, PM, SOUNDS};
use block2::RcBlock;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, AnyProtocol};
use objc2::{class, define_class, msg_send, AnyThread, ClassType, DefinedClass};
use objc2_foundation::{NSArray, NSObject, NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const FPS: i32 = 30;

/// How long the control takes to flow out of the countdown, and the frame to draw itself (s);
/// with less motion both only fade in, in `INTRO_FADE`. As on Windows (win/rec.rs).
const INTRO: f32 = 0.42;
const INTRO_FRAME: f32 = 0.25;
const INTRO_FADE: f32 = 0.16;
/// How long the control takes to leave once the file is written, as the card comes in (s).
const LEAVE: f32 = 0.16;

/// The way from a countdown into a recording: since when, the countdown's shape and its middle
/// (points on the screen), and how far round the area's edge the frame begins (the point
/// nearest the countdown).
struct Intro {
    t0: Instant,
    from: Handoff,
    at: (f64, f64),
    start: f32,
}

/// The control on its way out once the file is written: it shrinks a little into its own
/// middle and fades (with less motion it only fades).
struct Leaving {
    pill: Surface,
    scale: f32,
    t0: Instant,
    /// Begun by a countdown: the overlay comes back over its area once the control is gone.
    back: Option<super::overlay::Again>,
}

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {
    static AVVideoCodecKey: &'static NSString;
    static AVVideoWidthKey: &'static NSString;
    static AVVideoHeightKey: &'static NSString;
    static AVVideoCompressionPropertiesKey: &'static NSString;
    static AVVideoAverageBitRateKey: &'static NSString;
    static AVVideoMaxKeyFrameIntervalKey: &'static NSString;
    static AVVideoMaxKeyFrameIntervalDurationKey: &'static NSString;
}

#[link(name = "CoreMedia", kind = "framework")]
extern "C" {
    fn CMSampleBufferGetImageBuffer(buf: *mut CMSampleBuffer) -> *mut CVBuffer;
}

#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    fn CVPixelBufferLockBaseAddress(b: *mut CVBuffer, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(b: *mut CVBuffer, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddress(b: *mut CVBuffer) -> *const u8;
    fn CVPixelBufferGetBytesPerRow(b: *mut CVBuffer) -> usize;
    fn CVPixelBufferGetWidth(b: *mut CVBuffer) -> usize;
    fn CVPixelBufferGetHeight(b: *mut CVBuffer) -> usize;
    fn CVPixelBufferGetPixelFormatType(b: *mut CVBuffer) -> u32;
}

extern "C" {
    fn dispatch_queue_create(label: *const std::ffi::c_char, attr: *const c_void) -> *mut AnyObject;
    fn dispatch_release(object: *mut AnyObject);
}

/// An Objective-C object that is handed between threads (the writer and its parts are made
/// on the main thread and used on the frames' queue, never both at once: the lock sees to it).
struct Obj(Retained<AnyObject>);
unsafe impl Send for Obj {}

/// What the frames' queue and the main thread share.
struct Shared {
    writer: Option<Obj>,
    input: Option<Obj>,
    adaptor: Option<Obj>,
    gif: Option<gif::Encoder<std::io::BufWriter<std::fs::File>>>,
    /// When the first frame came.
    t0: Option<Instant>,
    /// Time spent paused: cut out of the film.
    held: Duration,
    pause_at: Option<Instant>,
    last_gif: Option<Instant>,
    frames: u64,
    failed: bool,
    done: bool,
    /// The film's clock on the host clock (seconds), the one ScreenCaptureKit stamps frames
    /// and sound with: when the first frame was taken, the pauses so far, and the one going
    /// on (`film_at`).
    t0_host: Option<f64>,
    pauses: Vec<(f64, f64)>,
    pause_host: Option<f64>,
    /// Where the last frame was put on the film (seconds): the next goes after it.
    last_at: f64,
    /// The film's sound, when it has any: the encoder's input, and the mix not yet written.
    sound: Option<Sound>,
}

struct Sound {
    input: Obj,
    mix: audio::Mix,
    /// Where the last packet of each source ended (the computer's, the microphone's): the
    /// next is joined on to it (`audio::join`).
    next: [Option<i64>; 2],
}

impl Shared {
    /// Recorded time so far.
    fn now(&self) -> Duration {
        let Some(t0) = self.t0 else { return Duration::ZERO };
        t0.elapsed().saturating_sub(self.held + self.pause_at.map(|p| p.elapsed()).unwrap_or_default())
    }

    /// Where a moment of the host clock lies on the film (seconds), the pauses taken out; None
    /// before the first frame and during a pause.
    fn film_at(&self, host: f64) -> Option<f64> {
        let t0 = self.t0_host?;
        if host < t0 || self.pause_host.is_some_and(|p| host >= p) {
            return None;
        }
        let mut cut = 0.0;
        for &(a, b) in &self.pauses {
            if host >= a && host < b {
                return None;
            }
            if host >= b {
                cut += b - a;
            }
        }
        Some(host - t0 - cut)
    }

    /// How long the film is now (seconds on its timeline).
    fn film_now(&self) -> f64 {
        let Some(t0) = self.t0_host else { return 0.0 };
        let h = self.pause_host.unwrap_or_else(audio::host_now);
        let cut: f64 = self.pauses.iter().map(|(a, b)| b - a).sum();
        (h - t0 - cut).max(0.0)
    }

    /// One packet of sound (the computer's or the microphone's), put on the film where it was
    /// heard; what is old enough is written.
    unsafe fn sound(&mut self, buf: *mut CMSampleBuffer, source: usize) {
        if self.done || self.failed || self.sound.is_none() {
            return;
        }
        let heard = audio::heard_at(buf);
        let film = heard.and_then(|h| self.film_at(h));
        let samples = audio::samples_of(buf);
        // (`SKYSHOT_SOUND_LOG`, for the tests: each packet as it comes)
        if super::test_env("SKYSHOT_SOUND_LOG").is_some() {
            let loud = samples.as_ref().map(|s| s.iter().fold(0f32, |m, v| m.max(v.abs()))).unwrap_or(-1.0);
            super::log(&format!("sound packet {source}: heard {:?} (now {:.3}), film {film:?}, {} frames, loudest {loud:.2}; t0 {:?}, pauses {:?} {:?}", heard.map(|h| (h * 1000.0).round() / 1000.0), audio::host_now(), samples.as_ref().map(|s| s.len() / 2).unwrap_or(0), self.t0_host, self.pauses, self.pause_host));
        }
        let Some(at) = film else { return };
        let Some(samples) = samples else { return };
        let Some(snd) = self.sound.as_mut() else { return };
        let len = (samples.len() / audio::CHANNELS) as i64;
        let source = source.min(1);
        // (the control's bars hear it, muted or not; a muted sound leaves silence in the film)
        SOUNDS.heard(source, samples.iter().fold(0f32, |m, v| m.max(v.abs())));
        let pos = audio::join(&mut snd.next[source], (at * audio::RATE as f64).round() as i64, len);
        if !SOUNDS.is_muted(source) {
            snd.mix.place(pos, &samples);
        }
        let upto = snd.mix.latest - (audio::OPEN_S * audio::RATE as f64) as i64;
        self.write_sound(upto, false);
    }

    /// Writes the sound up to `upto` (samples), silence where nothing was heard. Only when the
    /// encoder has room, unless `last` (the end of the film: it waits a moment for room).
    unsafe fn write_sound(&mut self, upto: i64, last: bool) {
        let Some(snd) = self.sound.as_mut() else { return };
        if upto <= snd.mix.written() {
            return;
        }
        let mut ready: bool = msg_send![&*snd.input.0, isReadyForMoreMediaData];
        let mut waited = 0;
        while !ready && last && waited < 200 {
            std::thread::sleep(Duration::from_millis(5));
            waited += 1;
            ready = msg_send![&*snd.input.0, isReadyForMoreMediaData];
        }
        if !ready {
            return;
        }
        let Some((at, samples)) = snd.mix.take(upto) else { return };
        // (in pieces of a second at most)
        for (i, part) in samples.chunks(audio::RATE as usize * audio::CHANNELS).enumerate() {
            let Some(sb) = audio::film_buffer(at + (i * audio::RATE as usize) as i64, part) else { continue };
            let ok: bool = msg_send![&*snd.input.0, appendSampleBuffer: sb as *mut CMSampleBuffer];
            CFRelease(sb);
            if !ok {
                // (the sound is lost, not the film: it goes on without)
                self.sound = None;
                return;
            }
        }
    }

    /// One frame from the screen, taken at `host` on the host clock (when the stream says).
    unsafe fn frame(&mut self, pb: *mut CVBuffer, host: Option<f64>) {
        if self.done || self.failed || self.pause_at.is_some() {
            return;
        }
        if self.t0.is_none() {
            self.t0 = Some(Instant::now());
            self.t0_host = Some(host.unwrap_or_else(audio::host_now));
        }
        // (where it lies on the film: when it was taken, as the sound is placed)
        let at = match host.and_then(|h| self.film_at(h)) {
            Some(a) => a,
            None if host.is_some() => return,
            None => self.now().as_secs_f64(),
        };
        if at <= self.last_at {
            return;
        }
        if let (Some(input), Some(adaptor)) = (&self.input, &self.adaptor) {
            // (a frame the encoder has no room for is dropped: the next one comes in a moment)
            let ready: bool = msg_send![&*input.0, isReadyForMoreMediaData];
            if ready {
                self.last_at = at;
                let t = CMTime { value: (at * 1_000_000.0).round() as i64, timescale: 1_000_000, flags: 1, epoch: 0 };
                let ok: bool = msg_send![&*adaptor.0, appendPixelBuffer: pb, withPresentationTime: t];
                if ok {
                    self.frames += 1;
                } else {
                    self.failed = true;
                }
            }
            // (the sound follows the picture: what is old enough is written, silence where
            // nothing was heard)
            let upto = ((at - audio::OPEN_S) * audio::RATE as f64) as i64;
            self.write_sound(upto, false);
        } else if self.gif.is_some() {
            // About 12 frames a second, each with its own 256-colour palette.
            if self.last_gif.map(|l| l.elapsed() < Duration::from_millis(80)).unwrap_or(false) {
                return;
            }
            let delay = self.last_gif.map(|l| (l.elapsed().as_millis() / 10).clamp(4, 100) as u16).unwrap_or(8);
            self.last_gif = Some(Instant::now());
            // (read only: 1; a buffer that cannot be locked, or is not the BGRA the stream was
            // asked for, is skipped rather than read wrongly)
            if CVPixelBufferLockBaseAddress(pb, 1) != 0 {
                return;
            }
            let (w, h, row) = (CVPixelBufferGetWidth(pb), CVPixelBufferGetHeight(pb), CVPixelBufferGetBytesPerRow(pb));
            let base = CVPixelBufferGetBaseAddress(pb);
            let bgra = CVPixelBufferGetPixelFormatType(pb) == u32::from_be_bytes(*b"BGRA");
            if base.is_null() || !bgra || row < w * 4 || w == 0 || h == 0 || w > 65535 || h > 65535 {
                CVPixelBufferUnlockBaseAddress(pb, 1);
                return;
            }
            let mut rgba = vec![0u8; w * h * 4];
            for y in 0..h {
                let src = std::slice::from_raw_parts(base.add(y * row), w * 4);
                for (d, s) in rgba[y * w * 4..(y + 1) * w * 4].chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                    d.copy_from_slice(&[s[2], s[1], s[0], 255]);
                }
            }
            CVPixelBufferUnlockBaseAddress(pb, 1);
            let mut frame = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut rgba, 20);
            frame.delay = delay;
            match self.gif.as_mut().map(|g| g.write_frame(&frame)) {
                Some(Ok(())) => self.frames += 1,
                _ => self.failed = true,
            }
        }
    }
}

pub struct SinkIvars {
    shared: Arc<Mutex<Shared>>,
}

define_class!(
    // Receives the frames of the stream, on the stream's own queue.
    #[unsafe(super(NSObject))]
    #[name = "SkyshotFrameSink"]
    #[ivars = SinkIvars]
    struct Sink;

    impl Sink {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn output(&self, _stream: &AnyObject, buf: *mut CMSampleBuffer, kind: isize) {
            // (kind 0 is the screen, 1 what the computer plays, 2 the microphone; a buffer
            // without a picture only says "nothing changed")
            if buf.is_null() {
                return;
            }
            unsafe {
                if kind == 1 || kind == 2 {
                    if let Ok(mut s) = self.ivars().shared.lock() {
                        s.sound(buf, kind as usize - 1);
                    }
                    return;
                }
                if kind != 0 {
                    return;
                }
                let pb = CMSampleBufferGetImageBuffer(buf);
                if !pb.is_null() {
                    let host = audio::heard_at(buf);
                    if let Ok(mut s) = self.ivars().shared.lock() {
                        s.frame(pb, host);
                    }
                }
            }
        }

        // (the stream's delegate too: it stopped by itself, a display gone or a failure)
        #[unsafe(method(stream:didStopWithError:))]
        fn stopped(&self, _stream: &AnyObject, _err: *mut AnyObject) {
            if let Ok(mut s) = self.ivars().shared.lock() {
                s.failed = true;
            }
        }
    }
);

struct Rec {
    shared: Arc<Mutex<Shared>>,
    stream: Retained<AnyObject>,
    _sink: Retained<Sink>,
    path: PathBuf,
    frame: Option<Surface>,
    pill: Surface,
    started: Instant,
    scale: f32,
    hover: Option<Button>,
    /// How lit Pause and Stop are with the pointer on them (0 to 1: 90 ms in, 120 ms out), the
    /// button held down (firmer until let go), how far the Pause/Play glyphs have crossed over
    /// after a pause or a resume (`recpill::GLYPH_S`), and when the look was last eased. As on
    /// Windows (win/rec.rs `ease`).
    hot: [f32; 4],
    /// The level bars of each sound, eased: up at once, down gently (as a level meter's).
    bars: [f32; 2],
    press: crate::ui::anim::Press<Button>,
    swap: f32,
    eased: Instant,
    /// The look is still moving: frames come (`Timer::RecFrame`).
    easing: bool,
    stopping: bool,
    /// Begun by a countdown: where it came from, and the overlay comes back over that area
    /// once the recording is saved (`come_back`).
    again: Option<super::overlay::Again>,
    /// The area recorded (x, y, w, h in points): the recording's card flies in from there, as
    /// on Windows.
    area: [f64; 4],
    /// Where the control stands (points, its window's top left corner).
    pos: (f64, f64),
    /// Started at the end of a countdown: the control flows out of the countdown's shape, from
    /// its place to its own, while the red frame draws itself round the area.
    intro: Option<Intro>,
    /// Held locked while recording: the installer of another copy sees it and leaves this one
    /// running (see `recording_elsewhere`).
    _busy: Option<std::fs::File>,
}

/// The file a recording Skyshot keeps locked.
fn busy_path() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support/Skyshot/recording.lock")
}

/// The busy file, locked: by a recording before it starts, and by an installer before it asks
/// the copy in Applications to quit, so that the two never meet. Err when another process
/// holds it; Ok(None) when the file cannot be used at all (then nothing is guarded).
pub fn claim_busy() -> Result<Option<std::fs::File>, ()> {
    let p = busy_path();
    let Some(dir) = p.parent() else { return Ok(None) };
    let _ = std::fs::create_dir_all(dir);
    let Ok(f) = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(p) else { return Ok(None) };
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(std::fs::TryLockError::WouldBlock) => Err(()),
        Err(_) => Ok(None),
    }
}

/// Whether some Skyshot (another copy) is recording right now.
pub fn recording_elsewhere() -> bool {
    let Ok(f) = std::fs::OpenOptions::new().write(true).open(busy_path()) else { return false };
    matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}

thread_local! {
    static REC: RefCell<Option<Rec>> = const { RefCell::new(None) };
    static LEAVING: RefCell<Option<Leaving>> = const { RefCell::new(None) };
}

/// Less motion: macOS's Reduce motion (or the shared switch).
fn reduced() -> bool {
    crate::ui::anim::reduced() || super::settings::reduce_motion()
}

pub fn active() -> bool {
    REC.with(|r| r.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// The display of a screen and Skyshot itself, as ScreenCaptureKit knows them.
fn shareable(screen: &Screen) -> Option<(Retained<AnyObject>, Vec<Retained<AnyObject>>)> {
    let (tx, rx) = mpsc::channel::<Option<Obj>>();
    let done = RcBlock::new(move |content: *mut AnyObject, _err: *mut AnyObject| {
        let _ = tx.send(unsafe { Retained::retain(content) }.map(Obj));
    });
    unsafe {
        let _: () = msg_send![class!(SCShareableContent), getShareableContentExcludingDesktopWindows: false, onScreenWindowsOnly: true, completionHandler: &*done];
    }
    let content = rx.recv_timeout(Duration::from_secs(3)).ok()??.0;
    unsafe {
        let displays: Retained<NSArray<AnyObject>> = msg_send![&*content, displays];
        let apps: Retained<NSArray<AnyObject>> = msg_send![&*content, applications];
        let display = displays.iter().find(|d| {
            let id: u32 = msg_send![&**d, displayID];
            id == screen.id
        })?;
        let me = std::process::id() as i32;
        let own = apps
            .iter()
            .filter(|a| {
                let pid: i32 = msg_send![&**a, processID];
                pid == me
            })
            .collect();
        Some((display, own))
    }
}

/// The writer of the MP4, with its input and the adaptor frames are handed to.
unsafe fn mp4_writer(path: &std::path::Path, w: i32, h: i32, sound: bool) -> Option<(Obj, Obj, Obj, Option<Obj>)> {
    let url: Retained<AnyObject> = msg_send![class!(NSURL), fileURLWithPath: &*NSString::from_str(&path.to_string_lossy())];
    let kind = NSString::from_str("public.mpeg-4");
    let writer: Option<Retained<AnyObject>> = msg_send![class!(AVAssetWriter), assetWriterWithURL: &*url, fileType: &*kind, error: std::ptr::null_mut::<*mut AnyObject>()];
    let writer = writer?;
    let num = |v: i64| -> Retained<AnyObject> { msg_send![class!(NSNumber), numberWithLongLong: v] };
    let bitrate = ((w as f64 * h as f64 * FPS as f64 * 0.18) as i64).clamp(1_500_000, 40_000_000);
    let props: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), dictionary];
    let _: () = msg_send![&*props, setObject: &*num(bitrate), forKey: AVVideoAverageBitRateKey];
    // (a key frame at least every second: a recording can then be trimmed, without being
    // encoded again, to within a second; see mac/trim.rs)
    let _: () = msg_send![&*props, setObject: &*num(FPS as i64), forKey: AVVideoMaxKeyFrameIntervalKey];
    let one: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithDouble: 1.0f64];
    let _: () = msg_send![&*props, setObject: &*one, forKey: AVVideoMaxKeyFrameIntervalDurationKey];
    let settings: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), dictionary];
    let _: () = msg_send![&*settings, setObject: &*NSString::from_str("avc1"), forKey: AVVideoCodecKey];
    let _: () = msg_send![&*settings, setObject: &*num(w as i64), forKey: AVVideoWidthKey];
    let _: () = msg_send![&*settings, setObject: &*num(h as i64), forKey: AVVideoHeightKey];
    let _: () = msg_send![&*settings, setObject: &*props, forKey: AVVideoCompressionPropertiesKey];
    let media = NSString::from_str("vide");
    let input: Retained<AnyObject> = msg_send![class!(AVAssetWriterInput), assetWriterInputWithMediaType: &*media, outputSettings: &*settings];
    let _: () = msg_send![&*input, setExpectsMediaDataInRealTime: true];
    let adaptor: Retained<AnyObject> =
        msg_send![class!(AVAssetWriterInputPixelBufferAdaptor), assetWriterInputPixelBufferAdaptorWithAssetWriterInput: &*input, sourcePixelBufferAttributes: std::ptr::null::<AnyObject>()];
    let can: bool = msg_send![&*writer, canAddInput: &*input];
    if !can {
        return None;
    }
    let _: () = msg_send![&*writer, addInput: &*input];
    // The sound, as on Windows: AAC, 48 kHz, two channels, 192 kbit/s.
    let snd = if sound {
        let settings: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), dictionary];
        let num32 = |v: u32| -> Retained<AnyObject> { msg_send![class!(NSNumber), numberWithUnsignedInt: v] };
        let _: () = msg_send![&*settings, setObject: &*num32(u32::from_be_bytes(*b"aac ")), forKey: &*NSString::from_str("AVFormatIDKey")];
        let rate: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithDouble: audio::RATE as f64];
        let _: () = msg_send![&*settings, setObject: &*rate, forKey: &*NSString::from_str("AVSampleRateKey")];
        let _: () = msg_send![&*settings, setObject: &*num(audio::CHANNELS as i64), forKey: &*NSString::from_str("AVNumberOfChannelsKey")];
        let _: () = msg_send![&*settings, setObject: &*num(192_000), forKey: &*NSString::from_str("AVEncoderBitRateKey")];
        let media = NSString::from_str("soun");
        let a: Retained<AnyObject> = msg_send![class!(AVAssetWriterInput), assetWriterInputWithMediaType: &*media, outputSettings: &*settings];
        let _: () = msg_send![&*a, setExpectsMediaDataInRealTime: true];
        let can: bool = msg_send![&*writer, canAddInput: &*a];
        if can {
            let _: () = msg_send![&*writer, addInput: &*a];
            Some(Obj(a))
        } else {
            None
        }
    } else {
        None
    };
    let started: bool = msg_send![&*writer, startWriting];
    if !started {
        return None;
    }
    let _: () = msg_send![&*writer, startSessionAtSourceTime: CMTime::millis(0)];
    Some((Obj(writer), Obj(input), Obj(adaptor), snd))
}

/// Starts recording the rectangle (points on the screen), as an MP4 or as an animated GIF.
pub fn start(x: f64, y: f64, w: f64, h: f64, scale: f64, gif: bool) {
    start_from(x, y, w, h, scale, gif, None)
}

/// Starts recording the area (points on the screen). At the end of a countdown (`from`: its
/// shape as it stood at zero, and its middle in points) the recording starts at once all the
/// same, and what shows of it arrives from the countdown: the control flows out of the shape
/// and travels to its place, and the frame draws itself round the area. Neither is in the
/// recording. As on Windows (win/rec.rs `start_from`).
pub fn start_from(x: f64, y: f64, w: f64, h: f64, _scale: f64, gif: bool, from: Option<(Handoff, (f64, f64))>) {
    if active() {
        return;
    }
    // (a control still on its way out of the last recording goes at once)
    leave_now();
    let Some(screen) = capture::screen_at(x + w / 2.0, y + h / 2.0) else { return };
    let k = screen.scale;
    // The film has the screen's own pixels; a GIF has one pixel to the point, or it gets huge.
    let fk = if gif { 1.0 } else { k };
    let (fw, fh) = (((w * fk).round() as i32) & !1, ((h * fk).round() as i32) & !1);
    if w < 32.0 || h < 32.0 || fw < 32 || fh < 32 {
        crate::notify("Skyshot", "That area is too small to record.");
        return;
    }
    // (the lock first: an installer that holds it is about to replace this copy)
    let Ok(busy) = claim_busy() else {
        crate::notify("Skyshot is being updated", "Record again once the new version has started.");
        return;
    };
    let Some((display, own)) = shareable(&screen) else {
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Skyshot", "The recording could not be started.");
        return;
    };
    let dir = output::videos_dir();
    let path = output::reserve(&dir, "Recording", if gif { "gif" } else { "mp4" });
    // (sound only in a film; a GIF has none)
    let cfg_now = crate::config::get();
    let (with_system, with_mic) = (!gif && cfg_now.rec_sound, !gif && cfg_now.rec_mic);
    // (in case it was turned on where nothing asked: macOS asks once; until it is answered, the
    // film has the computer's sound only)
    if with_mic {
        super::audio::ask_microphone();
    }
    // (the control shows a button for each sound the film has; a GIF has none)
    let mic_ok = with_mic && unsafe { msg_send![class!(SCStreamConfiguration), instancesRespondToSelector: objc2::sel!(setCaptureMicrophone:)] };
    SOUNDS.reset([with_system, mic_ok]);
    let mut shared = Shared { writer: None, input: None, adaptor: None, gif: None, t0: None, held: Duration::ZERO, pause_at: None, last_gif: None, frames: 0, failed: false, done: false, t0_host: None, pauses: Vec::new(), pause_host: None, last_at: -1.0, sound: None };
    if gif {
        let enc = std::fs::File::create(&path).ok().and_then(|f| gif::Encoder::new(std::io::BufWriter::new(f), fw as u16, fh as u16, &[]).ok());
        let Some(mut enc) = enc else {
            crate::sound::play(crate::sound::Sound::Error);
            crate::notify("Skyshot", "The recording could not be saved.");
            return;
        };
        let _ = enc.set_repeat(gif::Repeat::Infinite);
        shared.gif = Some(enc);
    } else {
        // (AVAssetWriter makes the file itself and refuses one that is there: the empty file
        // that kept the name goes just before)
        let _ = std::fs::remove_file(&path);
        let Some((writer, input, adaptor, snd)) = (unsafe { mp4_writer(&path, fw, fh, with_system || with_mic) }) else {
            crate::sound::play(crate::sound::Sound::Error);
            crate::notify("Skyshot", "The recording could not be saved.");
            return;
        };
        shared.writer = Some(writer);
        shared.input = Some(input);
        shared.adaptor = Some(adaptor);
        shared.sound = snd.map(|input| Sound { input, mix: audio::Mix::default(), next: [None; 2] });
    }
    let shared = Arc::new(Mutex::new(shared));

    let (stream, sink) = unsafe {
        // (`SKYSHOT_REC_OWN`, for the sound test: Skyshot's own windows and sound are filmed too)
        let own_too = super::test_env("SKYSHOT_REC_OWN").is_some();
        let apps = if own_too { NSArray::new() } else { NSArray::from_retained_slice(&own) };
        let none: Retained<NSArray<AnyObject>> = NSArray::new();
        let filter: Allocated<AnyObject> = msg_send![class!(SCContentFilter), alloc];
        let filter: Retained<AnyObject> = msg_send![filter, initWithDisplay: &*display, excludingApplications: &*apps, exceptingWindows: &*none];
        let cfg: Retained<AnyObject> = msg_send![class!(SCStreamConfiguration), new];
        // (the part of the display to film, in points from the display's own corner)
        let src = NSRect::new(NSPoint::new(x - screen.x, y - screen.y), NSSize::new(fw as f64 / fk, fh as f64 / fk));
        let _: () = msg_send![&*cfg, setSourceRect: src];
        let _: () = msg_send![&*cfg, setWidth: fw as usize];
        let _: () = msg_send![&*cfg, setHeight: fh as usize];
        let _: () = msg_send![&*cfg, setMinimumFrameInterval: CMTime { value: 1, timescale: FPS, flags: 1, epoch: 0 }];
        let _: () = msg_send![&*cfg, setPixelFormat: u32::from_be_bytes(*b"BGRA")];
        let _: () = msg_send![&*cfg, setShowsCursor: true];
        let _: () = msg_send![&*cfg, setQueueDepth: 5isize];
        let _: () = msg_send![&*cfg, setColorSpaceName: kCGColorSpaceSRGB as *const CFString];
        // What the computer plays (not Skyshot's own sounds), and the default microphone.
        if with_system {
            let _: () = msg_send![&*cfg, setCapturesAudio: true];
            let _: () = msg_send![&*cfg, setSampleRate: audio::RATE as isize];
            let _: () = msg_send![&*cfg, setChannelCount: audio::CHANNELS as isize];
            let _: () = msg_send![&*cfg, setExcludesCurrentProcessAudio: !own_too];
        }
        let mic = with_mic && msg_send![&*cfg, respondsToSelector: objc2::sel!(setCaptureMicrophone:)];
        if mic {
            let _: () = msg_send![&*cfg, setCaptureMicrophone: true];
        }
        // (the class says it is a stream output and a stream delegate, for a stream that asks)
        for name in [c"SCStreamOutput", c"SCStreamDelegate"] {
            if let Some(p) = AnyProtocol::get(name) {
                objc2::ffi::class_addProtocol(Sink::class() as *const _ as *mut _, p);
            }
        }
        let sink = Sink::alloc().set_ivars(SinkIvars { shared: shared.clone() });
        let sink: Retained<Sink> = msg_send![super(sink), init];
        // (the sink also hears when the stream stops by itself: see `tick`)
        let stream: Allocated<AnyObject> = msg_send![class!(SCStream), alloc];
        let stream: Retained<AnyObject> = msg_send![stream, initWithFilter: &*filter, configuration: &*cfg, delegate: &*sink];
        let queue = dispatch_queue_create(c"skyshot.frames".as_ptr(), std::ptr::null());
        let mut added: bool = msg_send![&*stream, addStreamOutput: &*sink, type: 0isize, sampleHandlerQueue: queue, error: std::ptr::null_mut::<*mut AnyObject>()];
        // (the sound on the same queue as the frames: one lock, one clock)
        for (on, kind) in [(with_system, 1isize), (mic, 2isize)] {
            if on && added {
                added = msg_send![&*stream, addStreamOutput: &*sink, type: kind, sampleHandlerQueue: queue, error: std::ptr::null_mut::<*mut AnyObject>()];
            }
        }
        // (the stream keeps the queue as long as it needs it; this code's reference goes now)
        if !queue.is_null() {
            dispatch_release(queue);
        }
        if !added {
            crate::sound::play(crate::sound::Sound::Error);
            crate::notify("Skyshot", "The recording could not be started.");
            let _ = std::fs::remove_file(&path);
            return;
        }
        let failed = shared.clone();
        let began = RcBlock::new(move |err: *mut AnyObject| {
            if !err.is_null() {
                if let Ok(mut s) = failed.lock() {
                    s.failed = true;
                }
            }
        });
        let _: () = msg_send![&*stream, startCaptureWithCompletionHandler: &*began];
        (stream, sink)
    };

    // A red frame just outside the recorded area; the mouse goes through it.
    let s = k as f32;
    let g = 4.0;
    let arriving = from.is_some();
    let frame = Surface::new(Kind::Frame, x - g, y - g, w + 2.0 * g, h + 2.0 * g, k, LEVEL_FLOAT, false, false).map(|mut f| {
        let (lw, lh) = (f.w, f.h);
        // (arriving from a countdown it draws itself: `intro_frame`)
        if !arriving {
            recpill::render_frame(&mut f.buf, lw, lh, (g * k).round() as i32, (w * k).round() as i32, (h * k).round() as i32, s);
        }
        f.click_through();
        if !super::filmed() {
            f.hide_from_capture();
        }
        f.show(false);
        f
    });

    // The stop control: under the area, or above it, or inside it at the bottom.
    // (longer by a button for each sound the film has: `SOUNDS.reset` at its start)
    let (ww, wh) = ((recpill::pill_w() + 2.0 * PM) as f64, (PH + 2.0 * PM) as f64);
    let px = (x + w / 2.0 - ww / 2.0).min(screen.x + screen.w - ww).max(screen.x);
    let mut py = y + h;
    if py + wh > screen.y + screen.h {
        py = y - wh;
        if py < screen.y {
            py = y + h - wh;
        }
    }
    let Some(pill) = Surface::new(Kind::Pill, px, py, ww, wh, k, LEVEL_FLOAT, false, false) else {
        // (no control to stop it with: the stream stops and its own file goes)
        if let Ok(mut s) = shared.lock() {
            s.done = true;
        }
        unsafe {
            let _: () = msg_send![&*stream, stopCaptureWithCompletionHandler: std::ptr::null::<AnyObject>()];
        }
        if let Some(f) = &frame {
            f.close();
        }
        let _ = std::fs::remove_file(&path);
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Skyshot", "The recording could not be started.");
        return;
    };
    if !super::filmed() {
        pill.hide_from_capture();
    }
    let intro = from.map(|(from, at)| Intro { t0: Instant::now(), from, at, start: count::box_near(x as f32, y as f32, w as f32, h as f32, at.0 as f32, at.1 as f32) });
    let mut rec = Rec { shared, stream, _sink: sink, path, frame, pill, started: Instant::now(), scale: s, hover: None, hot: [0.0; 4], bars: [0.0; 2], press: crate::ui::anim::Press::new(), swap: 1.0, eased: Instant::now(), easing: false, stopping: false, again: None, area: [x, y, w, h], pos: (px, py), intro, _busy: busy };
    if arriving {
        rec.intro_frame();
    } else {
        rec.render();
    }
    rec.pill.show(false);
    REC.with(|c| *c.borrow_mut() = Some(rec));
    crate::sound::play(crate::sound::Sound::RecordStart);
    super::start_timer(super::Timer::Rec, 0.25);
    if arriving {
        super::start_timer(super::Timer::RecFrame, 1.0 / 60.0);
    }
}

/// The frames of the control's way in (from a countdown) and of its way out.
pub fn frame() {
    let arriving = REC.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(|r| !r.intro_frame())).unwrap_or(false));
    // (the buttons' light and the glyphs easing)
    let easing = REC.with(|c| {
        c.try_borrow_mut()
            .ok()
            .and_then(|mut g| {
                g.as_mut().map(|r| {
                    if r.easing {
                        r.render();
                    }
                    r.easing
                })
            })
            .unwrap_or(false)
    });
    let leaving = leave_frame();
    if !arriving && !leaving && !easing {
        super::stop_timer(super::Timer::RecFrame);
    }
}

/// A control still on its way out goes at once (another recording begins). The overlay it
/// was to bring back comes now.
fn leave_now() {
    if let Some(l) = LEAVING.with(|l| l.borrow_mut().take()) {
        l.pill.close();
        if let Some(a) = l.back {
            super::later(0.1, move || super::overlay::open_again(a));
        }
    }
}

/// One frame of the control's way out; true while it is still leaving.
fn leave_frame() -> bool {
    let done = LEAVING.with(|l| {
        let Ok(mut g) = l.try_borrow_mut() else { return false };
        let Some(lv) = g.as_mut() else { return false };
        let k = lv.t0.elapsed().as_secs_f32() / LEAVE;
        if k >= 1.0 {
            return true;
        }
        let (lw, lh, s) = (lv.pill.w, lv.pill.h, lv.scale);
        let alpha = if reduced() {
            // (less motion: the control as it stood, only fading)
            recpill::render(&mut lv.pill.buf, lw, lh, s, 0, false, false, true, None);
            ((1.0 - k) * 255.0) as u8
        } else {
            count::pill_leave(&mut lv.pill.buf, lw, lh, s, k, false)
        };
        lv.pill.invalidate(None);
        lv.pill.set_alpha(alpha);
        false
    });
    if done {
        leave_now();
        return false;
    }
    LEAVING.with(|l| l.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// The recording that runs was begun by a countdown (overlay.rs `count_frame`): once it is
/// saved, the overlay comes back over the same area, with the same menu.
pub fn come_back(a: super::overlay::Again) {
    REC.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(r) = g.as_mut() {
                r.again = Some(a);
            }
        }
    });
}

/// For the live test: the recording's frame and its control, each as (its window's sharing
/// type, 0 being none; whether Skyshot's own captures leave it out). None while nothing is
/// recorded; the frame is None when it could not be made.
pub fn test_windows() -> Option<(Option<(usize, bool)>, (usize, bool))> {
    REC.with(|c| {
        let g = c.try_borrow().ok()?;
        let r = g.as_ref()?;
        let of = |s: &Surface| -> (usize, bool) {
            let sharing: usize = unsafe { msg_send![&*s.win, sharingType] };
            (sharing, capture::kept_out_of_captures(s.number() as u32))
        };
        Some((r.frame.as_ref().map(of), of(&r.pill)))
    })
}

/// Asks the recording to finish; `finished` follows once the file is written.
pub fn stop() {
    REC.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return };
        let Some(r) = g.as_mut() else { return };
        if r.stopping {
            return;
        }
        r.stopping = true;
        r.render();
        let shared = r.shared.clone();
        // Once the stream has stopped, the film is closed (on the stream's side), and the main
        // thread hears how it went.
        let stopped = RcBlock::new(move |_err: *mut AnyObject| {
            let Ok(mut s) = shared.lock() else { return super::rec_done(false) };
            s.done = true;
            let ok = !s.failed && s.frames > 0;
            if let Some(g) = s.gif.take() {
                // (the end of the file written out and on the disk, or it is not saved)
                let written = g.into_inner().ok().and_then(|w| w.into_inner().ok()).map(|f| f.sync_all().is_ok()).unwrap_or(false);
                return super::rec_done(ok && written);
            }
            // (the sound to the end of the film, silence where nothing more was heard)
            let film = s.film_now().max(s.last_at.max(0.0));
            unsafe {
                s.write_sound((film * audio::RATE as f64).round() as i64, true);
            }
            let sound = s.sound.take();
            let (Some(writer), Some(input)) = (s.writer.take(), s.input.take()) else { return super::rec_done(false) };
            s.adaptor = None;
            let end = CMTime { value: (film * 1_000_000.0).round() as i64, timescale: 1_000_000, flags: 1, epoch: 0 };
            unsafe {
                let _: () = msg_send![&*writer.0, endSessionAtSourceTime: end];
                let _: () = msg_send![&*input.0, markAsFinished];
                if let Some(snd) = sound {
                    let _: () = msg_send![&*snd.input.0, markAsFinished];
                }
                let keep = Obj(writer.0.clone());
                let written = RcBlock::new(move || {
                    // (1 is "writing", 2 "completed")
                    let status: isize = msg_send![&*keep.0, status];
                    super::rec_done(ok && status == 2);
                });
                let _: () = msg_send![&*writer.0, finishWritingWithCompletionHandler: &*written];
            }
        });
        unsafe {
            let _: () = msg_send![&*r.stream, stopCaptureWithCompletionHandler: &*stopped];
        }
    });
}

/// The film is written (or not): tidy up and say where the file is.
pub fn finished(ok: bool) {
    let Some(rec) = REC.with(|c| c.borrow_mut().take()) else { return };
    super::stop_timer(super::Timer::Rec);
    let Rec { frame, pill, scale, mut path, mut again, area, .. } = rec;
    if let Some(f) = &frame {
        f.close();
    }
    // The control leaves as the card comes in: it shrinks a little into its own middle and
    // fades (with less motion it only fades). As on Windows (win/rec.rs `finish`).
    leave_now();
    LEAVING.with(|l| *l.borrow_mut() = Some(Leaving { pill, scale, t0: Instant::now(), back: None }));
    super::start_timer(super::Timer::RecFrame, 1.0 / 60.0);
    if ok {
        match output::ask_where_recording(std::mem::take(&mut path)) {
            Some(path) => {
                crate::config::count(crate::config::Counted::Recording);
                crate::sound::play(crate::sound::Sound::RecordStop);
                // (its card in the corner: its first picture, Trim, its folder, flying in from
                // the area recorded)
                super::fly::fly_from(area);
                super::thumb::show_film("Recording saved", &path)
            }
            None => crate::notify("Recording discarded", ""),
        }
    } else {
        let _ = std::fs::remove_file(&path);
        crate::sound::play(crate::sound::Sound::Error);
        crate::notify("Recording stopped", "It could not be written. Try a smaller area, or free some disk space.");
    }
    // Begun by a countdown: the overlay comes back over its area, on a fresh picture taken
    // once the control has left and the frame is off the screen (a moment for the window
    // server to show the screen without them: `leave_now`).
    if let Some(a) = again.take() {
        LEAVING.with(|l| match l.borrow_mut().as_mut() {
            Some(lv) => lv.back = Some(a),
            None => super::later(0.15, move || super::overlay::open_again(a)),
        });
    }
}

/// For the live tests: as if sound `i`'s button on the control was clicked.
pub fn test_click_sound(i: u8) {
    crate::ui::recpill::SOUNDS.toggle_mute(i as usize);
    REC.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(r) = g.as_mut() {
                r.render();
            }
        }
    });
}

/// For the live tests: the control's window (points: x, y, w, h) and its bars now.
pub fn test_pill() -> Option<([f64; 4], [f32; 2])> {
    REC.with(|c| c.borrow().as_ref().map(|r| (super::fly::frame_of(&r.pill), r.bars)))
}

/// Pauses the recording, or carries on with it. The paused time is left out of the file.
pub fn toggle_pause() {
    REC.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return };
        let Some(r) = g.as_mut() else { return };
        if r.stopping {
            return;
        }
        if let Ok(mut s) = r.shared.lock() {
            match s.pause_at.take() {
                Some(since) => {
                    s.held += since.elapsed();
                    // (the GIF's next frame waits only as long as the film ran, not the pause)
                    s.last_gif = None;
                    // (the film's clock goes on from where it stopped: sound and picture both)
                    if let Some(p) = s.pause_host.take() {
                        s.pauses.push((p, audio::host_now()));
                    }
                }
                None => {
                    s.pause_at = Some(Instant::now());
                    if s.t0_host.is_some() {
                        s.pause_host = Some(audio::host_now());
                    }
                }
            }
        }
        // (the state and the clock change at once; only the glyph crosses over)
        r.swap = if crate::ui::anim::reduced() { 1.0 } else { 1.0 - r.swap };
        r.render();
    });
}

/// The clock of the control. A recording whose writer or stream failed is not left running
/// with its clock going: it stops at once and says so (`finished`).
pub fn tick() {
    let failed = REC.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return false };
        let Some(r) = g.as_mut() else { return false };
        r.render();
        !r.stopping && r.shared.lock().map(|s| s.failed).unwrap_or(false)
    });
    if failed {
        super::log("recording: the writer or the stream failed: stopped");
        stop();
    }
}

pub fn event(kind: Kind, ev: Ev) {
    if let Ev::Draw(dirty) = ev {
        REC.with(|c| {
            if let Ok(g) = c.try_borrow() {
                if let Some(r) = g.as_ref() {
                    match kind {
                        Kind::Frame => {
                            if let Some(f) = &r.frame {
                                f.blit(dirty)
                            }
                        }
                        _ => r.pill.blit(dirty),
                    }
                }
            }
        });
        return;
    }
    if kind != Kind::Pill {
        return;
    }
    let clicked = REC.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return None };
        let r = g.as_mut()?;
        match ev {
            // (the buttons answer only on the control's own height, not in the shadow above or
            // below it: `button_at_xy`, as on Windows; positions count from the top)
            Ev::MouseMove(x, y) => {
                let h = button_at_xy(x, y, r.scale);
                if h != r.hover {
                    r.hover = h;
                    r.render();
                }
                None
            }
            Ev::Exited => {
                if r.hover.take().is_some() {
                    r.render();
                }
                None
            }
            // (held down: that button is firmer until it is let go, wherever the pointer goes
            // meanwhile)
            Ev::MouseDown(x, y) => {
                let b = button_at_xy(x, y, r.scale);
                r.press.down(b.filter(|_| !r.stopping));
                r.render();
                None
            }
            // (let go over the button that was pressed: it is done; over another, or beside
            // them, nothing)
            Ev::MouseUp(x, y) => {
                let at = button_at_xy(x, y, r.scale);
                let held = r.press.held();
                r.press.release();
                r.render();
                at.filter(|b| held.is_none_or(|h| h == *b))
            }
            _ => None,
        }
    });
    match clicked {
        Some(Button::Stop) => stop(),
        Some(Button::Pause) => toggle_pause(),
        // (a sound muted for this recording, or back: silence in the film meanwhile, its bars
        // still moving)
        Some(Button::Sound(i)) => crate::ui::recpill::SOUNDS.toggle_mute(i as usize),
        None => {}
    }
}

impl Rec {
    /// One frame of the way from the countdown into the recording; true once it is over and
    /// the control and the frame stand as they always do. As on Windows (win/rec.rs).
    fn intro_frame(&mut self) -> bool {
        let Some(intro) = self.intro.as_ref() else { return true };
        let t = intro.t0.elapsed().as_secs_f32();
        let (from, at, start) = (intro.from, intro.at, intro.start);
        let reduced = from.reduced || reduced();
        let s = self.scale;
        let k = t / if reduced { INTRO_FADE } else { INTRO };
        let [_, _, w, h] = self.area;
        let g = 4.0;
        if k >= 1.0 || self.stopping {
            self.intro = None;
            if let Some(f) = self.frame.as_mut() {
                let (lw, lh, fk) = (f.w, f.h, f.scale);
                recpill::render_frame(&mut f.buf, lw, lh, (g * fk).round() as i32, (w * fk).round() as i32, (h * fk).round() as i32, s);
                f.set_alpha(255);
                f.invalidate(None);
            }
            let (pw, ph) = (self.pill.w as f64 / self.pill.scale, self.pill.h as f64 / self.pill.scale);
            self.pill.resize(self.pos.0, self.pos.1, pw, ph);
            self.pill.set_alpha(255);
            self.render();
            return true;
        }
        // The control: out of the countdown's shape, from its place to the control's own.
        let (lw, lh) = (self.pill.w, self.pill.h);
        let from = Handoff { reduced, ..from };
        count::pill_morph(&mut self.pill.buf, lw, lh, s, k, &from);
        let e = if reduced { 1.0 } else { crate::ui::anim::ease_in_out(k) as f64 };
        let (pw, ph) = (lw as f64 / self.pill.scale, lh as f64 / self.pill.scale);
        let (fx, fy) = (at.0 - pw / 2.0, at.1 - ph / 2.0);
        let (px, py) = (fx + (self.pos.0 - fx) * e, fy + (self.pos.1 - fy) * e);
        // (on whole pixels, as Windows has it)
        let ks = self.pill.scale;
        self.pill.resize((px * ks).round() / ks, (py * ks).round() / ks, pw, ph);
        self.pill.invalidate(None);
        // The frame: it draws itself round the area from the point nearest the countdown
        // (with less motion it fades in whole).
        if let Some(f) = self.frame.as_mut() {
            let (fw, fh, fk) = (f.w, f.h, f.scale);
            let (run, alpha) = if reduced { (1.0, (k * 255.0) as u8) } else { (crate::ui::anim::ease_out((t / INTRO_FRAME).min(1.0)), 255) };
            let gp = (g * fk).round() as f32;
            let bw = (2.0 * s).round().max(2.0);
            f.buf.fill(0);
            if let Some(mut pm) = tiny_skia::PixmapMut::from_bytes(&mut f.buf, fw as u32, fh as u32) {
                count::box_run(&mut pm, gp, gp, (w * fk).round() as f32, (h * fk).round() as f32, bw, crate::draw::RED, 255, start, run);
            }
            f.set_alpha(alpha);
            // (only its edges change: the area inside stays clear)
            let gi = gp as i32 + 1;
            for part in [(0, 0, fw, gi), (0, fh - gi, fw, fh), (0, 0, gi, fh), (fw - gi, 0, fw, fh)] {
                f.invalidate(Some(part));
            }
        }
        false
    }

    fn render(&mut self) {
        // (still arriving from a countdown: that draws it)
        if self.intro.is_some() && !self.stopping {
            return;
        }
        let (lw, lh) = (self.pill.w, self.pill.h);
        // The clock counts recorded time only.
        let (secs, paused) = self.shared.lock().map(|s| (s.now().as_secs(), s.pause_at.is_some())).unwrap_or((0, false));
        let blink = (self.started.elapsed().as_millis() / 500).is_multiple_of(2);
        let (s, stopping) = (self.scale, self.stopping);
        let look = self.ease();
        recpill::render_with(&mut self.pill.buf, lw, lh, s, secs, paused, blink, stopping, look);
        self.pill.invalidate(None);
    }

    /// Eases the glyph and the buttons by the time since the last frame, and keeps frames
    /// coming while any of them moves (as on Windows).
    fn ease(&mut self) -> recpill::Look {
        use crate::ui::anim;
        let dt = self.eased.elapsed().as_secs_f32().min(0.05);
        self.eased = Instant::now();
        let mut moving = anim::approach(&mut self.swap, 1.0, dt, recpill::GLYPH_S);
        for (i, b) in [Button::Pause, Button::Stop, Button::Sound(0), Button::Sound(1)].into_iter().enumerate() {
            let want = if self.hover == Some(b) { 1.0 } else { 0.0 };
            moving |= anim::approach(&mut self.hot[i], want, dt, if want > 0.0 { anim::HOVER_IN } else { anim::HOVER_OUT });
        }
        moving |= self.press.busy();
        // The bars of each sound: up at once with what is heard, down gently. As on Windows
        // (win/rec.rs `ease`).
        for i in 0..2 {
            let heard = SOUNDS.level(i);
            self.bars[i] = if heard > self.bars[i] { self.bars[i] + (heard - self.bars[i]) * (dt * 30.0).min(1.0) } else { (self.bars[i] - dt * 1.8).max(heard) };
        }
        // (while it records sound and runs, the bars move: frames come; with less motion asked
        // for, they stand still at their level, drawn with the clock)
        let paused = self.shared.lock().map(|s| s.pause_at.is_some()).unwrap_or(false);
        moving |= !SOUNDS.shown().is_empty() && !paused && !self.stopping && !anim::reduced();
        if moving && !self.easing {
            super::start_timer(super::Timer::RecFrame, 1.0 / 60.0);
        }
        self.easing = moving;
        let lit = |i: usize, b: Button| anim::lit(self.hot[i], self.press.of(b));
        recpill::Look { swap: self.swap, lit: [lit(0, Button::Pause), lit(1, Button::Stop)], sound_lit: [lit(2, Button::Sound(0)), lit(3, Button::Sound(1))], bars: self.bars, t: self.started.elapsed().as_secs_f32() }
    }
}
