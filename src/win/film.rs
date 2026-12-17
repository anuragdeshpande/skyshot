//! Reading and cutting an MP4 with Media Foundation, for trimming a recording (trim.rs): how
//! long it is and where its key frames are, its picture at a moment, and a part of it written
//! into a new file with its frames as they are (nothing is decoded and encoded again). Every
//! function here is called on a thread of its own, never on the one that owns the windows.

use crate::output::Image;
use crate::trim::Clip;
use std::path::Path;
use windows::core::{Result, GUID, HSTRING, PROPVARIANT};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const END: u32 = MF_SOURCE_READERF_ENDOFSTREAM.0 as u32;
/// Media Foundation counts time in units of 100 nanoseconds.
const MS: i64 = 10_000;

/// Runs `f` with Media Foundation started on this thread.
fn with_mf<T>(f: impl FnOnce() -> Result<T>) -> Option<T> {
    unsafe {
        // (a thread that already has COM in another mode keeps it; then it is not let go here)
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let r = match MFStartup(MF_VERSION, MFSTARTUP_FULL) {
            Ok(()) => {
                let r = f();
                let _ = MFShutdown();
                r.ok()
            }
            Err(_) => None,
        };
        if com {
            CoUninitialize();
        }
        r
    }
}

/// A reader of the film's picture track: its samples as they are in the file, or (`decode`)
/// as pictures.
unsafe fn reader(path: &Path, decode: bool) -> Result<IMFSourceReader> {
    let url = HSTRING::from(path.as_os_str());
    let r = if decode {
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.ok_or_else(windows::core::Error::from_win32)?;
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        MFCreateSourceReaderFromURL(&url, &attrs)?
    } else {
        MFCreateSourceReaderFromURL(&url, None::<&IMFAttributes>)?
    };
    r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
    r.SetStreamSelection(VIDEO, true)?;
    Ok(r)
}

const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

/// A reader of the film's sound track as it is in the file; None when it has no sound.
unsafe fn sound_reader(path: &Path) -> Option<IMFSourceReader> {
    let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None::<&IMFAttributes>).ok()?;
    r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).ok()?;
    r.SetStreamSelection(AUDIO, true).ok()?;
    r.GetNativeMediaType(AUDIO, 0).ok()?;
    Some(r)
}

/// The next sample of the picture track and its time; None at the end.
unsafe fn next(r: &IMFSourceReader) -> Result<Option<(i64, IMFSample)>> {
    loop {
        let (mut flags, mut ts, mut sample) = (0u32, 0i64, None);
        r.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
        if let Some(s) = sample {
            return Ok(Some((ts, s)));
        }
        if flags & END != 0 {
            return Ok(None);
        }
        // (a sample that is none without the end: a gap in the stream; the next is asked for)
    }
}

unsafe fn seek(r: &IMFSourceReader, at: i64) -> Result<()> {
    r.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(at.max(0)))
}

/// The film's length and size, and where its key frames are. None when it cannot be read.
pub fn clip(path: &Path) -> Option<Clip> {
    clip_frames(path).map(|(c, _)| c)
}

/// The same, with where each of the film's pictures begins (in milliseconds): a film can be
/// cut to end after any of them.
pub fn clip_frames(path: &Path) -> Option<(Clip, Vec<u64>)> {
    with_mf(|| unsafe {
        let r = reader(path, false)?;
        let size = r.GetNativeMediaType(VIDEO, 0)?.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (mut base, mut end, mut keys, mut frames) = (None, 0i64, Vec::new(), Vec::new());
        while let Some((ts, s)) = next(&r)? {
            let base = *base.get_or_insert(ts);
            frames.push(((ts - base) / MS).max(0) as u64);
            if s.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0 {
                keys.push(((ts - base) / MS).max(0) as u64);
            }
            end = end.max(ts - base + s.GetSampleDuration().unwrap_or(0).max(0));
        }
        if keys.is_empty() || end <= 0 {
            return Err(windows::core::Error::from_win32());
        }
        keys.dedup();
        frames.sort_unstable();
        frames.dedup();
        Ok((Clip { len_ms: (end / MS) as u64, w: (size >> 32) as u32, h: size as u32, keys }, frames))
    })
}

/// A sample of pictures turned into an Image (RGB32 rows, `stride` bytes apart, bottom row
/// first when it is below nothing).
unsafe fn image_of(sample: &IMFSample, w: usize, h: usize, stride: i32) -> Result<Image> {
    let buf = sample.ConvertToContiguousBuffer()?;
    let (mut p, mut len) = (std::ptr::null_mut::<u8>(), 0u32);
    buf.Lock(&mut p, None, Some(&mut len))?;
    let row = stride.unsigned_abs() as usize;
    let ok = !p.is_null() && w > 0 && h > 0 && row >= w * 4 && len as usize >= row * h;
    let mut px = vec![0u8; w * h * 4];
    if ok {
        let src = std::slice::from_raw_parts(p, len as usize);
        for y in 0..h {
            let from = if stride < 0 { h - 1 - y } else { y } * row;
            px[y * w * 4..(y + 1) * w * 4].copy_from_slice(&src[from..from + w * 4]);
        }
        for a in px.iter_mut().skip(3).step_by(4) {
            *a = 255;
        }
    }
    let _ = buf.Unlock();
    if !ok {
        return Err(windows::core::Error::from_win32());
    }
    Ok(Image { w: w as u32, h: h as u32, px })
}

/// Plays the film from `start_ms` to `end_ms`: each of its pictures in that part with the
/// moment it begins, at its own time. Stops when `stop` is set, or when `each` says false.
pub fn play(path: &Path, start_ms: u64, end_ms: u64, stop: &std::sync::atomic::AtomicBool, mut each: impl FnMut(u64, Image) -> bool) {
    use std::sync::atomic::Ordering;
    let _ = with_mf(|| unsafe {
        let base = match next(&reader(path, false)?)? {
            Some((ts, _)) => ts,
            None => return Ok(()),
        };
        let r = reader(path, true)?;
        let want = MFCreateMediaType()?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        r.SetCurrentMediaType(VIDEO, None, &want)?;
        let got = r.GetCurrentMediaType(VIDEO)?;
        let size = got.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = ((size >> 32) as usize, (size & 0xffff_ffff) as usize);
        let stride = got.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|v| v as i32).unwrap_or((w * 4) as i32);
        seek(&r, base + start_ms as i64 * MS)?;
        let t0 = std::time::Instant::now();
        while let Some((ts, sample)) = next(&r)? {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let at = ((ts - base) / MS).max(0) as u64;
            if at < start_ms {
                continue;
            }
            if at >= end_ms {
                break;
            }
            let due = std::time::Duration::from_millis(at - start_ms);
            if let Some(wait) = due.checked_sub(t0.elapsed()) {
                std::thread::sleep(wait);
            }
            // (a picture the window would show too late is skipped, so that it keeps time)
            if t0.elapsed() > due + std::time::Duration::from_millis(120) {
                continue;
            }
            if !each(at, image_of(&sample, w, h, stride)?) {
                break;
            }
        }
        Ok(())
    });
}

/// The film's picture at `ms` from its beginning.
pub fn frame(path: &Path, ms: u64) -> Option<Image> {
    with_mf(|| unsafe {
        // (where the film's first sample stands in its own time)
        let base = match next(&reader(path, false)?)? {
            Some((ts, _)) => ts,
            None => return Err(windows::core::Error::from_win32()),
        };
        let r = reader(path, true)?;
        let want = MFCreateMediaType()?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        r.SetCurrentMediaType(VIDEO, None, &want)?;
        let got = r.GetCurrentMediaType(VIDEO)?;
        let size = got.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = ((size >> 32) as usize, (size & 0xffff_ffff) as usize);
        // (the rows' order and length: a stride below nothing means the bottom row first)
        let stride = got.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|v| v as i32).unwrap_or((w * 4) as i32);
        let target = base + ms as i64 * MS;
        seek(&r, target)?;
        // The last picture that begins at or before the moment (the reader starts at the key
        // frame before it and the pictures up to it are read through).
        let mut shown: Option<IMFSample> = None;
        while let Some((ts, s)) = next(&r)? {
            if ts > target && shown.is_some() {
                break;
            }
            shown = Some(s);
            if ts >= target {
                break;
            }
        }
        let sample = shown.ok_or_else(windows::core::Error::from_win32)?;
        image_of(&sample, w, h, stride)
    })
}

/// Writes the part of the film from `start_ms` to `end_ms` (both where `clip` said a cut may
/// fall) into a new file, its frames as they are. False when it could not be done; then no
/// file is left. A file that already has the name is somebody's and is left alone.
pub fn cut(from: &Path, to: &Path, start_ms: u64, end_ms: u64) -> bool {
    // (the name is taken first, by making the file: only then is it written over)
    if std::fs::OpenOptions::new().write(true).create_new(true).open(to).is_err() {
        return false;
    }
    let done = with_mf(|| unsafe {
        let r = reader(from, false)?;
        let native = r.GetNativeMediaType(VIDEO, 0)?;
        let base = match next(&r)? {
            Some((ts, _)) => ts,
            None => return Err(windows::core::Error::from_win32()),
        };
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.ok_or_else(windows::core::Error::from_win32)?;
        attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(to.as_os_str()), None, &attrs)?;
        let stream = writer.AddStream(&native)?;
        // (the same kind going in as coming out: the writer passes the frames on untouched)
        writer.SetInputMediaType(stream, &native, None)?;
        // The sound, when the film has it: passed on untouched as well, for the same part.
        let sound = sound_reader(from).and_then(|a| {
            let kind = a.GetNativeMediaType(AUDIO, 0).ok()?;
            let s = writer.AddStream(&kind).ok()?;
            writer.SetInputMediaType(s, &kind, None).ok()?;
            Some((a, s))
        });
        writer.BeginWriting()?;
        seek(&r, base + start_ms as i64 * MS)?;
        let (mut first, mut kept) = (None, 0u32);
        while let Some((ts, s)) = next(&r)? {
            let at = ((ts - base) / MS).max(0) as u64;
            if at < start_ms {
                continue;
            }
            if at >= end_ms {
                break;
            }
            // (the film begins with a key frame, or it cannot be shown)
            if kept == 0 && s.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) == 0 {
                continue;
            }
            let first = *first.get_or_insert(ts);
            s.SetSampleTime(ts - first)?;
            writer.WriteSample(stream, &s)?;
            kept += 1;
        }
        if kept == 0 {
            return Err(windows::core::Error::from_win32());
        }
        if let (Some((a, s)), Some(first)) = (sound, first) {
            let end = base + end_ms as i64 * MS;
            seek(&a, first)?;
            loop {
                let (mut flags, mut ts, mut sample) = (0u32, 0i64, None);
                a.ReadSample(AUDIO, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                let Some(smp) = sample else {
                    if flags & END != 0 {
                        break;
                    }
                    continue;
                };
                if ts >= end {
                    break;
                }
                if ts < first {
                    continue;
                }
                smp.SetSampleTime(ts - first)?;
                writer.WriteSample(s, &smp)?;
            }
        }
        writer.Finalize()
    })
    .is_some();
    // (and it must read back as a film: a file that does not is not handed over)
    let good = done && clip(to).map(|c| c.len_ms > 0).unwrap_or(false);
    if !good {
        let _ = std::fs::remove_file(to);
    }
    good
}

/// Tests: the film's sound, its first channel, decoded (-1 to 1), and its rate.
#[cfg(test)]
pub fn sound_samples(path: &Path) -> Option<(Vec<f32>, u32)> {
    with_mf(|| unsafe {
        let url = HSTRING::from(path.as_os_str());
        let a = MFCreateSourceReaderFromURL(&url, None::<&IMFAttributes>)?;
        a.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        a.SetStreamSelection(AUDIO, true)?;
        let pcm = MFCreateMediaType()?;
        pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        a.SetCurrentMediaType(AUDIO, None, &pcm)?;
        let got = a.GetCurrentMediaType(AUDIO)?;
        let (rate, ch) = (got.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?, got.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? as usize);
        let mut out = Vec::new();
        loop {
            let (mut flags, mut sample) = (0u32, None);
            a.ReadSample(AUDIO, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            let Some(s) = sample else {
                if flags & END != 0 {
                    break;
                }
                continue;
            };
            let buf = s.ConvertToContiguousBuffer()?;
            let (mut p, mut n) = (std::ptr::null_mut(), 0u32);
            buf.Lock(&mut p, None, Some(&mut n))?;
            out.extend(std::slice::from_raw_parts(p as *const i16, n as usize / 2).chunks(ch).map(|f| f[0] as f32 / 32767.0));
            buf.Unlock()?;
        }
        Ok((out, rate))
    })
}

/// Tests: when the picture turns white (ms from the film's start, the centre pixel's change)
/// and when the sound begins after a silence (ms, louder than 0.1 after 50 ms below it), for
/// checking that a recording's sound stays with its picture (see audio::fake_flash).
#[cfg(test)]
pub fn flashes_and_beeps(path: &Path) -> Option<(Vec<i64>, Vec<i64>)> {
    with_mf(|| unsafe {
        // The picture.
        let r = reader(path, true)?;
        let want = MFCreateMediaType()?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        r.SetCurrentMediaType(VIDEO, None, &want)?;
        let got = r.GetCurrentMediaType(VIDEO)?;
        let size = got.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = ((size >> 32) as usize, (size & 0xffff_ffff) as usize);
        let stride = got.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|v| v as i32).unwrap_or((w * 4) as i32);
        let (mut flashes, mut was) = (Vec::new(), false);
        while let Some((ts, sample)) = next(&r)? {
            let img = image_of(&sample, w, h, stride)?;
            let c = img.px[(h / 2 * w + w / 2) * 4] > 128;
            if c && !was {
                flashes.push(ts / MS);
            }
            was = c;
        }
        // The sound, decoded to 16-bit PCM.
        let url = HSTRING::from(path.as_os_str());
        let a = MFCreateSourceReaderFromURL(&url, None::<&IMFAttributes>)?;
        a.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        a.SetStreamSelection(AUDIO, true)?;
        let pcm = MFCreateMediaType()?;
        pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        a.SetCurrentMediaType(AUDIO, None, &pcm)?;
        let got = a.GetCurrentMediaType(AUDIO)?;
        let (rate, ch) = (got.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? as i64, got.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? as usize);
        let (mut beeps, mut quiet) = (Vec::new(), i64::MAX);
        loop {
            let (mut flags, mut ts, mut sample) = (0u32, 0i64, None);
            a.ReadSample(AUDIO, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
            let Some(s) = sample else {
                if flags & END != 0 {
                    break;
                }
                continue;
            };
            let buf = s.ConvertToContiguousBuffer()?;
            let (mut p, mut n) = (std::ptr::null_mut(), 0u32);
            buf.Lock(&mut p, None, Some(&mut n))?;
            let v = std::slice::from_raw_parts(p as *const i16, n as usize / 2);
            for (i, f) in v.chunks(ch).enumerate() {
                let loud = (f[0] as f32 / 32767.0).abs() > 0.1;
                let at_ms = ts / MS + i as i64 * 1000 / rate;
                if loud {
                    if quiet != i64::MAX && at_ms - quiet >= 50 {
                        beeps.push(at_ms);
                    } else if quiet == i64::MAX && beeps.is_empty() {
                        beeps.push(at_ms);
                    }
                    quiet = i64::MIN;
                } else if quiet == i64::MIN || quiet == i64::MAX {
                    quiet = at_ms;
                }
            }
            buf.Unlock()?;
        }
        Ok((flashes, beeps))
    })
}
