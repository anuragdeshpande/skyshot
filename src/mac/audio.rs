//! Sound in recordings (Mac): what the computer plays and the microphone, both from
//! ScreenCaptureKit (the stream that films the screen hears them too), mixed into one AAC
//! track of the MP4. As on Windows (win/audio.rs): every packet carries the moment it was
//! heard, on the same clock as the picture's frames (the host clock), and is placed on the
//! film's own timeline at that moment (`Mix::place`). So a source that gives nothing leaves
//! silence, what comes too late for the part already written is dropped, two sources add up,
//! and the time of a pause is cut out of the sound as it is out of the picture (rec.rs
//! `Shared::film_at`).

use super::ffi::{CFRelease, CMSampleBuffer, CMTime, Ref};
use std::collections::VecDeque;
use std::ffi::c_void;

/// The film's sound: 48 kHz, two channels.
pub const RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
/// How long a part of the timeline stays open for packets still on their way: what is older is
/// written out (a microphone's packets come a little later than the computer's).
pub const OPEN_S: f64 = 0.3;

/// How far (samples) a packet's own moment may be from the end of the one before from the same
/// source and still be joined straight on to it: 20 ms. As on Windows (win/audio.rs `JOIN`):
/// the moments jitter a little, and packets each placed by its own overlap or leave gaps of a
/// few samples, heard as crackling. Further off (a silence, a drift that far), the packet goes
/// by its own moment again.
pub const JOIN: i64 = RATE as i64 / 50;

/// Where a packet of `len` samples goes whose own moment falls on `at`: straight after the one
/// before (`next`, where that one ended) when it is within `JOIN` of it, else at `at`. `next`
/// becomes where this one ends.
pub fn join(next: &mut Option<i64>, at: i64, len: i64) -> i64 {
    let at = match *next {
        Some(n) if (at - n).abs() <= JOIN => n,
        _ => at,
    };
    *next = Some(at + len);
    at
}

/// The sound of a film still being made: two channels interleaved, from `start` (in samples
/// on the film's timeline: what is before it is written) on.
#[derive(Default)]
pub struct Mix {
    start: i64,
    buf: VecDeque<f32>,
    /// The end of the latest packet placed (samples).
    pub latest: i64,
}

impl Mix {
    /// Adds a packet heard at `pos` (samples on the film's timeline), two channels
    /// interleaved, to whatever is there. What falls before `start` came too late: dropped.
    pub fn place(&mut self, pos: i64, samples: &[f32]) {
        let n = (samples.len() / CHANNELS) as i64;
        if n == 0 {
            return;
        }
        self.latest = self.latest.max(pos + n);
        let first = (self.start - pos).max(0);
        if first >= n {
            return;
        }
        let need = ((pos + n - self.start) as usize) * CHANNELS;
        if self.buf.len() < need {
            self.buf.resize(need, 0.0);
        }
        for f in first..n {
            let at = ((pos + f - self.start) as usize) * CHANNELS;
            for c in 0..CHANNELS {
                self.buf[at + c] += samples[f as usize * CHANNELS + c];
            }
        }
    }

    /// Takes the sound up to `upto` (samples) out to be written: where it was, and the samples
    /// (silence where nothing was heard). None when there is nothing to take.
    pub fn take(&mut self, upto: i64) -> Option<(i64, Vec<f32>)> {
        if upto <= self.start {
            return None;
        }
        let n = ((upto - self.start) as usize) * CHANNELS;
        if self.buf.len() < n {
            self.buf.resize(n, 0.0);
        }
        let out: Vec<f32> = self.buf.drain(..n).map(|v| v.clamp(-1.0, 1.0)).collect();
        let at = self.start;
        self.start = upto;
        Some((at, out))
    }

    /// Where the written part ends (samples).
    pub fn written(&self) -> i64 {
        self.start
    }
}

/// Samples of `channels` channels at `rate` (interleaved), made two channels at `RATE`: one
/// channel goes to both, more than two keep the first two; another rate is met by drawing
/// straight lines between its samples.
pub fn to_film(samples: &[f32], channels: usize, rate: f64) -> Vec<f32> {
    if channels == 0 || samples.is_empty() || rate <= 0.0 {
        return Vec::new();
    }
    let frames = samples.len() / channels;
    let at = |f: usize, c: usize| samples[f * channels + c.min(channels - 1)];
    if (rate - RATE as f64).abs() < 0.5 {
        let mut out = Vec::with_capacity(frames * CHANNELS);
        for f in 0..frames {
            for c in 0..CHANNELS {
                out.push(at(f, c));
            }
        }
        return out;
    }
    let n = ((frames as f64) * RATE as f64 / rate).round() as usize;
    let mut out = Vec::with_capacity(n * CHANNELS);
    for i in 0..n {
        let src = i as f64 * rate / RATE as f64;
        let f = (src.floor() as usize).min(frames - 1);
        let g = (f + 1).min(frames - 1);
        let t = (src - f as f64) as f32;
        for c in 0..CHANNELS {
            out.push(at(f, c) * (1.0 - t) + at(g, c) * t);
        }
    }
    out
}

/// Core Audio's description of a stream of samples.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Asbd {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioBuffer {
    channels: u32,
    bytes: u32,
    data: *mut c_void,
}

/// An AudioBufferList with room for 8 buffers.
#[repr(C)]
struct BufferList {
    count: u32,
    buffers: [AudioBuffer; 8],
}

const FLAG_FLOAT: u32 = 1;
const FLAG_SIGNED: u32 = 4;
const FLAG_PACKED: u32 = 8;
const FLAG_NON_INTERLEAVED: u32 = 32;

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMSampleBufferGetPresentationTimeStamp(b: *mut CMSampleBuffer) -> CMTime;
    fn CMSampleBufferGetFormatDescription(b: *mut CMSampleBuffer) -> Ref;
    fn CMSampleBufferGetNumSamples(b: *mut CMSampleBuffer) -> isize;
    fn CMAudioFormatDescriptionGetStreamBasicDescription(d: Ref) -> *const Asbd;
    fn CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(b: *mut CMSampleBuffer, size_needed: *mut usize, list: *mut BufferList, size: usize, a: Ref, b2: Ref, flags: u32, block: *mut Ref) -> i32;
    fn CMAudioFormatDescriptionCreate(a: Ref, asbd: *const Asbd, layout_size: usize, layout: *const c_void, magic_size: usize, magic: *const c_void, ext: Ref, out: *mut Ref) -> i32;
    fn CMBlockBufferCreateWithMemoryBlock(a: Ref, mem: *mut c_void, len: usize, block_alloc: Ref, custom: *const c_void, offset: usize, data_len: usize, flags: u32, out: *mut Ref) -> i32;
    fn CMBlockBufferReplaceDataBytes(src: *const c_void, dest: Ref, offset: usize, len: usize) -> i32;
    fn CMAudioSampleBufferCreateReadyWithPacketDescriptions(a: Ref, data: Ref, fmt: Ref, n: isize, pts: CMTime, packets: *const c_void, out: *mut Ref) -> i32;
    fn CMClockGetHostTimeClock() -> Ref;
    fn CMClockGetTime(clock: Ref) -> CMTime;
}

/// Seconds of a time of Core Media; None when it is not a valid time.
pub fn secs(t: CMTime) -> Option<f64> {
    (t.flags & 1 != 0 && t.timescale > 0).then(|| t.value as f64 / t.timescale as f64)
}

/// The host clock now (seconds): the clock ScreenCaptureKit stamps its frames and sound with.
pub fn host_now() -> f64 {
    unsafe { secs(CMClockGetTime(CMClockGetHostTimeClock())).unwrap_or(0.0) }
}

/// When a buffer of the stream was taken (seconds on the host clock).
pub unsafe fn heard_at(buf: *mut CMSampleBuffer) -> Option<f64> {
    secs(CMSampleBufferGetPresentationTimeStamp(buf))
}

/// The samples of a buffer of sound, made two channels at `RATE` (float, interleaved). None
/// for what is not linear PCM of 16-bit integers or 32-bit floats.
pub unsafe fn samples_of(buf: *mut CMSampleBuffer) -> Option<Vec<f32>> {
    let desc = CMSampleBufferGetFormatDescription(buf);
    if desc.is_null() {
        return None;
    }
    let asbd = *CMAudioFormatDescriptionGetStreamBasicDescription(desc).as_ref()?;
    if asbd.format_id != u32::from_be_bytes(*b"lpcm") || asbd.channels_per_frame == 0 {
        return None;
    }
    let float = asbd.format_flags & FLAG_FLOAT != 0 && asbd.bits_per_channel == 32;
    let int16 = asbd.format_flags & FLAG_SIGNED != 0 && asbd.bits_per_channel == 16;
    if !float && !int16 {
        return None;
    }
    let frames = CMSampleBufferGetNumSamples(buf).max(0) as usize;
    // (asked first how large the list must be: exactly that, or it is refused)
    let mut need = 0usize;
    let mut block: Ref = std::ptr::null();
    CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(buf, &mut need, std::ptr::null_mut(), 0, std::ptr::null(), std::ptr::null(), 0, std::ptr::null_mut());
    if need == 0 || need > std::mem::size_of::<BufferList>() {
        return None;
    }
    let mut list = BufferList { count: 0, buffers: [AudioBuffer { channels: 0, bytes: 0, data: std::ptr::null_mut() }; 8] };
    let err = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(buf, std::ptr::null_mut(), &mut list, need, std::ptr::null(), std::ptr::null(), 0, &mut block);
    if err != 0 {
        return None;
    }
    let ch = asbd.channels_per_frame as usize;
    let planar = asbd.format_flags & FLAG_NON_INTERLEAVED != 0;
    let read = |b: &AudioBuffer, i: usize| -> f32 {
        if float {
            *(b.data as *const f32).add(i)
        } else {
            *(b.data as *const i16).add(i) as f32 / 32768.0
        }
    };
    let width = if float { 4 } else { 2 };
    let mut inter = vec![0f32; frames * ch];
    let count = (list.count as usize).min(8);
    if planar {
        for c in 0..ch.min(count) {
            let b = &list.buffers[c];
            let n = (b.bytes as usize / width).min(frames);
            if b.data.is_null() {
                continue;
            }
            for f in 0..n {
                inter[f * ch + c] = read(b, f);
            }
        }
    } else if count > 0 && !list.buffers[0].data.is_null() {
        let b = &list.buffers[0];
        let n = (b.bytes as usize / width).min(frames * ch);
        for i in 0..n {
            inter[i] = read(b, i);
        }
    }
    if !block.is_null() {
        CFRelease(block);
    }
    Some(to_film(&inter, ch, asbd.sample_rate))
}

/// For the tests: what a buffer of sound says of itself.
pub unsafe fn describe(buf: *mut CMSampleBuffer) -> String {
    let desc = CMSampleBufferGetFormatDescription(buf);
    let Some(a) = (!desc.is_null()).then(|| CMAudioFormatDescriptionGetStreamBasicDescription(desc)).and_then(|p| p.as_ref().copied()) else { return "no format".into() };
    let mut need = 0usize;
    CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(buf, &mut need, std::ptr::null_mut(), 0, std::ptr::null(), std::ptr::null(), 0, std::ptr::null_mut());
    let mut list = BufferList { count: 0, buffers: [AudioBuffer { channels: 0, bytes: 0, data: std::ptr::null_mut() }; 8] };
    let mut block: Ref = std::ptr::null();
    let err = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(buf, std::ptr::null_mut(), &mut list, need.min(std::mem::size_of::<BufferList>()), std::ptr::null(), std::ptr::null(), 0, &mut block);
    if !block.is_null() {
        CFRelease(block);
    }
    format!("{} Hz, {:?}, flags {:#x}, {} bits, {} ch, {} frames; the list ({need} bytes): error {err}, {} buffers, first {} bytes", a.sample_rate, String::from_utf8_lossy(&a.format_id.to_be_bytes()), a.format_flags, a.bits_per_channel, a.channels_per_frame, CMSampleBufferGetNumSamples(buf), list.count, list.buffers[0].bytes)
}

/// The format of what is handed to the encoder: two channels of 32-bit floats, interleaved,
/// at `RATE` (made once; never let go).
pub fn film_format() -> Option<Ref> {
    static FORMAT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let p = *FORMAT.get_or_init(|| unsafe {
        let asbd = Asbd {
            sample_rate: RATE as f64,
            format_id: u32::from_be_bytes(*b"lpcm"),
            format_flags: FLAG_FLOAT | FLAG_PACKED,
            bytes_per_packet: 4 * CHANNELS as u32,
            frames_per_packet: 1,
            bytes_per_frame: 4 * CHANNELS as u32,
            channels_per_frame: CHANNELS as u32,
            bits_per_channel: 32,
            reserved: 0,
        };
        let mut out: Ref = std::ptr::null();
        if CMAudioFormatDescriptionCreate(std::ptr::null(), &asbd, 0, std::ptr::null(), 0, std::ptr::null(), std::ptr::null(), &mut out) == 0 {
            out as usize
        } else {
            0
        }
    });
    (p != 0).then_some(p as Ref)
}

/// A buffer for the encoder holding `samples` (two channels interleaved), at `at` samples on
/// the film's timeline. The caller lets it go (`CFRelease`).
pub unsafe fn film_buffer(at: i64, samples: &[f32]) -> Option<Ref> {
    let fmt = film_format()?;
    let len = std::mem::size_of_val(samples);
    if len == 0 {
        return None;
    }
    let mut block: Ref = std::ptr::null();
    // (kCMBlockBufferAssureMemoryNowFlag: the memory is there at once)
    if CMBlockBufferCreateWithMemoryBlock(std::ptr::null(), std::ptr::null_mut(), len, std::ptr::null(), std::ptr::null(), 0, len, 1, &mut block) != 0 || block.is_null() {
        return None;
    }
    if CMBlockBufferReplaceDataBytes(samples.as_ptr() as *const c_void, block, 0, len) != 0 {
        CFRelease(block);
        return None;
    }
    let pts = CMTime { value: at, timescale: RATE as i32, flags: 1, epoch: 0 };
    let mut out: Ref = std::ptr::null();
    let err = CMAudioSampleBufferCreateReadyWithPacketDescriptions(std::ptr::null(), block, fmt, (samples.len() / CHANNELS) as isize, pts, std::ptr::null(), &mut out);
    CFRelease(block);
    (err == 0 && !out.is_null()).then_some(out)
}

/// Asks macOS for the microphone, if it has not been asked yet (its own question; nothing when
/// it was answered before).
pub fn ask_microphone() {
    use objc2::{class, msg_send};
    unsafe {
        let media = objc2_foundation::NSString::from_str("soun");
        // (0: not asked yet)
        let status: isize = msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: &*media];
        if status == 0 {
            let done = block2::RcBlock::new(|_granted: objc2::runtime::Bool| {});
            let _: () = msg_send![class!(AVCaptureDevice), requestAccessForMediaType: &*media, completionHandler: &*done];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize, v: f32) -> Vec<f32> {
        vec![v; n * CHANNELS]
    }

    #[test]
    fn silence_where_nothing_was_heard() {
        let mut m = Mix::default();
        m.place(10, &tone(5, 0.5));
        let (at, out) = m.take(20).unwrap();
        assert_eq!(at, 0);
        assert_eq!(out.len(), 20 * CHANNELS);
        assert!(out[..10 * CHANNELS].iter().all(|v| *v == 0.0));
        assert!(out[10 * CHANNELS..15 * CHANNELS].iter().all(|v| *v == 0.5));
        assert!(out[15 * CHANNELS..].iter().all(|v| *v == 0.0));
        assert_eq!((m.written(), m.latest), (20, 15));
    }

    #[test]
    fn what_came_too_late_is_dropped_and_two_sources_add_up() {
        let mut m = Mix::default();
        m.take(10);
        // (half of it before the written part: only the rest counts)
        m.place(5, &tone(10, 0.25));
        m.place(12, &tone(4, 0.25));
        m.place(30, &tone(1, 0.9)); // (from a later moment: waits)
        let (at, out) = m.take(20).unwrap();
        assert_eq!(at, 10);
        assert_eq!(out[0], 0.25); // (10: only the first)
        assert_eq!(out[2 * CHANNELS], 0.5); // (12: both)
        assert_eq!(out[6 * CHANNELS], 0.0); // (16: neither)
        let (_, rest) = m.take(31).unwrap();
        assert_eq!(rest[10 * CHANNELS], 0.9);
        // (loud sources together are clipped, not wrapped)
        m.place(31, &tone(2, 0.8));
        m.place(31, &tone(2, 0.8));
        assert_eq!(m.take(33).unwrap().1[0], 1.0);
        assert!(m.take(33).is_none());
    }

    #[test]
    fn packets_whose_moments_jitter_join_without_gaps_or_overlaps() {
        let mut next = None;
        let mut m = Mix::default();
        let jitter = [0i64, 37, -41, 12, -48, 29, 0, -5, 44, -30];
        for (k, j) in jitter.iter().enumerate() {
            let at = join(&mut next, k as i64 * 480 + j, 480);
            assert_eq!(at, k as i64 * 480, "packet {k}");
            m.place(at, &tone(480, 0.25));
        }
        assert!(m.take(4800).unwrap().1.iter().all(|v| (*v - 0.25).abs() < 1e-6), "a gap or an overlap");
        // (far from where the last ended, after a silence: its own moment)
        assert_eq!(join(&mut next, 4800 + 9600, 480), 4800 + 9600);
        assert_eq!(join(&mut next, 4800 + 9600 + 480 + 10, 480), 4800 + 9600 + 480);
    }

    #[test]
    fn one_channel_and_another_rate_become_the_films() {
        assert_eq!(to_film(&[0.1, 0.2], 1, 48_000.0), vec![0.1, 0.1, 0.2, 0.2]);
        assert_eq!(to_film(&[0.1, 0.2, 0.3, 0.9, 0.9, 0.9], 3, 48_000.0), vec![0.1, 0.2, 0.9, 0.9]);
        // (24 kHz: twice as many samples, the new ones half way between)
        let up = to_film(&[0.0, 0.0, 1.0, 1.0], 2, 24_000.0);
        assert_eq!(up.len(), 4 * CHANNELS);
        assert_eq!(up[CHANNELS], 0.5);
        let down = to_film(&vec![0.3; 441 * 2], 2, 44_100.0);
        assert_eq!(down.len(), 480 * CHANNELS);
    }
}
