//! Sound in recordings (Windows): what the computer plays (WASAPI loopback) and the microphone.
//! Each is captured on a thread of its own as 48 kHz stereo float, every packet with the moment
//! it was heard (the same performance counter the film's clock is read from). The recorder
//! places the packets on the film's own timeline (`place`), so the sound stays with the picture
//! whatever the devices do: a source that is silent (loopback gives nothing while nothing
//! plays), starts late or runs a little fast or slow is still where it belongs, and the time of
//! a pause is cut out of the sound as it is out of the picture.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The film's sound: 48 kHz, two channels.
pub const RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;

/// The two sources, in this order wherever both are counted: what the computer plays, and the
/// microphone.
pub const SYSTEM: usize = 0;
pub const MIC: usize = 1;

/// What a recording's control shows of each source (how loud, muted or not) is kept by the
/// control itself, the same on every system: `ui::recpill::SOUNDS`.
use crate::ui::recpill::SOUNDS;

/// A packet of sound as it was heard: when (100 ns units of the performance counter) and its
/// samples, two channels interleaved.
pub struct Packet {
    pub at: u64,
    pub samples: Vec<f32>,
}

/// A packet placed on the film's timeline: the frame it begins at (may be before the film).
pub struct Piece {
    pub at: i64,
    pub samples: Vec<f32>,
}

/// Mixes into `out` (two channels interleaved, the film's frames from `from` on) what the
/// pieces have there, `gain` times. What lies wholly before `from` came too late and is
/// dropped; a piece reaching past the end of `out` keeps its rest for the next call.
/// Returns how many frames came too late and were dropped.
pub fn place(pieces: &mut VecDeque<Piece>, from: i64, out: &mut [f32], gain: f32) -> i64 {
    let frames = (out.len() / CHANNELS) as i64;
    let end = from + frames;
    let mut keep = VecDeque::new();
    let mut late = 0;
    while let Some(p) = pieces.pop_front() {
        let len = (p.samples.len() / CHANNELS) as i64;
        if p.at + len <= from {
            late += len;
            continue; // (too late: that part of the film is written)
        }
        late += (from - p.at).max(0);
        if p.at >= end {
            keep.push_back(p);
            continue;
        }
        let a = p.at.max(from);
        let b = (p.at + len).min(end);
        if gain > 0.0 {
            for f in a..b {
                for c in 0..CHANNELS {
                    out[((f - from) as usize) * CHANNELS + c] += p.samples[((f - p.at) as usize) * CHANNELS + c] * gain;
                }
            }
        }
        if p.at + len > end {
            // (the rest of it, for the next part of the film)
            let cut = ((end - p.at) as usize) * CHANNELS;
            keep.push_back(Piece { at: end, samples: p.samples[cut..].to_vec() });
        }
    }
    *pieces = keep;
    late
}

/// How far (frames) a packet's own moment may be from the end of the one before and still be
/// joined straight on to it: 20 ms. The moments a device gives jitter by up to a millisecond or
/// so; placed each by its own, the packets overlapped or left gaps of a few samples, heard as
/// crackling. Further off (a gap in the sound, a device that drifted that far), the packet goes
/// by its own moment again.
pub const JOIN: i64 = RATE as i64 / 50;

/// Where a packet of `len` frames goes whose own moment falls on frame `at`: straight after the
/// one before (`next`, where that one ended) when it is within `JOIN` of it, else at `at`.
/// `next` becomes where this one ends.
pub fn join(next: &mut Option<i64>, at: i64, len: i64) -> i64 {
    let at = match *next {
        Some(n) if (at - n).abs() <= JOIN => n,
        _ => at,
    };
    *next = Some(at + len);
    at
}

/// The mixed sound as the encoder takes it: 16-bit, clipped.
pub fn to_i16(mix: &[f32]) -> Vec<i16> {
    mix.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16).collect()
}

/// The frame of the film a moment falls on: `at` and `t0` in 100 ns units of the performance
/// counter, `held` the time paused so far (100 ns), cut out of the film.
pub fn frame_of(at: u64, t0: u64, held: u64) -> i64 {
    let t = at as i128 - t0 as i128 - held as i128;
    (t * RATE as i128 / 10_000_000) as i64
}

/// Now, in 100 ns units of the performance counter (the units WASAPI stamps packets with).
pub fn now_100ns() -> u64 {
    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceCounter(c: *mut i64) -> i32;
        fn QueryPerformanceFrequency(f: *mut i64) -> i32;
    }
    let (mut c, mut f) = (0i64, 0i64);
    unsafe {
        QueryPerformanceCounter(&mut c);
        QueryPerformanceFrequency(&mut f);
    }
    (c as i128 * 10_000_000 / f.max(1) as i128) as u64
}

/// Tests (`SKYSHOT_REC_FAKE`): a made-up screen and sound instead of the real ones. Both flash
/// (the picture white, the sound a 1 kHz beep) for the same 100 ms every second, counted from
/// `FAKE_EPOCH`, so the film shows whether they stay together.
pub static FAKE_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Whether the made-up screen and sound flash at `at` (100 ns of the performance counter): at
/// 0.3 s past each second from `FAKE_EPOCH`, for 0.1 s.
pub fn fake_flash(at: u64) -> bool {
    let t = at.saturating_sub(FAKE_EPOCH.load(Ordering::SeqCst));
    (t + 7_000_000) % 10_000_000 < 1_000_000
}

/// The made-up sound: 10 ms packets, each coming 30 ms after it was "heard", as a device's do.
/// `SKYSHOT_REC_FAKE=tone`: a steady 440 Hz tone instead, in packets of uneven length whose
/// moments jitter by up to 1.5 ms, as a real device's do (the film must have no click in it).
fn fake(src: &Source, stop: &AtomicBool) {
    let tone = crate::test_env("SKYSHOT_REC_FAKE").as_deref() == Some("tone");
    let epoch = FAKE_EPOCH.load(Ordering::SeqCst);
    let (mut frame, mut k) = (0u64, 0u64);
    while !stop.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(5));
        loop {
            // (440 to 519 frames, a made-up but repeatable pattern)
            let frames = if tone { 440 + (k * 37 % 80) } else { 480 };
            let heard = epoch + frame * 10_000_000 / RATE as u64;
            if now_100ns() < heard + frames * 10_000_000 / RATE as u64 + 300_000 {
                break;
            }
            let mut samples = Vec::with_capacity(frames as usize * CHANNELS);
            for f in 0..frames {
                let n = frame + f;
                let v = if tone {
                    0.4 * (std::f64::consts::TAU * 440.0 * n as f64 / RATE as f64).sin() as f32
                } else if fake_flash(epoch + n * 10_000_000 / RATE as u64) {
                    0.5 * (std::f32::consts::TAU * 1000.0 * f as f32 / RATE as f32).sin()
                } else {
                    0.0
                };
                samples.extend([v, v]);
            }
            let jitter = if tone { (k * 7919 % 31) as i64 * 1_000 - 15_000 } else { 0 };
            src.packets.lock().unwrap_or_else(|e| e.into_inner()).push(Packet { at: (heard as i64 + jitter) as u64, samples });
            frame += frames;
            k += 1;
        }
    }
}

/// What a source's capture saw, for the note a recording leaves of its sound (`report`):
/// numbers only, nothing of the sound itself.
#[derive(Default, Clone, Debug)]
pub struct Seen {
    /// The device and the format it has of its own (before Windows converts it).
    pub device: String,
    pub packets: u64,
    pub frames: u64,
    /// Packets without their moment, silent ones, and ones after a gap the device reported.
    pub no_moment: u64,
    pub silent: u64,
    pub broken: u64,
    /// The sizes of the packets, smallest and largest (frames).
    pub sizes: (u64, u64),
    /// The moments of the first and the last packet (100 ns).
    pub first: u64,
    pub last: u64,
}

/// One source being captured: its packets wait here for the recorder.
pub struct Source {
    pub which: usize,
    pub packets: Mutex<Vec<Packet>>,
    /// Set when the device could not be opened or stopped giving sound.
    pub failed: AtomicBool,
    pub seen: Mutex<Seen>,
}

impl Source {
    fn new(which: usize) -> Arc<Source> {
        Arc::new(Source { which, packets: Mutex::new(Vec::new()), failed: AtomicBool::new(false), seen: Mutex::new(Seen { sizes: (u64::MAX, 0), ..Default::default() }) })
    }

    /// The packets heard so far, taken out.
    pub fn take(&self) -> Vec<Packet> {
        std::mem::take(&mut *self.packets.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// The sources of a recording, captured until `stop`.
pub struct Capture {
    pub sources: Vec<Arc<Source>>,
    stop: Arc<AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Capture {
    /// Starts capturing what is chosen: the computer's sound and/or the microphone (`mic_id`,
    /// empty for the default one). None when nothing is chosen.
    pub fn start(system: bool, mic: bool, mic_id: &str) -> Option<Capture> {
        SOUNDS.reset([system, mic]);
        if crate::test_env("SKYSHOT_REC_FAKE").is_some() {
            let stop = Arc::new(AtomicBool::new(false));
            let src = Source::new(SYSTEM);
            let (s, st) = (src.clone(), stop.clone());
            let t = std::thread::spawn(move || fake(&s, &st));
            return Some(Capture { sources: vec![src], stop, threads: vec![t] });
        }
        if !system && !mic {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let mut c = Capture { sources: Vec::new(), stop: stop.clone(), threads: Vec::new() };
        for (which, wanted) in [(SYSTEM, system), (MIC, mic)] {
            if !wanted {
                continue;
            }
            let src = Source::new(which);
            let (s, st, id) = (src.clone(), stop.clone(), mic_id.to_string());
            if let Ok(t) = std::thread::Builder::new().name("recording sound".into()).spawn(move || {
                if unsafe { capture(&s, &st, &id) }.is_err() {
                    s.failed.store(true, Ordering::SeqCst);
                }
            }) {
                c.threads.push(t);
                c.sources.push(src);
            }
        }
        Some(c)
    }

    pub fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        for t in self.threads {
            let _ = t.join();
        }
    }
}

/// A source's friendly name and id, for Settings' choice of microphone.
pub struct Device {
    pub id: String,
    pub name: String,
}

/// The microphones (and other inputs) that work now, the default first.
pub fn microphones() -> Vec<Device> {
    unsafe { list().unwrap_or_default() }
}

unsafe fn enumerator() -> windows::core::Result<windows::Win32::Media::Audio::IMMDeviceEnumerator> {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED).ok().ok();
    CoCreateInstance(&windows::Win32::Media::Audio::MMDeviceEnumerator, None, CLSCTX_ALL)
}

unsafe fn list() -> windows::core::Result<Vec<Device>> {
    use windows::Win32::Media::Audio::*;
    use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
    const FRIENDLY: PROPERTYKEY = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
    let en = enumerator()?;
    let default_id = en.GetDefaultAudioEndpoint(eCapture, eConsole).ok().and_then(|d| d.GetId().ok()).map(|p| {
        let s = p.to_string().unwrap_or_default();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        s
    });
    let all = en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
    let mut out = Vec::new();
    for i in 0..all.GetCount()? {
        let d = all.Item(i)?;
        let p = d.GetId()?;
        let id = p.to_string().unwrap_or_default();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        let name = d.OpenPropertyStore(windows::Win32::System::Com::STGM_READ).ok().and_then(|s| s.GetValue(&FRIENDLY).ok()).map(|v| v.to_string()).unwrap_or_else(|| "Microphone".into());
        out.push(Device { id, name });
    }
    // (the default first)
    if let Some(d) = default_id {
        if let Some(i) = out.iter().position(|x| x.id == d) {
            let x = out.remove(i);
            out.insert(0, x);
        }
    }
    Ok(out)
}

/// Tells the thread that asked for the computer's sound without Skyshot's own that Windows has
/// it ready (`ActivateAudioInterfaceAsync` answers on a thread of its own).
#[windows::core::implement(windows::Win32::Media::Audio::IActivateAudioInterfaceCompletionHandler, windows::Win32::System::Com::IAgileObject)]
struct Ready(std::sync::mpsc::Sender<()>);

// (agile: Windows may call it from any thread; it only sends on a channel)
impl windows::Win32::System::Com::IAgileObject_Impl for Ready_Impl {}

impl windows::Win32::Media::Audio::IActivateAudioInterfaceCompletionHandler_Impl for Ready_Impl {
    fn ActivateCompleted(&self, _op: Option<&windows::Win32::Media::Audio::IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// What the computer plays, without what Skyshot itself plays (its start chime, the countdown's
/// ticks, the shutter): Windows' process loopback, every process but this one (Windows 10 build
/// 20348 and Windows 11). None where it is not there: then all of it, Skyshot's own sounds too.
unsafe fn all_but_skyshot() -> Option<windows::Win32::Media::Audio::IAudioClient> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::*;
    let params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: std::process::id(), ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE },
        },
    };
    // (a PROPVARIANT that holds a blob, VT_BLOB, pointing at the parameters)
    #[repr(C)]
    struct Blob {
        vt: u16,
        reserved: [u16; 3],
        size: u32,
        data: *const u8,
    }
    let blob = Blob { vt: 65, reserved: [0; 3], size: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32, data: &params as *const _ as *const u8 };
    // (COM on this thread, as the activation asks)
    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    let (tx, rx) = std::sync::mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Ready(tx).into();
    let op = match ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&blob as *const Blob as *const windows::core::PROPVARIANT), &handler) {
        Ok(op) => op,
        Err(_) => return None,
    };
    rx.recv_timeout(std::time::Duration::from_secs(3)).ok()?;
    let (mut hr, mut unk) = (windows::core::HRESULT(0), None);
    op.GetActivateResult(&mut hr, &mut unk).ok()?;
    hr.ok().ok()?;
    unk?.cast().ok()
}

/// Captures one source until `stop`: packets with their moment into `src`.
unsafe fn capture(src: &Source, stop: &AtomicBool, mic_id: &str) -> windows::core::Result<()> {
    use windows::core::HSTRING;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::CLSCTX_ALL;
    let en = enumerator()?;
    // (the computer's sound without Skyshot's own where Windows can, see `all_but_skyshot`)
    let own_left_out = if src.which == SYSTEM { all_but_skyshot() } else { None };
    let event = own_left_out.as_ref().map(|_| windows_sys::Win32::System::Threading::CreateEventW(std::ptr::null(), 0, 0, std::ptr::null())).filter(|e| !e.is_null());
    let mut device_name = if own_left_out.is_some() { "every app but Skyshot (process loopback)".to_string() } else { String::new() };
    let client: IAudioClient = match &own_left_out {
        Some(c) => c.clone(),
        None => {
            let device = if src.which == SYSTEM {
                en.GetDefaultAudioEndpoint(eRender, eConsole)?
            } else if mic_id.is_empty() {
                en.GetDefaultAudioEndpoint(eCapture, eConsole)?
            } else {
                // (the chosen microphone; gone, the default one)
                en.GetDevice(&HSTRING::from(mic_id)).or_else(|_| en.GetDefaultAudioEndpoint(eCapture, eConsole))?
            };
            {
                use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
                const FRIENDLY: PROPERTYKEY = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
                device_name = device.OpenPropertyStore(windows::Win32::System::Com::STGM_READ).ok().and_then(|s| s.GetValue(&FRIENDLY).ok()).map(|v| v.to_string()).unwrap_or_default();
            }
            device.Activate(CLSCTX_ALL, None)?
        }
    };
    // (the device's own format, for the note: what Windows converts from)
    if let Ok(m) = client.GetMixFormat() {
        if !m.is_null() {
            let f = *m;
            let (hz, ch, bits) = (f.nSamplesPerSec, f.nChannels, f.wBitsPerSample);
            device_name = format!("{device_name}: {hz} Hz, {ch} channels, {bits} bits");
            windows::Win32::System::Com::CoTaskMemFree(Some(m as *const _));
        }
    }
    src.seen.lock().unwrap_or_else(|e| e.into_inner()).device = device_name;
    // (Windows converts whatever the device has to this: 48 kHz stereo float)
    let fmt = WAVEFORMATEX {
        wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
        nChannels: CHANNELS as u16,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    if src.which == SYSTEM {
        flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
    }
    // (the process loopback hands its packets over by an event)
    if event.is_some() {
        flags |= AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
    }
    client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, &fmt, None)?;
    if let Some(e) = event {
        client.SetEventHandle(windows::Win32::Foundation::HANDLE(e))?;
    }
    let cap: IAudioCaptureClient = client.GetService()?;
    client.Start()?;
    while !stop.load(Ordering::SeqCst) {
        match event {
            Some(e) => {
                windows_sys::Win32::System::Threading::WaitForSingleObject(e, 50);
            }
            None => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
        loop {
            let n = cap.GetNextPacketSize()?;
            if n == 0 {
                break;
            }
            let (mut data, mut frames, mut fl, mut qpc) = (std::ptr::null_mut::<u8>(), 0u32, 0u32, 0u64);
            cap.GetBuffer(&mut data, &mut frames, &mut fl, None, Some(&mut qpc))?;
            let count = frames as usize * CHANNELS;
            let samples = if fl & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null() {
                vec![0.0; count]
            } else {
                std::slice::from_raw_parts(data as *const f32, count).to_vec()
            };
            cap.ReleaseBuffer(frames)?;
            {
                let mut s = src.seen.lock().unwrap_or_else(|e| e.into_inner());
                s.packets += 1;
                s.frames += frames as u64;
                s.no_moment += (qpc == 0) as u64;
                s.silent += (fl & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0) as u64;
                s.broken += (fl & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0) as u64;
                s.sizes = (s.sizes.0.min(frames as u64), s.sizes.1.max(frames as u64));
                if s.first == 0 {
                    s.first = qpc;
                }
                s.last = qpc;
            }
            // (a packet without its moment, as some loopbacks give: taken as heard just now)
            if qpc == 0 {
                qpc = now_100ns().saturating_sub(frames as u64 * 10_000_000 / RATE as u64);
            }
            let peak = samples.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            SOUNDS.heard(src.which, peak);
            src.packets.lock().unwrap_or_else(|e| e.into_inner()).push(Packet { at: qpc, samples });
        }
    }
    let _ = client.Stop();
    if let Some(e) = event {
        windows_sys::Win32::Foundation::CloseHandle(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(at: i64, frames: usize, v: f32) -> Piece {
        Piece { at, samples: vec![v; frames * CHANNELS] }
    }

    #[test]
    fn a_piece_lands_on_its_own_frames() {
        let mut q: VecDeque<Piece> = [piece(10, 5, 0.5)].into();
        let mut out = vec![0.0; 20 * CHANNELS];
        place(&mut q, 0, &mut out, 1.0);
        for f in 0..20 {
            let want = if (10..15).contains(&f) { 0.5 } else { 0.0 };
            assert_eq!(out[f * CHANNELS], want, "frame {f}");
        }
        assert!(q.is_empty());
    }

    #[test]
    fn silence_where_nothing_was_heard_and_the_rest_waits() {
        // (a source silent for a while, as loopback is while nothing plays: zeros there)
        let mut q: VecDeque<Piece> = [piece(18, 10, 0.25)].into();
        let mut out = vec![0.0; 20 * CHANNELS];
        place(&mut q, 0, &mut out, 1.0);
        assert!(out[..18 * CHANNELS].iter().all(|v| *v == 0.0));
        assert_eq!(out[19 * CHANNELS], 0.25);
        // (its rest begins the next part of the film)
        assert_eq!(q.len(), 1);
        assert_eq!((q[0].at, q[0].samples.len() / CHANNELS), (20, 8));
        let mut next = vec![0.0; 20 * CHANNELS];
        place(&mut q, 20, &mut next, 1.0);
        assert_eq!(next[7 * CHANNELS], 0.25);
        assert_eq!(next[8 * CHANNELS], 0.0);
    }

    #[test]
    fn what_came_too_late_is_dropped_and_two_sources_add_up() {
        let mut late: VecDeque<Piece> = [piece(-30, 10, 0.9), piece(-5, 10, 0.3)].into();
        let mut out = vec![0.0; 10 * CHANNELS];
        place(&mut late, 0, &mut out, 1.0);
        // (the first wholly before the film's part: gone; the second's last five frames in)
        assert_eq!(out[0], 0.3);
        assert_eq!(out[4 * CHANNELS], 0.3);
        assert_eq!(out[5 * CHANNELS], 0.0);
        let mut mic: VecDeque<Piece> = [piece(0, 10, 0.2)].into();
        place(&mut mic, 0, &mut out, 1.0);
        assert!((out[0] - 0.5).abs() < 1e-6 && (out[9 * CHANNELS] - 0.2).abs() < 1e-6);
        // (a muted source still uses up its pieces)
        let mut muted: VecDeque<Piece> = [piece(0, 10, 0.7)].into();
        place(&mut muted, 0, &mut out, 0.0);
        assert!(muted.is_empty() && (out[0] - 0.5).abs() < 1e-6);
        assert_eq!(to_i16(&[2.0, -2.0, 0.5]), vec![32767, -32767, 16384]);
    }

    #[test]
    fn packets_whose_moments_jitter_join_without_gaps_or_overlaps() {
        // (10 ms packets of a steady tone, each stamped up to 1 ms off: the film's sound has no
        // sample twice and none missing)
        let mut next = None;
        let mut q = VecDeque::new();
        let jitter = [0i64, 37, -41, 12, -48, 29, 0, -5, 44, -30];
        for (k, j) in jitter.iter().enumerate() {
            let at = join(&mut next, k as i64 * 480 + j, 480);
            assert_eq!(at, k as i64 * 480, "packet {k}");
            q.push_back(piece(at, 480, 0.25));
        }
        let mut out = vec![0.0; 4800 * CHANNELS];
        place(&mut q, 0, &mut out, 1.0);
        assert!(out.iter().all(|v| (*v - 0.25).abs() < 1e-6), "a gap or an overlap");
        // (a packet far from where the last ended, after a silence of loopback: its own moment)
        assert_eq!(join(&mut next, 4800 + 9600, 480), 4800 + 9600);
        assert_eq!(join(&mut next, 4800 + 9600 + 480 + 10, 480), 4800 + 9600 + 480);
    }

    /// The computer's sound without Skyshot's own opens on this Windows, and its packets come
    /// with their moments, on the counter's clock, at the rate asked for. (Only counted: nothing
    /// of the sound is kept. Run by hand: `cargo test --release -- --ignored all_but_skyshot`.)
    #[test]
    #[ignore]
    fn all_but_skyshot_opens_and_its_packets_have_their_moments() {
        assert!(unsafe { all_but_skyshot() }.is_some(), "process loopback did not open");
        let src = Source::new(SYSTEM);
        let stop = AtomicBool::new(false);
        let begun = now_100ns();
        std::thread::scope(|sc| {
            sc.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(1000));
                stop.store(true, Ordering::SeqCst);
            });
            unsafe { capture(&src, &stop, "") }.expect("captured");
        });
        let got = src.take();
        let frames: usize = got.iter().map(|p| p.samples.len() / CHANNELS).sum();
        let late = got.iter().filter(|p| p.at < begun.saturating_sub(5_000_000) || p.at > now_100ns()).count();
        eprintln!("{} packets, {frames} frames in about a second, {late} with a moment out of place", got.len());
        // (a second of 48 kHz, give or take what was still on its way)
        assert!(got.len() > 10 && (30_000..60_000).contains(&frames) && late == 0);
    }

    #[test]
    fn a_moment_falls_on_its_frame_with_the_pause_cut_out() {
        // (one second after the start: frame 48000; with half a second paused: 24000)
        let t0 = 1_000_000_000;
        assert_eq!(frame_of(t0 + 10_000_000, t0, 0), 48_000);
        assert_eq!(frame_of(t0 + 10_000_000, t0, 5_000_000), 24_000);
        assert_eq!(frame_of(t0 - 10_000_000, t0, 0), -48_000);
        // (and the counter's clock runs forward)
        let (a, b) = (now_100ns(), now_100ns());
        assert!(b >= a && a > 0);
    }
}

