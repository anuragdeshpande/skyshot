//! Trimming a recording on a Mac (what both systems share: trim.rs and ui/trim.rs). The
//! window opens from the Trim button of "Recording saved". An MP4 is read and cut through
//! AVFoundation without being encoded again (AVAssetExportSession, passthrough), so a cut
//! falls on a key frame (a recording has one every second); a GIF is read and cut by the
//! shared code. The film's picture is read on a thread of its own: the last wish wins. The
//! trimmed film is a new file beside the recording, which stays as it is.

use super::capture;
use super::ffi::*;
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT};
use crate::output::Image;
use crate::trim::{self, Clip};
use crate::ui::trim::{self as ui, Item, State, View, M, W};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSSize, NSString};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tiny_skia::Pixmap;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CMTimeRange {
    start: CMTime,
    duration: CMTime,
}

unsafe impl objc2::Encode for CMTimeRange {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("?", &[CMTime::ENCODING, CMTime::ENCODING]);
}

/// What AVSampleCursor says of a sample: whether a film can begin with it.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SyncInfo {
    full: bool,
    partial: bool,
    droppable: bool,
}

unsafe impl objc2::Encode for SyncInfo {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("?", &[objc2::Encoding::Bool, objc2::Encoding::Bool, objc2::Encoding::Bool]);
}

impl Default for CMTime {
    fn default() -> CMTime {
        CMTime::millis(0)
    }
}

/// How a stretch of a track's own time stands in the film's time (AVFoundation's
/// CMTimeMapping: `source` in the track, `target` in the film).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CMTimeMapping {
    source: CMTimeRange,
    target: CMTimeRange,
}

unsafe impl objc2::Encode for CMTimeMapping {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("?", &[CMTimeRange::ENCODING, CMTimeRange::ENCODING]);
}

/// `t - from + to`, in the finest of their time scales.
fn shift(t: CMTime, from: CMTime, to: CMTime) -> CMTime {
    let scale = t.timescale.max(from.timescale).max(to.timescale).max(1);
    let at = |x: CMTime| x.value as i128 * scale as i128 / x.timescale.max(1) as i128;
    CMTime { value: (at(t) - at(from) + at(to)) as i64, timescale: scale, flags: 1, epoch: 0 }
}

fn ms_of(t: CMTime) -> u64 {
    if t.timescale <= 0 || t.value <= 0 {
        return 0;
    }
    // (rounded up: a moment named by it never falls before the frame it stands for)
    ((t.value as i128 * 1000 + t.timescale as i128 - 1) / t.timescale as i128) as u64
}

unsafe fn asset(path: &Path) -> Retained<AnyObject> {
    let url: Retained<AnyObject> = msg_send![class!(NSURL), fileURLWithPath: &*NSString::from_str(&path.to_string_lossy())];
    msg_send![class!(AVURLAsset), URLAssetWithURL: &*url, options: std::ptr::null::<AnyObject>()]
}

unsafe fn video_track(a: &AnyObject) -> Option<Retained<AnyObject>> {
    let tracks: Retained<objc2_foundation::NSArray<AnyObject>> = msg_send![a, tracksWithMediaType: &*NSString::from_str("vide")];
    tracks.iter().next()
}

/// An MP4's length, size and key frames, with the exact moment of each key frame, and the
/// exact moment of every picture (a film may end after any of them).
fn mp4_clip(path: &Path) -> Option<(Clip, Vec<CMTime>, Vec<CMTime>)> {
    unsafe {
        let a = asset(path);
        let len: CMTime = msg_send![&*a, duration];
        let track = video_track(&a)?;
        let size: NSSize = msg_send![&*track, naturalSize];
        let (w, h) = (size.width.round() as u32, size.height.round() as u32);
        // A sample's moment is in the track's own time; the film begins where the track's
        // first segment says (a recording's first picture comes a little after its start, and
        // the film is made to begin with it). Each key frame is put into the film's time.
        let (from, to) = {
            let segs: Retained<objc2_foundation::NSArray<AnyObject>> = msg_send![&*track, segments];
            match segs.iter().find(|g| {
                let empty: bool = msg_send![&**g, isEmpty];
                !empty
            }) {
                Some(g) => {
                    let m: CMTimeMapping = msg_send![&*g, timeMapping];
                    (m.source.start, m.target.start)
                }
                None => (CMTime::millis(0), CMTime::millis(0)),
            }
        };
        let mut keys = Vec::new();
        let mut frames = Vec::new();
        let can: bool = msg_send![&*track, canProvideSampleCursors];
        if can {
            let c: Option<Retained<AnyObject>> = msg_send![&*track, makeSampleCursorAtFirstSampleInDecodeOrder];
            if let Some(c) = c {
                loop {
                    let info: SyncInfo = msg_send![&*c, currentSampleSyncInfo];
                    let t: CMTime = msg_send![&*c, presentationTimeStamp];
                    let t = shift(t, from, to);
                    if t.value >= 0 {
                        frames.push(t);
                        if info.full {
                            keys.push(t);
                        }
                    }
                    let moved: i64 = msg_send![&*c, stepInDecodeOrderByCount: 1i64];
                    if moved == 0 {
                        break;
                    }
                }
            }
        }
        keys.sort_by_key(|t| ms_of(*t));
        keys.dedup_by_key(|t| ms_of(*t));
        frames.sort_by_key(|t| ms_of(*t));
        frames.dedup_by_key(|t| ms_of(*t));
        let len_ms = ms_of(len);
        if len_ms == 0 || w == 0 || h == 0 {
            return None;
        }
        // (no key frame known: the film can only be cut at its end)
        if keys.is_empty() {
            keys.push(CMTime::millis(0));
        }
        let clip = Clip { len_ms, w, h, keys: keys.iter().map(|t| ms_of(*t)).collect() };
        Some((clip, keys, frames))
    }
}

/// The picture an MP4 shows at `ms`.
fn mp4_frame(path: &Path, ms: u64) -> Option<Image> {
    unsafe {
        let a = asset(path);
        let g: Retained<AnyObject> = msg_send![class!(AVAssetImageGenerator), assetImageGeneratorWithAsset: &*a];
        let _: () = msg_send![&*g, setAppliesPreferredTrackTransform: true];
        let zero = CMTime::millis(0);
        let _: () = msg_send![&*g, setRequestedTimeToleranceBefore: zero];
        let _: () = msg_send![&*g, setRequestedTimeToleranceAfter: zero];
        let img: Ref = msg_send![&*g, copyCGImageAtTime: CMTime::millis(ms as i64), actualTime: std::ptr::null_mut::<std::ffi::c_void>(), error: std::ptr::null_mut::<*mut AnyObject>()];
        if img.is_null() {
            return None;
        }
        // (the picture is this call's own: it is let go with `Owned`)
        let (w, h, px) = capture::to_bgra(Owned(img))?;
        Some(Image { w: w as u32, h: h as u32, px })
    }
}

/// Writes [start, end) of an MP4 into a new MP4 without encoding it again. False when it could
/// not be done; then nothing is left at `to`. A file already there is never written over.
fn mp4_cut(from: &Path, to: &Path, start: CMTime, end: CMTime) -> bool {
    if to.exists() {
        return false;
    }
    let ok = unsafe {
        let a = asset(from);
        let preset = NSString::from_str("AVAssetExportPresetPassthrough");
        let s: Option<Retained<AnyObject>> = msg_send![class!(AVAssetExportSession), exportSessionWithAsset: &*a, presetName: &*preset];
        let Some(s) = s else { return false };
        let url: Retained<AnyObject> = msg_send![class!(NSURL), fileURLWithPath: &*NSString::from_str(&to.to_string_lossy())];
        let _: () = msg_send![&*s, setOutputURL: &*url];
        let _: () = msg_send![&*s, setOutputFileType: &*NSString::from_str("public.mpeg-4")];
        // (the span in the film's own time units, so the cut falls exactly on the key frame)
        let scale = start.timescale.max(end.timescale).max(1);
        let at = |t: CMTime| CMTime { value: (t.value as i128 * scale as i128 / t.timescale.max(1) as i128) as i64, timescale: scale, flags: 1, epoch: 0 };
        let (st, en) = (at(start), at(end));
        let range = CMTimeRange { start: st, duration: CMTime { value: (en.value - st.value).max(0), timescale: scale, flags: 1, epoch: 0 } };
        let _: () = msg_send![&*s, setTimeRange: range];
        let (tx, rx) = mpsc::channel::<()>();
        let done = RcBlock::new(move || {
            let _ = tx.send(());
        });
        let _: () = msg_send![&*s, exportAsynchronouslyWithCompletionHandler: &*done];
        let _ = rx.recv_timeout(Duration::from_secs(600));
        // (3 is "completed")
        let status: isize = msg_send![&*s, status];
        status == 3
    };
    if !ok {
        let _ = std::fs::remove_file(to);
    }
    ok
}

#[link(name = "CoreMedia", kind = "framework")]
extern "C" {
    fn CMSampleBufferGetImageBuffer(buf: *mut CMSampleBuffer) -> *mut CVBuffer;
    fn CMSampleBufferGetPresentationTimeStamp(buf: *mut CMSampleBuffer) -> CMTime;
}

#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    fn CVPixelBufferLockBaseAddress(b: *mut CVBuffer, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(b: *mut CVBuffer, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddress(b: *mut CVBuffer) -> *const u8;
    fn CVPixelBufferGetBytesPerRow(b: *mut CVBuffer) -> usize;
    fn CVPixelBufferGetWidth(b: *mut CVBuffer) -> usize;
    fn CVPixelBufferGetHeight(b: *mut CVBuffer) -> usize;
}

/// Plays [start, end) of an MP4: its pictures in order, each at its own time counted from the
/// start, handed to `each` (which says whether to go on). A picture that would come more than
/// 120 ms late is passed over.
fn mp4_play(film: &Film, start: u64, end: u64, stop: &AtomicBool, mut each: impl FnMut(u64, Image) -> bool) {
    unsafe {
        let a = asset(&film.path);
        let Some(track) = video_track(&a) else { return };
        let reader: Option<Retained<AnyObject>> = msg_send![class!(AVAssetReader), assetReaderWithAsset: &*a, error: std::ptr::null_mut::<*mut AnyObject>()];
        let Some(reader) = reader else { return };
        let settings: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), dictionary];
        let bgra: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithUnsignedInt: u32::from_be_bytes(*b"BGRA")];
        let _: () = msg_send![&*settings, setObject: &*bgra, forKey: &*NSString::from_str("PixelFormatType")];
        let out: Retained<AnyObject> = msg_send![class!(AVAssetReaderTrackOutput), assetReaderTrackOutputWithTrack: &*track, outputSettings: &*settings];
        let _: () = msg_send![&*out, setAlwaysCopiesSampleData: false];
        let can: bool = msg_send![&*reader, canAddOutput: &*out];
        if !can {
            return;
        }
        let _: () = msg_send![&*reader, addOutput: &*out];
        let range = CMTimeRange { start: CMTime::millis(start as i64), duration: CMTime::millis(end.saturating_sub(start) as i64) };
        let _: () = msg_send![&*reader, setTimeRange: range];
        let ok: bool = msg_send![&*reader, startReading];
        if !ok {
            return;
        }
        let t0 = std::time::Instant::now();
        while !stop.load(Ordering::SeqCst) {
            let sb: *mut CMSampleBuffer = msg_send![&*out, copyNextSampleBuffer];
            if sb.is_null() {
                break;
            }
            let ms = ms_of(CMSampleBufferGetPresentationTimeStamp(sb)).max(start);
            let pb = CMSampleBufferGetImageBuffer(sb);
            let due = std::time::Duration::from_millis(ms.saturating_sub(start));
            let late = t0.elapsed().saturating_sub(due);
            let img = if pb.is_null() || ms >= end || late > std::time::Duration::from_millis(120) {
                None
            } else {
                CVPixelBufferLockBaseAddress(pb, 1);
                let (w, h, row) = (CVPixelBufferGetWidth(pb), CVPixelBufferGetHeight(pb), CVPixelBufferGetBytesPerRow(pb));
                let base = CVPixelBufferGetBaseAddress(pb);
                let mut px = Vec::with_capacity(w * h * 4);
                if !base.is_null() {
                    for y in 0..h {
                        px.extend_from_slice(std::slice::from_raw_parts(base.add(y * row), w * 4));
                    }
                }
                CVPixelBufferUnlockBaseAddress(pb, 1);
                (px.len() == w * h * 4 && w > 0).then(|| Image { w: w as u32, h: h as u32, px })
            };
            CFRelease(sb as Ref);
            if ms >= end {
                break;
            }
            let Some(img) = img else { continue };
            if let Some(wait) = due.checked_sub(t0.elapsed()) {
                std::thread::sleep(wait);
            }
            if !each(ms, img) {
                break;
            }
        }
        let _: () = msg_send![&*reader, cancelReading];
    }
}

/// What is known of the film being trimmed.
#[derive(Clone)]
struct Film {
    path: PathBuf,
    gif: bool,
    /// The exact moments of an MP4's key frames, in the order of `Clip::keys`, and of all its
    /// pictures.
    times: Vec<CMTime>,
    frames: Vec<CMTime>,
    len: CMTime,
}

unsafe impl Send for Film {}

impl Film {
    fn frame(&self, ms: u64) -> Option<Image> {
        if self.gif {
            trim::gif_frame(&self.path, ms)
        } else {
            mp4_frame(&self.path, ms)
        }
    }

    /// The exact moment of a stop of the film (a key frame, or the end).
    fn time(&self, clip: &Clip, ms: u64) -> CMTime {
        if ms >= clip.len_ms {
            return self.len;
        }
        clip.keys.iter().position(|k| *k == ms).and_then(|i| self.times.get(i).copied()).or_else(|| self.frames.iter().find(|t| ms_of(**t) == ms).copied()).unwrap_or(CMTime::millis(ms as i64))
    }
}

struct Win {
    surface: Surface,
    view: View,
    film: Film,
    s: f32,
    bd: Option<Pixmap>,
    /// The picture shown, and the moment it is of.
    pic: Option<(u64, Pixmap)>,
    /// The window's top left corner (points, without the shadow's room).
    x: f64,
    y: f64,
    /// The title strip is held: where the pointer and the window were when it was taken.
    moving: Option<(f64, f64, f64, f64)>,
    /// The picture wished for that is not read yet, and whether a thread is reading one.
    reading: Arc<AtomicBool>,
    asked: Option<u64>,
    read: Arc<Mutex<Option<(u64, Option<Image>)>>>,
    /// The trimmed film being written: where, and how it went once it is over.
    saving: Option<(PathBuf, Arc<Mutex<Option<bool>>>)>,
    /// The film playing: its stop, the newest picture played (the moment and the picture),
    /// and whether it played to its end.
    stop: Option<Arc<AtomicBool>>,
    frame: Arc<Mutex<Option<(u64, Image)>>>,
    played: Arc<AtomicBool>,
    /// The window's timer runs at the screen's rate while a button's light fades or eases
    /// back from a press (`View::animating`), at its own slower one otherwise.
    lit_frames: bool,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
}

pub fn is_open() -> bool {
    WIN.with(|w| w.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

/// Opens the trim window for the recording at `path`, in the middle of the screen the pointer
/// is on.
pub fn open(path: &Path) {
    close();
    let gif = trim::is_gif(path);
    let read = if gif { trim::gif_clip(path).map(|c| (c, Vec::new(), Vec::new())) } else { mp4_clip(path) };
    let Some((clip, times, frames)) = read else {
        super::log(&format!("trim: {} could not be read", path.display()));
        crate::notify("The recording could not be opened", "It may have been moved or deleted.");
        return;
    };
    let len = if gif { CMTime::millis(clip.len_ms as i64) } else { unsafe { msg_send![&*asset(path), duration] } };
    super::log(&format!("trim: {} opened, {} ms, {} x {}, {} places to cut", path.display(), clip.len_ms, clip.w, clip.h, clip.keys.len()));
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // (an MP4 may end after any of its pictures; only its beginning needs a key frame)
    let mut view = if gif { View::new(&name, clip) } else { View::new(&name, clip).with_ends(&frames.iter().map(|t| ms_of(*t)).collect::<Vec<_>>()) };
    // (this window gives frames while a button's light changes)
    view.animate = true;
    let (mx, my) = capture::mouse();
    let Some(screen) = capture::screen_at(mx, my) else { return };
    let s = screen.scale as f32;
    let (w, h) = (W as f64, view.height() as f64);
    let (vx, vy, vw, vh) = screen.visible;
    let (x, y) = (vx + (vw - w) / 2.0, vy + (vh - h) / 2.0);
    let bd = capture::allowed()
        .then(|| capture::capture_points(x, y, w, h))
        .flatten()
        .and_then(|(bw, bh, px)| crate::glass::backdrop(&px, bw as usize, bh as usize, 0, 0, (w as f32 * s) as i32, (h as f32 * s) as i32));
    let m = M as f64;
    let Some(surface) = Surface::new(Kind::Trim, x - m, y - m, w + 2.0 * m, h + 2.0 * m, screen.scale, LEVEL_FLOAT, true, false) else { return };
    let film = Film { path: path.to_path_buf(), gif, times, frames, len };
    let mut win = Win { surface, view, film, s, bd, pic: None, x, y, moving: None, reading: Arc::new(AtomicBool::new(false)), asked: None, read: Arc::new(Mutex::new(None)), saving: None, stop: None, frame: Arc::new(Mutex::new(None)), played: Arc::new(AtomicBool::new(false)), lit_frames: false };
    win.render();
    WIN.with(|c| *c.borrow_mut() = Some(win));
    WIN.with(|c| {
        if let Some(w) = c.borrow().as_ref() {
            w.surface.appear(true);
        }
    });
    super::start_timer(super::Timer::Trim, 1.0 / 30.0);
}

pub fn close() {
    if let Some(mut w) = WIN.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        w.stop_playing();
        super::stop_timer(super::Timer::Trim);
        // (its short way out: fade.rs)
        super::fade::fade_out(w.surface);
    }
}

impl Win {
    /// Starts the film playing from the start handle to the end one, or stops it.
    fn toggle_play(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.store(true, Ordering::SeqCst);
        }
        if !self.view.toggle_play() {
            self.want_picture();
            self.render();
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(stop.clone());
        self.played.store(false, Ordering::SeqCst);
        let (film, a, b) = (self.film.clone(), self.view.start_ms, self.view.end_ms);
        let (frame, played) = (self.frame.clone(), self.played.clone());
        std::thread::spawn(move || {
            // (the newest picture waits for the window's next frame; one it did not take yet
            // gives way to a newer one)
            let put = |ms: u64, img: Image| {
                if let Ok(mut f) = frame.lock() {
                    *f = Some((ms, img));
                }
                !stop.load(Ordering::SeqCst)
            };
            if film.gif {
                trim::gif_play(&film.path, a, b, &stop, put);
            } else {
                mp4_play(&film, a, b, &stop, put);
            }
            if !stop.load(Ordering::SeqCst) {
                played.store(true, Ordering::SeqCst);
            }
        });
        self.render();
    }

    /// Stops the film if it plays (a handle moved, the film is saved, the window closes).
    fn stop_playing(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.store(true, Ordering::SeqCst);
            self.view.playing = None;
        }
    }

    fn render(&mut self) {
        let (lw, lh) = (self.surface.w, self.surface.h);
        ui::draw(&mut self.surface.buf, lw, lh, self.s, &self.view, self.bd.as_ref(), self.pic.as_ref().map(|(_, p)| p));
        self.surface.invalidate(None);
        // (frames while a button's light fades or eases back from a press: the window's own
        // timer, at the screen's rate for as long as that lasts)
        let lit = self.view.animating();
        if lit != self.lit_frames {
            super::start_timer(super::Timer::Trim, if lit { 1.0 / 60.0 } else { 1.0 / 30.0 });
            self.lit_frames = lit;
        }
    }

    /// A point of the window (pixels of its buffer) in design units from its top left.
    fn at(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.s - M, y as f32 / self.s - M)
    }

    /// Asks for the picture at the moment the window shows, when it is not the one shown.
    fn want_picture(&mut self) {
        let ms = self.view.shown_ms();
        if self.pic.as_ref().map(|(at, _)| *at) == Some(ms) {
            self.asked = None;
            return;
        }
        self.asked = Some(ms);
        self.read_next();
    }

    /// Starts reading the picture wished for, unless a thread reads one now (it starts the
    /// next once it is done: the last wish wins, the ones between are skipped).
    fn read_next(&mut self) {
        let Some(ms) = self.asked else { return };
        if self.reading.swap(true, Ordering::SeqCst) {
            return;
        }
        self.asked = None;
        let (film, reading, read) = (self.film.clone(), self.reading.clone(), self.read.clone());
        std::thread::spawn(move || {
            let img = film.frame(ms);
            if let Ok(mut r) = read.lock() {
                *r = Some((ms, img));
            }
            reading.store(false, Ordering::SeqCst);
        });
    }

    fn save(&mut self) -> bool {
        if self.view.state == State::Saving {
            return false;
        }
        // (nothing cut away: there is nothing to write)
        if !self.view.changed() {
            return true;
        }
        let to = trim::out_path(&self.film.path);
        let (from, start_ms, end_ms) = (self.film.path.clone(), self.view.start_ms, self.view.end_ms);
        let (gif, start, end) = (self.film.gif, self.film.time(&self.view.clip, start_ms), self.film.time(&self.view.clip, end_ms));
        let done = Arc::new(Mutex::new(None));
        let (to2, done2) = (to.clone(), done.clone());
        let start_t = SendTime(start, end);
        std::thread::spawn(move || {
            let t = start_t;
            let ok = if gif { trim::gif_cut(&from, &to2, start_ms, end_ms) } else { mp4_cut(&from, &to2, t.0, t.1) };
            if let Ok(mut d) = done2.lock() {
                *d = Some(ok);
            }
        });
        super::log(&format!("trim: saving {} to {} ms into {}", start_ms, end_ms, to.display()));
        self.saving = Some((to, done));
        self.view.state = State::Saving;
        self.render();
        false
    }
}

struct SendTime(CMTime, CMTime);
unsafe impl Send for SendTime {}

/// The window's timer: a picture read, a film written.
pub fn tick() {
    enum After {
        None,
        Saved(PathBuf),
    }
    let after = WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return After::None };
        let Some(w) = g.as_mut() else { return After::None };
        // A button's light on its way.
        if w.lit_frames {
            w.render();
        }
        // The film playing: its newest picture, and its end.
        if w.view.playing.is_some() {
            let f = w.frame.lock().ok().and_then(|mut f| f.take());
            if let Some((ms, img)) = f {
                w.view.played_to(ms);
                if let Some(p) = ui::small(&w.view, &img, w.s) {
                    w.pic = Some((ms, p));
                }
                w.render();
            }
            if w.played.swap(false, Ordering::SeqCst) {
                w.stop = None;
                w.view.playing = None;
                w.want_picture();
                w.render();
            }
            return After::None;
        }
        let got = w.read.lock().ok().and_then(|mut r| r.take());
        if let Some((ms, img)) = got {
            if let Some(p) = img.and_then(|i| ui::small(&w.view, &i, w.s)) {
                w.pic = Some((ms, p));
                w.render();
            }
        }
        if w.asked.is_some() {
            w.read_next();
        } else if !w.reading.load(Ordering::SeqCst) && w.pic.as_ref().map(|(at, _)| *at) != Some(w.view.shown_ms()) {
            w.want_picture();
        }
        let over = w.saving.as_ref().and_then(|(to, d)| d.lock().ok().and_then(|d| *d).map(|ok| (to.clone(), ok)));
        match over {
            Some((to, true)) => After::Saved(to),
            Some((_, false)) => {
                w.saving = None;
                w.view.state = State::Failed;
                w.render();
                After::None
            }
            None => After::None,
        }
    });
    if let After::Saved(to) = after {
        super::log(&format!("trim: saved {}", to.display()));
        close();
        // (its own card: it can be looked at in its folder, or trimmed again)
        super::thumb::show_film("Trimmed recording saved", &to);
    }
}

pub fn event(ev: Ev) {
    enum Act {
        None,
        Close,
        Saved,
    }
    let act = WIN.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return Act::None };
        let Some(w) = g.as_mut() else { return Act::None };
        match ev {
            Ev::Draw(dirty) => {
                w.surface.blit(dirty);
                Act::None
            }
            Ev::MouseDown(x, y) => {
                let (dx, dy) = w.at(x, y);
                match w.view.item_at(dx, dy) {
                    Some(it @ (Item::Start | Item::End | Item::Track)) => {
                        w.stop_playing();
                        if w.view.press(it, dx) {
                            w.want_picture();
                            w.render();
                        }
                    }
                    Some(it) => {
                        // (held down: its tile is firmer at once, until it is let go)
                        if it != Item::Save || w.view.state != State::Saving {
                            w.view.lit.press(Some(it));
                            w.render();
                        }
                    }
                    None if w.view.on_title(dx, dy) => {
                        let (mx, my) = capture::mouse();
                        w.moving = Some((mx, my, w.x, w.y));
                    }
                    None => {}
                }
                Act::None
            }
            Ev::MouseMove(x, y) => {
                let (dx, dy) = w.at(x, y);
                if let Some((mx0, my0, x0, y0)) = w.moving {
                    let (mx, my) = capture::mouse();
                    (w.x, w.y) = (x0 + mx - mx0, y0 + my - my0);
                    let m = M as f64;
                    let (ww, wh) = (W as f64 + 2.0 * m, w.view.height() as f64 + 2.0 * m);
                    w.surface.resize(w.x - m, w.y - m, ww, wh);
                    w.render();
                    return Act::None;
                }
                if w.view.drag.is_some() {
                    if w.view.dragged(dx) {
                        w.want_picture();
                        w.render();
                    }
                    return Act::None;
                }
                let h = w.view.item_at(dx, dy);
                if h != w.view.hover {
                    w.view.hover = h;
                    w.render();
                }
                Act::None
            }
            Ev::Exited => {
                // (a press the pointer took away is given up)
                let held = w.view.lit.down_any();
                w.view.lit.release();
                if (w.view.drag.is_none() && w.view.hover.take().is_some()) || held {
                    w.render();
                }
                Act::None
            }
            Ev::MouseUp(x, y) => {
                w.moving = None;
                if w.view.drag.take().is_some() {
                    w.render();
                    return Act::None;
                }
                let (dx, dy) = w.at(x, y);
                if w.view.lit.down_any() {
                    w.view.lit.release();
                    w.render();
                }
                match w.view.item_at(dx, dy) {
                    Some(Item::Close | Item::Cancel) if w.view.state != State::Saving => Act::Close,
                    Some(Item::Play) => {
                        w.toggle_play();
                        Act::None
                    }
                    Some(Item::Save) => {
                        w.stop_playing();
                        if w.save() {
                            Act::Saved
                        } else {
                            Act::None
                        }
                    }
                    _ => Act::None,
                }
            }
            Ev::Key(k) => match k.code {
                // Escape
                53 if w.view.state != State::Saving => Act::Close,
                // Space: plays the part kept, or stops it
                49 if w.view.state != State::Saving => {
                    w.toggle_play();
                    Act::None
                }
                // Return, Enter
                36 | 76 => {
                    w.stop_playing();
                    if w.save() {
                        Act::Saved
                    } else {
                        Act::None
                    }
                }
                // Tab: the other handle is the one the arrow keys move (and the picture shows)
                48 if w.view.state != State::Saving => {
                    w.view.active = if w.view.active == Item::End { Item::Start } else { Item::End };
                    w.want_picture();
                    w.render();
                    Act::None
                }
                // Left, Right
                123 | 124 => {
                    w.stop_playing();
                    if w.view.step(k.code == 124) {
                        w.want_picture();
                        w.render();
                    }
                    Act::None
                }
                _ => Act::None,
            },
            // (the mouse let go elsewhere: no handle stays held)
            Ev::ResignKey => {
                w.moving = None;
                w.view.drag = None;
                Act::None
            }
            _ => Act::None,
        }
    });
    match act {
        Act::None => {}
        Act::Close | Act::Saved => close(),
    }
}

/// For the tests: whether the film plays, and where it is.
pub fn test_playing() -> Option<u64> {
    WIN.with(|c| c.borrow().as_ref().and_then(|w| w.view.playing))
}

/// For the tests: the window's state (the clip, the handles, what it says, whether it shows a
/// picture).
/// For the tests: the moments the end handle may stand on.
pub fn test_ends() -> Vec<u64> {
    WIN.with(|c| c.borrow().as_ref().map(|w| w.view.ends.clone()).unwrap_or_default())
}

pub fn test_state() -> Option<(Clip, u64, u64, String, bool, State)> {
    WIN.with(|c| c.borrow().as_ref().map(|w| (w.view.clip.clone(), w.view.start_ms, w.view.end_ms, w.view.says(), w.pic.is_some(), w.view.state.clone())))
}

/// For the tests: which handle is active, the moment the window shows, and the moment of
/// the picture it has.
pub fn test_shown() -> Option<(Item, u64, Option<u64>)> {
    WIN.with(|c| c.borrow().as_ref().map(|w| (w.view.active, w.view.shown_ms(), w.pic.as_ref().map(|(at, _)| *at))))
}

/// For the tests: the handles put on these stops, as the mouse or the keys would.
pub fn test_set(start: u64, end: u64) {
    WIN.with(|c| {
        if let Some(w) = c.borrow_mut().as_mut() {
            w.view.set(Item::End, end);
            w.view.set(Item::Start, start);
            w.want_picture();
            w.render();
        }
    });
}

/// For the tests: a key pressed in the window (its code).
pub fn test_key(code: u16) {
    event(Ev::Key(super::surface::KeyEv { code, chars: String::new(), plain: String::new(), cmd: false, shift: false, ctrl: false, opt: false }));
}

/// For the tests: the window as drawn, as a PNG at `path`.
pub fn test_save(path: &Path) {
    WIN.with(|c| {
        if let Some(w) = c.borrow().as_ref() {
            let mut px = w.surface.buf.clone();
            for p in px.chunks_exact_mut(4) {
                let a = p[3] as u32;
                for ch in &mut p[..3] {
                    *ch = (*ch as u32 + (255 - a)).min(255) as u8;
                }
                p[3] = 255;
            }
            let img = Image { w: w.surface.w as u32, h: w.surface.h as u32, px };
            let _ = std::fs::write(path, crate::output::encode_png(&img).unwrap_or_default());
        }
    });
}

/// The first picture of a recording (for its card), or None when it cannot be read.
pub fn first_frame(path: &Path) -> Option<Image> {
    if trim::is_gif(path) {
        trim::gif_frame(path, 0)
    } else {
        mp4_frame(path, 0)
    }
}

/// For the tests: the picture of an MP4 or a GIF at `ms`, as the window reads it.
pub fn test_frame(path: &Path, ms: u64) -> Option<Image> {
    if trim::is_gif(path) {
        trim::gif_frame(path, ms)
    } else {
        mp4_frame(path, ms)
    }
}

/// For the tests: an MP4 or a GIF read as the window reads it.
pub fn test_clip(path: &Path) -> Option<Clip> {
    if trim::is_gif(path) {
        trim::gif_clip(path)
    } else {
        mp4_clip(path).map(|(c, ..)| c)
    }
}
