//! Sounds: a camera's shutter click, the countdown's ticks, two short notes when a recording
//! starts and stops.
//!
//! Every sound is made here, in code, the first time it is needed (44.1 kHz, 16 bit, one
//! channel) and kept: there are no audio files. `play` only hands the sound to a thread of its
//! own and returns; each system plays the finished WAV its own way (`win/sound.rs`,
//! `mac/sound.rs`). Sounds are off until Settings switches them on (`config.sounds`), and
//! never heard in tests or selftests.

use std::sync::{mpsc, OnceLock};

/// What can be heard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sound {
    /// A picture was taken: Copy, Save, Pin, a whole page done.
    Shutter,
    /// One second of a countdown.
    Tick,
    /// Its last second: higher and longer, so that it says "now".
    LastTick,
    /// A recording begins.
    RecordStart,
    /// A recording was stopped and saved.
    RecordStop,
    /// "Copy text" put the text on the clipboard: the shutter's first click alone, lighter.
    TextCopied,
    /// Something did not work: one low, soft tone, not an alarm.
    Error,
}

pub const ALL: [Sound; 7] =
    [Sound::Shutter, Sound::Tick, Sound::LastTick, Sound::RecordStart, Sound::RecordStop, Sound::TextCopied, Sound::Error];

/// Samples a second.
pub const RATE: u32 = 44_100;

impl Sound {
    /// Its file name when the sounds are written out to listen to.
    #[cfg(test)]
    pub fn name(self) -> &'static str {
        match self {
            Sound::Shutter => "shutter",
            Sound::Tick => "tick",
            Sound::LastTick => "last-tick",
            Sound::RecordStart => "record-start",
            Sound::RecordStop => "record-stop",
            Sound::TextCopied => "text-copied",
            Sound::Error => "error",
        }
    }

    /// Its loudest sample, in dB below full scale: low, so that it sits under whatever plays.
    fn peak_db(self) -> f32 {
        match self {
            Sound::Shutter => -12.0,
            Sound::Error | Sound::Tick | Sound::LastTick => -14.0,
            Sound::RecordStart | Sound::RecordStop => -15.0,
            Sound::TextCopied => -16.0,
        }
    }
}

/// Plays a sound. Returns at once: the sound is made and started on a thread of its own, and a
/// new one cuts the one before. Nothing is heard with the switch off, in tests and selftests,
/// or where there is nothing to play it on.
///
/// (The switch is read on the calling thread, and each thread reads the settings when it first
/// asks: call this where the rest of the program reads them, on the main thread.)
pub fn play(s: Sound) {
    #[cfg(test)]
    ASKED.with(|a| a.borrow_mut().push(s));
    if !allowed(|| crate::config::get().sounds, cfg!(test) || crate::test_mode(), selftest()) {
        return;
    }
    if let Some(tx) = worker() {
        let _ = tx.send(Some(s));
    }
}

/// Makes every sound ahead of time, so that the first one is not late. For when Skyshot
/// starts and when the switch goes on; does nothing while it is off.
pub fn warm() {
    if !allowed(|| crate::config::get().sounds, cfg!(test) || crate::test_mode(), selftest()) {
        return;
    }
    if let Some(tx) = worker() {
        let _ = tx.send(None);
    }
}

#[cfg(test)]
thread_local! {
    /// For the tests: every sound asked for on this thread, heard or not.
    static ASKED: std::cell::RefCell<Vec<Sound>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// For the tests: the sounds asked for on this thread since the last look, and none kept.
#[cfg(test)]
pub fn asked() -> Vec<Sound> {
    ASKED.with(|a| std::mem::take(&mut *a.borrow_mut()))
}

/// Whether anything may be heard: the switch is on, and this is neither a test nor a selftest.
/// (The settings are not even read in a test.)
fn allowed(on: impl FnOnce() -> bool, tests: bool, selftest: bool) -> bool {
    !tests && !selftest && on()
}

/// Started as `skyshot --selftest-…` (or as the sync test): a render for a test, never heard.
fn selftest() -> bool {
    static S: OnceLock<bool> = OnceLock::new();
    *S.get_or_init(|| std::env::args().nth(1).is_some_and(|a| a.starts_with("--selftest") || a == "--sync-test"))
}

/// The thread that plays: started with the first sound. `None` warms up, `Some` plays.
fn worker() -> Option<&'static mpsc::Sender<Option<Sound>>> {
    static TX: OnceLock<Option<mpsc::Sender<Option<Sound>>>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Option<Sound>>();
        std::thread::Builder::new()
            .name("sound".into())
            .spawn(move || {
                while let Ok(mut next) = rx.recv() {
                    // (several asked for at once: only the newest is heard)
                    while let Ok(newer) = rx.try_recv() {
                        if newer.is_some() || next.is_none() {
                            next = newer;
                        }
                    }
                    match next {
                        Some(s) => out::play(wav(s)),
                        None => ALL.iter().for_each(|s| {
                            wav(*s);
                        }),
                    }
                }
            })
            .ok()
            .map(|_| tx)
    })
    .as_ref()
}

#[cfg(target_os = "macos")]
use crate::mac::sound as out;
#[cfg(windows)]
use crate::win::sound as out;

/// The sound as a whole WAV file in memory: made once, kept for as long as Skyshot runs (the
/// system plays straight from it).
pub fn wav(s: Sound) -> &'static [u8] {
    static CACHE: [OnceLock<Vec<u8>>; ALL.len()] = [const { OnceLock::new() }; ALL.len()];
    CACHE[s as usize].get_or_init(|| wav_of(&samples(s)))
}

/// A WAV file of 16-bit samples, one channel, at `RATE`.
pub fn wav_of(pcm: &[i16]) -> Vec<u8> {
    let data = pcm.len() as u32 * 2;
    let mut w = Vec::with_capacity(44 + data as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1u16.to_le_bytes()); // one channel
    w.extend_from_slice(&RATE.to_le_bytes());
    w.extend_from_slice(&(RATE * 2).to_le_bytes()); // bytes a second
    w.extend_from_slice(&2u16.to_le_bytes()); // bytes a sample
    w.extend_from_slice(&16u16.to_le_bytes()); // bits a sample
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    for s in pcm {
        w.extend_from_slice(&s.to_le_bytes());
    }
    w
}

// ---- how each sound is made ----
//
// Plain, dry and short: clicks as small mechanical things make them, a soft tone where a
// click would say too little, and two small struck notes for a recording. A click is a short breath of noise around one pitch (the snap),
// a small tone that dies at once (the part that was struck) and a thump under it (its weight).

/// One mechanical click from `start` on: `pitch` is where its snap sits, `fall` the time in ms
/// it takes to drop to about a third, `low` where its thump starts.
fn click(v: &mut [f32], start: f32, pitch: f32, fall: f32, low: f32, level: f32, seed: u32) {
    burst(v, start, pitch, 1.1, fall, level * 3.0, seed);
    glide(v, start, pitch * 0.62, pitch * 0.56, fall * 1.3, 0.3, level * 0.3);
    glide(v, start, low, low * 0.55, fall * 2.0, 1.0, level * 0.26);
}

/// A small struck bar's overtones: (times the note's pitch, how loud, the time in ms it takes
/// to fall to about a third). The higher ones are quieter and gone sooner, which is what makes
/// it sound struck and soft instead of electronic.
const BAR: &[(f32, f32, f32)] = &[(1.0, 1.0, 42.0), (2.0, 0.35, 26.0), (3.01, 0.14, 14.0)];

/// A struck note from `start` on: its overtones, each dying at its own speed.
fn tone(v: &mut [f32], start: f32, pitch: f32, partials: &[(f32, f32, f32)], attack: f32, level: f32) {
    let from = at(start);
    for (i, x) in v.iter_mut().enumerate().skip(from) {
        let t = (i - from) as f32 / RATE as f32;
        let sum: f32 = partials.iter().map(|&(times, loud, fall)| loud * (-t * 1000.0 / fall).exp() * (std::f32::consts::TAU * pitch * times * t).sin()).sum();
        *x += level * rise(t * 1000.0, attack) * sum;
    }
}

/// A soft, round tone that slides a little: the "dunk". With a quiet octave
/// above it, gone sooner, so that small speakers have something to say too.
fn boop(v: &mut [f32], pitch_from: f32, pitch_to: f32, fall: f32, attack: f32) {
    glide(v, 0.0, pitch_from, pitch_to, fall, attack, 1.0);
    glide(v, 0.0, pitch_from * 2.0, pitch_to * 2.0, fall * 0.55, attack, 0.16);
}

/// A camera self-timer's beep: a clean tone that comes in over 6 ms, holds for `len` ms while
/// it dies a little, and goes over the last `out` ms, with two quiet overtones.
fn beep(v: &mut [f32], pitch: f32, len: f32, out: f32) {
    for (i, x) in v.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let ms = t * 1000.0;
        let sum: f32 = [(1.0f32, 1.0f32), (2.0, 0.05), (3.0, 0.015)].iter().map(|&(times, loud)| loud * (std::f32::consts::TAU * pitch * times * t).sin()).sum();
        *x += rise(ms, 6.0) * rise((len - ms).max(0.0), out) * (-ms / 260.0).exp() * sum;
    }
}

/// The sound's samples.
pub fn samples(s: Sound) -> Vec<i16> {
    let ms = match s {
        Sound::Shutter => 130.0,
        Sound::Tick => 72.0,
        Sound::LastTick => 142.0,
        Sound::TextCopied => 50.0,
        Sound::RecordStart | Sound::RecordStop => 260.0,
                Sound::Error => 180.0,
    };
    let mut v = vec![0.0f32; at(ms)];
    match s {
        // A camera's "click-clack": the shutter snaps open (sharp, with a crisp edge on top),
        // and 46 ms later falls shut (lower, softer, a little longer).
        Sound::Shutter => {
            click(&mut v, 2.0, 3200.0, 3.0, 230.0, 1.0, 0x51A7);
            burst(&mut v, 2.0, 5600.0, 0.8, 1.4, 1.2, 0x2C91);
            click(&mut v, 48.0, 1900.0, 5.0, 170.0, 0.42, 0x0B5E);
            burst(&mut v, 48.0, 3800.0, 0.8, 2.2, 0.27, 0x6D03);
        }
        // A camera self-timer's beep, 70 ms at 2 kHz.
        Sound::Tick => beep(&mut v, 2000.0, 70.0, 28.0),
        // (the last: a minor third higher and twice as long)
        Sound::LastTick => beep(&mut v, 2380.0, 140.0, 45.0),
        // The first half of the shutter, without its crisp edge: a lighter click.
        Sound::TextCopied => click(&mut v, 2.0, 3200.0, 3.0, 230.0, 1.0, 0x51A7),
        // Two short notes of a small struck bar, a fifth apart (D and A), the second softer:
        // up to begin, down to end.
        Sound::RecordStart => {
            tone(&mut v, 0.0, 587.33, BAR, 4.0, 1.0);
            tone(&mut v, 85.0, 880.0, BAR, 4.0, 0.7);
        }
        Sound::RecordStop => {
            tone(&mut v, 0.0, 880.0, BAR, 4.0, 1.0);
            tone(&mut v, 85.0, 587.33, BAR, 4.0, 0.7);
        }
        // One low, soft "dunk".
        Sound::Error => boop(&mut v, 235.0, 150.0, 36.0, 5.0),
    }
    finish(v, s.peak_db(), if matches!(s, Sound::Shutter) { 1.0 } else { 0.0 })
}

/// The sample at a time in milliseconds.
fn at(ms: f32) -> usize {
    (ms * RATE as f32 / 1000.0).round() as usize
}

/// From nothing to full over `ms`, with no corner at either end.
fn rise(t_ms: f32, ms: f32) -> f32 {
    if t_ms >= ms {
        1.0
    } else {
        0.5 - 0.5 * (std::f32::consts::PI * t_ms / ms).cos()
    }
}

/// A pure tone that slides from one pitch to another while it dies: a thump (down) or a drop
/// (up).
fn glide(v: &mut [f32], start: f32, pitch_from: f32, pitch_to: f32, fall: f32, attack: f32, level: f32) {
    let from = at(start);
    let mut phase = 0.0f32;
    for (i, x) in v.iter_mut().enumerate().skip(from) {
        let ms = (i - from) as f32 * 1000.0 / RATE as f32;
        // (the pitch gets most of the way there within the time the tone takes to fall)
        let pitch = pitch_to + (pitch_from - pitch_to) * (-ms / fall).exp();
        phase += std::f32::consts::TAU * pitch / RATE as f32;
        *x += level * rise(ms, attack) * (-ms / fall).exp() * phase.sin();
    }
}

/// A short breath of noise around one pitch (`width` under 1 is broad, above it narrow).
fn burst(v: &mut [f32], start: f32, pitch: f32, width: f32, fall: f32, level: f32, seed: u32) {
    let from = at(start);
    // (a filter that lets a band through: Zavalishin's state-variable one)
    let g = (std::f32::consts::PI * pitch / RATE as f32).tan();
    let k = 1.0 / width;
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = g * a1;
    let a3 = g * a2;
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    let mut r = seed | 1;
    for (i, x) in v.iter_mut().enumerate().skip(from) {
        let ms = (i - from) as f32 * 1000.0 / RATE as f32;
        if ms > fall * 12.0 {
            break;
        }
        // (the same noise every time: a xorshift from a fixed start)
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        let white = r as f32 / u32::MAX as f32 * 2.0 - 1.0;
        let v3 = white - s2;
        let band = a1 * s1 + a2 * v3;
        let low = s2 + a2 * s1 + a3 * v3;
        s1 = 2.0 * band - s1;
        s2 = 2.0 * low - s2;
        *x += level * rise(ms, 0.35) * (-ms / fall).exp() * band * k;
    }
}

/// What every sound gets at the end: (the shutter only) the first thing that comes back from
/// a table top, the top above what a small speaker says taken off, no standing offset, silence
/// at both ends, and its loudness. No room and no tail: dry.
fn finish(mut v: Vec<f32>, peak_db: f32, near: f32) -> Vec<i16> {
    if near > 0.0 {
        let dry = v.clone();
        for (ms, loud) in [(2.3, 0.16f32), (3.7, -0.10), (5.9, 0.06)] {
            let d = at(ms);
            let mut low = 0.0f32;
            for i in d..v.len() {
                low += 0.45 * (dry[i - d] - low);
                v[i] += near * loud * low;
            }
        }
    }
    // The top taken off, twice over (gently above 9 kHz), then anything standing still
    // (below 35 Hz) taken out.
    let c = 1.0 - (-std::f32::consts::TAU * 9000.0 / RATE as f32).exp();
    let (mut l1, mut l2, mut px, mut py) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for x in v.iter_mut() {
        l1 += c * (*x - l1);
        l2 += c * (l1 - l2);
        py = l2 - px + 0.995 * py;
        px = l2;
        *x = py;
    }
    // Silence at both ends: in over 0.4 ms (the notes bring their own, slower start), out over
    // the last 14 ms.
    let (n, fin, fout) = (v.len(), at(0.4).max(1), at(14.0));
    for (i, x) in v.iter_mut().enumerate() {
        if i < fin {
            *x *= rise(i as f32, fin as f32);
        }
        if n - 1 - i < fout {
            *x *= rise((n - 1 - i) as f32, fout as f32);
        }
    }
    let peak = v.iter().fold(0.0f32, |m, x| m.max(x.abs())).max(1e-9);
    let gain = 10f32.powf(peak_db / 20.0) * 32767.0 / peak;
    v.iter().map(|x| (x * gain).round() as i16).collect()
}

/// More shutters to choose from, for listening only (the program's Shutter is the one above):
/// a phone's quiet "tsk", a mirrorless camera, a rangefinder, an instant camera with its motor
/// and an airy, glassy one. Test code: nothing of it is in Skyshot.
/// `SHUTTER_OUT=folder cargo test --release shutter_candidates_to_files -- --ignored` writes them.
#[cfg(test)]
mod shutters {
    use super::*;

    /// The candidates: (file name, length in ms). Each peaks at -14 dB.
    pub const ALL: [(&str, f32); 5] = [("sh4-phone-soft", 110.0), ("sh5-mirrorless", 80.0), ("sh6-rangefinder", 80.0), ("sh7-polaroid", 285.0), ("sh8-glass", 230.0)];

    /// The same noise every time: a xorshift, from -1 to 1.
    fn rnd(r: &mut u32) -> f32 {
        *r ^= *r << 13;
        *r ^= *r >> 17;
        *r ^= *r << 5;
        *r as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    /// Noise around one pitch from `start` on, for `len` ms, shaped by `env` (ms in, 0..1 out).
    #[allow(clippy::too_many_arguments)]
    fn hiss(v: &mut [f32], start: f32, len: f32, pitch: f32, width: f32, level: f32, seed: u32, mut env: impl FnMut(f32) -> f32) {
        let from = at(start);
        let g = (std::f32::consts::PI * pitch / RATE as f32).tan();
        let k = 1.0 / width;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let (a2, mut s1, mut s2, mut r) = (g * a1, 0.0f32, 0.0f32, seed | 1);
        let a3 = g * a2;
        for (i, x) in v.iter_mut().enumerate().skip(from) {
            let ms = (i - from) as f32 * 1000.0 / RATE as f32;
            if ms > len {
                break;
            }
            let v3 = rnd(&mut r) - s2;
            let band = a1 * s1 + a2 * v3;
            let low = s2 + a2 * s1 + a3 * v3;
            s1 = 2.0 * band - s1;
            s2 = 2.0 * low - s2;
            *x += level * env(ms) * band * k;
        }
    }

    /// A small room: a few short echoes that feed back and lose their top, `mix` of them.
    fn room(v: &mut [f32], mix: f32, rt60: f32) {
        let dry = v.to_vec();
        for (d_ms, sign) in [(4.7f32, 1.0f32), (7.3, -0.85), (10.9, 0.75), (13.7, -0.65)] {
            let d = at(d_ms);
            let g = 10f32.powf(-3.0 * d_ms / rt60);
            let mut y = vec![0.0f32; v.len()];
            let mut low = 0.0f32;
            for i in d..v.len() {
                low += 0.45 * (y[i - d] - low);
                y[i] = dry[i - d] + g * low;
                v[i] += mix * sign * y[i];
            }
        }
    }

    /// The instant camera's motor: a buzzing tone that spins up, runs and slows, with the
    /// gears' noise beating at a quarter of its speed.
    fn motor(v: &mut [f32], start: f32, len: f32, level: f32) {
        let from = at(start);
        let (mut ph, mut teeth, mut r) = (0.0f32, 0.0f32, 0x5A17u32);
        let g = (std::f32::consts::PI * 1300.0 / RATE as f32).tan();
        let a1 = 1.0 / (1.0 + g * (g + 1.0));
        let (a2, mut s1, mut s2) = (g * a1, 0.0f32, 0.0f32);
        for (i, x) in v.iter_mut().enumerate().skip(from) {
            let ms = (i - from) as f32 * 1000.0 / RATE as f32;
            if ms > len {
                break;
            }
            let p = ms / len;
            let pitch = 300.0 + 190.0 * (1.0 - (-ms / 22.0).exp()) - 110.0 * p * p;
            ph += std::f32::consts::TAU * pitch / RATE as f32;
            teeth += std::f32::consts::TAU * pitch * 0.25 / RATE as f32;
            // (a soft saw: the first five overtones, falling)
            let buzz: f32 = (1..=5).map(|n| (ph * n as f32).sin() / (n * n) as f32 * if n == 1 { 0.6 } else { 1.0 }).sum();
            let v3 = rnd(&mut r) - s2;
            let band = a1 * s1 + a2 * v3;
            let low = s2 + a2 * s1 + g * a2 * v3;
            s1 = 2.0 * band - s1;
            s2 = 2.0 * low - s2;
            let grind = band * (0.5 + 0.5 * teeth.sin()).powi(2);
            let env = rise(ms, 10.0) * rise(len - ms, 35.0);
            *x += level * env * (0.55 * buzz + 0.9 * grind);
        }
    }

    /// Nothing above about 11 kHz (a steep low-pass: Butterworth, eighth order), no standing
    /// offset, silence at both ends, and -14 dB at its loudest.
    fn done(mut v: Vec<f32>) -> Vec<i16> {
        let w0 = std::f32::consts::TAU * 11_000.0 / RATE as f32;
        for q in [0.5098f32, 0.6013, 0.9000, 2.5629] {
            let alpha = w0.sin() / (2.0 * q);
            let (c, a0) = (w0.cos(), 1.0 + alpha);
            let (b0, b1, a1, a2) = ((1.0 - c) / 2.0 / a0, (1.0 - c) / a0, -2.0 * c / a0, (1.0 - alpha) / a0);
            let (mut x1, mut x2, mut y1, mut y2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for x in v.iter_mut() {
                let y = b0 * *x + b1 * x1 + b0 * x2 - a1 * y1 - a2 * y2;
                (x2, x1, y2, y1) = (x1, *x, y1, y);
                *x = y;
            }
        }
        let (mut px, mut py) = (0.0f32, 0.0f32);
        for x in v.iter_mut() {
            py = *x - px + 0.995 * py;
            px = *x;
            *x = py;
        }
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        let (n, fin, fout) = (v.len(), at(0.4).max(1), at(14.0));
        for (i, x) in v.iter_mut().enumerate() {
            *x -= mean;
            if i < fin {
                *x *= rise(i as f32, fin as f32);
            }
            if n - 1 - i < fout {
                *x *= rise((n - 1 - i) as f32, fout as f32);
            }
        }
        let peak = v.iter().fold(0.0f32, |m, x| m.max(x.abs())).max(1e-9);
        let gain = 10f32.powf(-14.0 / 20.0) * 32767.0 / peak;
        v.iter().map(|x| (x * gain).round() as i16).collect()
    }

    /// A candidate's samples, by its place in `ALL`.
    pub fn samples(which: usize) -> Vec<i16> {
        let mut v = vec![0.0f32; at(ALL[which].1)];
        match which {
            // A modern phone's quiet shutter: a soft "ts" breath and a small "k" closing it,
            // in a hint of room.
            0 => {
                burst(&mut v, 2.0, 3000.0, 1.0, 0.7, 0.9, 0x1B3D);
                hiss(&mut v, 2.0, 40.0, 4300.0, 0.8, 0.4, 0x4E21, |t| rise(t, 1.2) * (-t / 8.0).exp());
                glide(&mut v, 2.0, 900.0, 700.0, 6.0, 0.6, 0.08);
                burst(&mut v, 34.0, 2300.0, 1.0, 0.6, 0.45, 0x2F65);
                glide(&mut v, 34.0, 520.0, 380.0, 4.0, 0.5, 0.06);
                room(&mut v, 0.08, 60.0);
            }
            // A mirrorless camera: one crisp click, a small solenoid's thunk under it and a
            // faint echo of the curtain 11 ms later; no mirror, dry.
            1 => {
                burst(&mut v, 2.0, 4100.0, 1.0, 0.7, 2.4, 0x6A0F);
                burst(&mut v, 2.0, 2000.0, 0.8, 1.5, 1.2, 0x13C9);
                burst(&mut v, 2.0, 7200.0, 1.0, 0.35, 0.7, 0x5E83);
                glide(&mut v, 2.0, 620.0, 340.0, 3.2, 0.4, 0.3);
                glide(&mut v, 2.0, 5300.0, 5150.0, 4.0, 0.1, 0.035);
                burst(&mut v, 13.0, 3300.0, 1.0, 0.5, 0.5, 0x3307);
            }
            // A rangefinder: a soft, quiet, refined "tk": a rounded tick and a smaller one
            // 8 ms later, the cloth curtain landing.
            2 => {
                burst(&mut v, 2.0, 1800.0, 0.7, 1.6, 2.0, 0x24B5);
                burst(&mut v, 2.0, 3200.0, 1.0, 0.6, 0.5, 0x7C11);
                glide(&mut v, 2.0, 350.0, 230.0, 4.0, 0.5, 0.2);
                burst(&mut v, 10.0, 2400.0, 0.9, 0.5, 0.35, 0x0E6B);
            }
            // An instant camera: a click, then the motor that pushes the picture out, and a
            // soft stop.
            3 => {
                burst(&mut v, 2.0, 3000.0, 1.0, 1.0, 2.2, 0x58D3);
                burst(&mut v, 2.0, 5600.0, 1.0, 0.5, 0.7, 0x2A4F);
                glide(&mut v, 2.0, 300.0, 200.0, 4.0, 0.5, 0.25);
                motor(&mut v, 22.0, 235.0, 0.18);
                burst(&mut v, 258.0, 1600.0, 0.8, 1.6, 0.5, 0x6113);
                glide(&mut v, 258.0, 230.0, 150.0, 5.0, 0.6, 0.12);
            }
            // Glass and air: a "sh" that swells and is cut by a small "k", three high glints
            // after it, in an airy room. Made, not mechanical.
            _ => {
                hiss(&mut v, 1.0, 45.0, 4600.0, 1.0, 0.4, 0x3C9B, |t| rise(t, 9.0) * (-(t - 9.0).max(0.0) / 9.0).exp());
                hiss(&mut v, 1.0, 45.0, 2800.0, 0.8, 0.3, 0x1D47, |t| rise(t, 9.0) * (-(t - 9.0).max(0.0) / 7.0).exp());
                burst(&mut v, 20.0, 3600.0, 1.0, 0.6, 1.1, 0x6B05);
                glide(&mut v, 20.0, 700.0, 520.0, 4.0, 0.4, 0.06);
                for (at_ms, pitch, fall, loud) in [(22.0, 5200.0, 30.0, 0.06f32), (31.0, 6900.0, 24.0, 0.045), (43.0, 8300.0, 20.0, 0.035)] {
                    glide(&mut v, at_ms, pitch * 1.01, pitch, fall, 0.3, loud);
                    // (a quiet overtone, where it stays under 10 kHz)
                    if pitch * 1.5 < 10_000.0 {
                        glide(&mut v, at_ms, pitch * 1.52, pitch * 1.5, fall * 0.6, 0.3, loud * 0.3);
                    }
                }
                room(&mut v, 0.22, 170.0);
            }
        }
        done(v)
    }

    mod tests {
        use super::*;

        fn db(x: f32) -> f32 {
            20.0 * (x.max(1e-9) / 32767.0).log10()
        }

        /// How much of a sound's energy lies near `hz` (a plain DFT over the whole sound).
        fn near(v: &[i16], hz: f32) -> f64 {
            let w = std::f64::consts::TAU * hz as f64 / RATE as f64;
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, x) in v.iter().enumerate() {
                re += *x as f64 * (w * i as f64).cos();
                im += *x as f64 * (w * i as f64).sin();
            }
            re * re + im * im
        }

        /// Each is 80 to 300 ms, -14 dB at its loudest, silent at both ends with no jump, has no
        /// offset, keeps (from 13 kHz up) at least 40 dB under its body, is the same every
        /// time and is its own sound, none of them today's.
        #[test]
        fn the_candidates_are_whole() {
            let today = super::super::samples(Sound::Shutter);
            for (i, (name, ms)) in ALL.iter().enumerate() {
                let v = samples(i);
                assert_eq!(v, samples(i), "{name}");
                assert!((80.0..=300.0).contains(ms) && v.len() == at(*ms), "{name}");
                let peak = v.iter().map(|x| x.unsigned_abs()).max().unwrap() as f32;
                assert!((db(peak) + 14.0).abs() < 0.05, "{name} peaks at {}", db(peak));
                assert_eq!((v[0], *v.last().unwrap()), (0, 0), "{name}");
                assert!(v[..at(0.2)].iter().all(|x| (x.unsigned_abs() as f32) < peak * 0.08), "{name} starts with a jump");
                assert!(v[v.len() - at(3.0)..].iter().all(|x| (x.unsigned_abs() as f32) < peak * 0.02), "{name} ends with a jump");
                let mean = v.iter().map(|x| *x as f64).sum::<f64>() / v.len() as f64;
                assert!(mean.abs() < 4.0, "{name} has an offset of {mean}");
                let band = |from: u32, to: u32| (from..to).step_by(100).map(|f| near(&v, f as f32)).sum::<f64>() / ((to - from) / 100) as f64;
                let top = 10.0 * (band(13_000, 20_000) / band(500, 6000)).log10();
                assert!(top < -40.0, "{name}: {top} dB above 13 kHz");
                assert_ne!(v, today, "{name}");
                for j in i + 1..ALL.len() {
                    assert_ne!(v, samples(j), "{name}");
                }
            }
        }

        /// For looking at: `cargo test --release shutter_candidates_in_numbers -- --ignored --nocapture`.
        #[test]
        #[ignore]
        fn shutter_candidates_in_numbers() {
            for (i, (name, _)) in ALL.iter().enumerate() {
                let v = samples(i);
                let rms = (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len() as f64).sqrt() as f32;
                let e: Vec<f32> = v.chunks(at(1.0)).map(|c| (c.iter().map(|x| (*x as f32).powi(2)).sum::<f32>() / c.len() as f32).sqrt()).collect();
                let top = e.iter().cloned().fold(1e-9, f32::max);
                let moved: f64 = v.windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum();
                let size: f64 = v.iter().map(|x| (*x as f64).powi(2)).sum();
                println!("{name}: {:.0} ms, rms {:.1} dB, bright {:.3}", v.len() as f32 * 1000.0 / RATE as f32, db(rms), moved / size);
                // (the loudest millisecond of every four)
                println!("  {:?}", e.chunks(4).map(|c| (20.0 * (c.iter().cloned().fold(1e-9, f32::max) / top).log10()).round() as i32).collect::<Vec<_>>());
            }
        }

        /// Writes them to the folder `SHUTTER_OUT` names.
        #[test]
        #[ignore]
        fn shutter_candidates_to_files() {
            let dir = std::path::PathBuf::from(std::env::var("SHUTTER_OUT").expect("SHUTTER_OUT: the folder to write to"));
            std::fs::create_dir_all(&dir).unwrap();
            for (i, (name, _)) in ALL.iter().enumerate() {
                std::fs::write(dir.join(format!("{name}.wav")), wav_of(&samples(i))).unwrap();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(x: f32) -> f32 {
        20.0 * (x / 32767.0).log10()
    }

    #[test]
    fn every_sound_is_short() {
        for s in ALL {
            let ms = samples(s).len() as f32 * 1000.0 / RATE as f32;
            assert!((40.0..=260.0).contains(&ms), "{s:?} lasts {ms} ms");
        }
    }

    #[test]
    fn every_sound_is_quiet_but_there() {
        for s in ALL {
            let v = samples(s);
            let peak = db(v.iter().map(|x| x.unsigned_abs()).max().unwrap() as f32);
            assert!((peak - s.peak_db()).abs() < 0.05, "{s:?} peaks at {peak} dB");
            assert!((-18.0..=-11.95).contains(&peak), "{s:?} peaks at {peak} dB");
            // (and it is more than one spike: it carries some energy)
            let rms = (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len() as f64).sqrt() as f32;
            assert!(db(rms) > -45.0, "{s:?} is all but silent: {} dB", db(rms));
        }
    }

    #[test]
    fn no_sound_stands_off_the_middle() {
        for s in ALL {
            let v = samples(s);
            let mean = v.iter().map(|x| *x as f64).sum::<f64>() / v.len() as f64;
            assert!(mean.abs() < 4.0, "{s:?} has an offset of {mean}");
        }
    }

    /// No click: silence at the first and the last sample, and it comes and goes gradually.
    #[test]
    fn every_sound_starts_and_ends_in_silence() {
        for s in ALL {
            let v = samples(s);
            let peak = v.iter().map(|x| x.unsigned_abs()).max().unwrap() as f32;
            assert_eq!(v[0], 0, "{s:?} starts off silence");
            assert_eq!(*v.last().unwrap(), 0, "{s:?} ends off silence");
            let edge = |r: &[i16]| r.iter().map(|x| x.unsigned_abs()).max().unwrap() as f32 / peak;
            assert!(edge(&v[..at(0.2)]) < 0.08, "{s:?} starts with a jump: {}", edge(&v[..at(0.2)]));
            assert!(edge(&v[v.len() - at(3.0)..]) < 0.02, "{s:?} ends with a jump: {}", edge(&v[v.len() - at(3.0)..]));
            // no jump anywhere either: a tone's neighbours never differ by more than a third of the peak;
            // a click is noise up to a few kHz, whose neighbours differ by more, and what keeps it
            // from jumping is that nothing above 9 kHz is left in it
            let step = v.windows(2).map(|w| (w[1] as i32 - w[0] as i32).unsigned_abs()).max().unwrap() as f32 / peak;
            let most = if matches!(s, Sound::RecordStart | Sound::RecordStop | Sound::Error) { 0.34 } else { 0.9 };
            assert!(step < most, "{s:?} jumps by {step} of its peak");
        }
    }

    /// Nothing harsh: how fast the samples change against how big they are says where the
    /// energy sits (a pure tone at 5 kHz gives 0.49, at 2 kHz 0.08). A click is crisp, so it
    /// may sit higher than a tone, but its weight stays under 4 kHz; a tone stays low.
    #[test]
    fn no_sound_is_harsh() {
        for s in ALL {
            let v = samples(s);
            let moved: f64 = v.windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum();
            let size: f64 = v.iter().map(|x| (*x as f64).powi(2)).sum();
            let most = if matches!(s, Sound::RecordStart | Sound::RecordStop | Sound::Error) { 0.03 } else { 0.3 };
            assert!(moved / size < most, "{s:?} is bright: {}", moved / size);
        }
    }

    /// How loud the sound is around each millisecond, against its loudest one (in dB).
    fn loudness(s: Sound) -> Vec<f32> {
        let v = samples(s);
        let e: Vec<f32> = v.chunks(at(1.0)).map(|c| (c.iter().map(|x| (*x as f32).powi(2)).sum::<f32>() / c.len() as f32).sqrt()).collect();
        let top = e.iter().cloned().fold(1e-9, f32::max);
        e.iter().map(|x| 20.0 * (x.max(1e-9) / top).log10()).collect()
    }

    /// Dry: nothing rings on. A click is 30 dB down within 25 ms of its loudest moment and
    /// stays there; a tone is 30 dB down by the last fifth of its time (a recording's two notes 25).
    #[test]
    fn nothing_rings() {
        for s in ALL {
            let e = loudness(s);
            let top = e.iter().position(|x| *x == 0.0).unwrap();
            let from = match s {
                Sound::TextCopied => top + 25,
                // (a tick is a held beep: down by the end of its time, the last 6 ms left for it)
                Sound::Tick | Sound::LastTick => e.len() - 6,
                // (the shutter: after its second click, which comes within 60 ms of the first)
                Sound::Shutter => top + 60 + 30,
                Sound::RecordStart | Sound::RecordStop | Sound::Error => e.len() * 4 / 5,
            };
            let left = e[from..].iter().cloned().fold(-200.0, f32::max);
            // (a recording's second note begins 85 ms in, so it has less time: 25 dB)
            let most = if matches!(s, Sound::RecordStart | Sound::RecordStop) { -25.0 } else { -30.0 };
            assert!(left < most, "{s:?} still sounds at {left} dB after {from} ms");
        }
    }

    /// The shutter is a "click-clack": two short clicks 30 to 60 ms apart, the first the
    /// louder, with all but silence between them and no more than 200 ms in all.
    #[test]
    fn the_shutter_is_two_clicks() {
        let e = loudness(Sound::Shutter);
        assert!(e.len() <= 200 && e.len() >= 120, "{} ms", e.len());
        let first = e.iter().position(|x| *x == 0.0).unwrap();
        assert!(first < 8, "the first click comes at {first} ms");
        let (second, loud) = e.iter().enumerate().skip(first + 20).fold((0, -200.0f32), |m, (i, x)| if *x > m.1 { (i, *x) } else { m });
        assert!((30..=60).contains(&(second - first)), "the clicks are {} ms apart", second - first);
        assert!((-12.0..-2.0).contains(&loud), "the second click is at {loud} dB of the first");
        let gap = e[first + 15..second - 3].iter().cloned().fold(0.0, f32::min);
        assert!(gap < loud - 12.0, "between the clicks: {gap} dB");
        // (each is short: 20 dB down within 12 ms, the softer second within 15)
        assert!(e[first + 12] < -20.0 && e[second + 15] < loud - 20.0, "{} {}", e[first + 12], e[second + 15]);
    }

    /// The lighter click is the shutter's first, and the last tick sits above the tick.
    #[test]
    fn the_clicks_are_related() {
        // (where a sound's energy sits: the same measure as the harshness)
        let bright = |v: &[i16]| {
            let moved: f64 = v.windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum();
            moved / v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>()
        };
        assert!(bright(&samples(Sound::LastTick)) > bright(&samples(Sound::Tick)) * 1.1);
        // (the same click, without the shutter's crisp edge)
        assert!(bright(&samples(Sound::TextCopied)) < bright(&samples(Sound::Shutter)[..at(40.0)]));
        assert!(Sound::TextCopied.peak_db() < Sound::Shutter.peak_db() - 3.0);
        assert!(samples(Sound::TextCopied).len() < samples(Sound::Shutter).len() / 2);
        // (the last tick: twice as long)
        assert_eq!((samples(Sound::Tick).len(), samples(Sound::LastTick).len()), (at(72.0), at(142.0)));
        // (a recording's two notes: up to begin, down to end; counted by how often they cross)
        let crossings = |v: &[i16]| v.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
        for (s, up) in [(Sound::RecordStart, true), (Sound::RecordStop, false)] {
            let v = samples(s);
            let (a, b) = (crossings(&v[at(5.0)..at(45.0)]), crossings(&v[at(110.0)..at(150.0)]));
            assert!(if up { b > a } else { b < a }, "{s:?}: {a} then {b}");
        }
    }

    /// A tick is a self-timer's beep: one clean tone, 2 kHz (its last a minor third higher, at
    /// 2.38 kHz), held near full loudness for most of its time, never a click.
    #[test]
    fn a_tick_is_a_self_timers_beep() {
        for (s, hz, held) in [(Sound::Tick, 2000.0, 40.0), (Sound::LastTick, 2380.0, 85.0)] {
            let v = samples(s);
            // (its pitch, from how often it crosses the middle while held)
            let part = &v[at(10.0)..at(50.0)];
            let crossings = part.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count() as f32;
            let pitch = crossings / 2.0 / 0.040;
            assert!((pitch - hz).abs() < hz * 0.02, "{s:?} is at {pitch} Hz");
            // (held: within 3 dB of its loudest from 8 ms to `held`)
            let e = loudness(s);
            assert!(e[8..held as usize].iter().all(|x| *x > -3.0), "{s:?}: {:?}", &e[8..held as usize]);
            // (and it comes in gently: the first millisecond well under it)
            assert!(e[0] < -6.0, "{s:?} starts at {} dB", e[0]);
        }
    }

    /// For looking at: `cargo test --release sounds_in_numbers -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn sounds_in_numbers() {
        for s in ALL {
            let v = samples(s);
            let peak = v.iter().map(|x| x.unsigned_abs()).max().unwrap() as f32;
            let rms = (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len() as f64).sqrt() as f32;
            let moved: f64 = v.windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum();
            let size: f64 = v.iter().map(|x| (*x as f64).powi(2)).sum();
            let step = v.windows(2).map(|w| (w[1] as i32 - w[0] as i32).unsigned_abs()).max().unwrap() as f32 / peak;
            println!("{s:?}: {:.0} ms, peak {:.1} dB, rms {:.1} dB, bright {:.3}, step {step:.2}", v.len() as f32 * 1000.0 / RATE as f32, db(peak), db(rms), moved / size);
            println!("  {:?}", loudness(s).iter().step_by(4).map(|x| x.round() as i32).collect::<Vec<_>>());
        }
    }

    #[test]
    fn the_sounds_differ_and_are_the_same_every_time() {
        for (i, a) in ALL.iter().enumerate() {
            assert_eq!(samples(*a), samples(*a));
            for b in &ALL[i + 1..] {
                assert_ne!(samples(*a), samples(*b), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn the_wav_is_a_whole_file() {
        for s in ALL {
            let (w, v) = (wav(s), samples(s));
            assert_eq!(&w[..4], b"RIFF");
            assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize, w.len() - 8);
            assert_eq!(&w[8..16], b"WAVEfmt ");
            assert_eq!(u16::from_le_bytes(w[20..22].try_into().unwrap()), 1);
            assert_eq!(u16::from_le_bytes(w[22..24].try_into().unwrap()), 1);
            assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 44_100);
            assert_eq!(u16::from_le_bytes(w[34..36].try_into().unwrap()), 16);
            assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize, v.len() * 2);
            assert_eq!(w.len(), 44 + v.len() * 2);
            assert_eq!(i16::from_le_bytes([w[46], w[47]]), v[1]);
            // (kept: the same memory the second time)
            assert_eq!(w.as_ptr(), wav(s).as_ptr());
        }
    }

    #[test]
    fn nothing_is_heard_with_the_switch_off_or_in_tests() {
        assert!(allowed(|| true, false, false));
        assert!(!allowed(|| false, false, false));
        assert!(!allowed(|| true, true, false));
        assert!(!allowed(|| true, false, true));
        assert!(!allowed(|| panic!("the settings are not read in a test"), true, false));
        // (off until Settings switches it on, and settings written before it existed read)
        assert!(!crate::config::Config::default().sounds);
        let old: crate::config::Config = serde_json::from_str("{\"toasts\":false}").unwrap();
        assert!(!old.sounds);
        let on: crate::config::Config = serde_json::from_str("{\"sounds\":true}").unwrap();
        assert!(on.sounds);
        assert!(serde_json::to_string(&on).unwrap().contains("\"sounds\":true"));
        // (a test never plays, whatever the switch says: this returns without a thread)
        play(Sound::Shutter);
        warm();
    }

    /// A test asks for sounds as the program does, and every one is noted (none heard).
    #[test]
    fn a_sound_asked_for_is_noted_in_a_test() {
        asked();
        play(Sound::Tick);
        play(Sound::Error);
        assert_eq!(asked(), vec![Sound::Tick, Sound::Error]);
        assert!(asked().is_empty());
    }

    /// Every place of both systems where a picture is taken, a recording starts or ends, text
    /// is copied or something did not work asks for its sound: next to where it is counted
    /// (`config::count`) or said (the note of the failure). (The countdown's ticks and the
    /// switch in Settings have tests of their own, where they are.)
    #[test]
    fn every_trigger_asks_for_its_sound() {
        let files: [(&str, &str); 17] = [
            ("win/overlay.rs", include_str!("win/overlay.rs")),
            ("win/mod.rs", include_str!("win/mod.rs")),
            ("win/quick.rs", include_str!("win/quick.rs")),
            ("win/pin.rs", include_str!("win/pin.rs")),
            ("win/scroll.rs", include_str!("win/scroll.rs")),
            ("win/rec.rs", include_str!("win/rec.rs")),
            ("mac/overlay.rs", include_str!("mac/overlay.rs")),
            ("mac/mod.rs", include_str!("mac/mod.rs")),
            ("mac/quick.rs", include_str!("mac/quick.rs")),
            ("mac/pin.rs", include_str!("mac/pin.rs")),
            ("mac/thumb.rs", include_str!("mac/thumb.rs")),
            ("mac/scroll.rs", include_str!("mac/scroll.rs")),
            ("mac/byhand.rs", include_str!("mac/byhand.rs")),
            ("mac/rec.rs", include_str!("mac/rec.rs")),
            ("win/settings.rs", include_str!("win/settings.rs")),
            ("mac/settings.rs", include_str!("mac/settings.rs")),
            ("ui/count.rs", include_str!("ui/count.rs")),
        ];
        // (what a failure's note says)
        let failed = ["could not be copied", "could not be saved", "could not be pinned", "No text found", "could not be captured", "could not be started", "could not be written", "Pin limit reached", "not on a screen now", "Couldn't start By hand", "Text cannot be read here", "print window could not be opened"];
        let n = |f: &str, what: &str| files.iter().find(|x| x.0 == f).unwrap().1.matches(what).count();
        for (name, src) in files {
            let lines: Vec<&str> = src.lines().collect();
            let near = |i: usize, back: usize, ahead: usize, what: &str| lines[i.saturating_sub(back)..(i + ahead + 1).min(lines.len())].iter().any(|l| l.contains(what));
            for (i, l) in lines.iter().enumerate() {
                if l.contains("config::Counted::Shot") || (l.contains("config::Counted::Page") && !name.ends_with("/scroll.rs")) {
                    assert!(near(i, 0, 2, "Sound::Shutter"), "{name}:{}: counted without the shutter", i + 1);
                }
                if l.contains("config::Counted::Recording") {
                    assert!(near(i, 0, 2, "Sound::RecordStop"), "{name}:{}: a recording ended without its sound", i + 1);
                }
                if l.contains("notify(") && failed.iter().any(|f| l.contains(f)) && !l.contains("was copied, but") {
                    assert!(near(i, 1, 0, "Sound::Error"), "{name}:{}: a failure without its sound", i + 1);
                }
            }
        }
        // (a whole page: heard when it was copied or saved, else the failure's)
        for f in ["win/scroll.rs", "mac/scroll.rs"] {
            assert_eq!(n(f, "if copied || matches!(filed, Filed::Written) { crate::sound::Sound::Shutter } else { crate::sound::Sound::Error }"), 1, "{f}");
        }
        // (a recording begins: once the recorder is there)
        for f in ["win/rec.rs", "mac/rec.rs"] {
            let lines: Vec<&str> = files.iter().find(|x| x.0 == f).unwrap().1.lines().collect();
            let at = lines.iter().position(|l| l.contains("*c.borrow_mut() = Some(rec));")).expect(f);
            assert!(lines[at + 1].contains("Sound::RecordStart"), "{f}");
            assert_eq!(n(f, "Sound::RecordStart"), 1, "{f}");
        }
        // (the text picked, and a colour, are on the clipboard: the soft sound)
        for f in ["win/overlay.rs", "mac/overlay.rs"] {
            assert_eq!(n(f, "Sound::TextCopied"), 2, "{f}");
        }
        // (the sounds are made when Skyshot starts, and the switch is there on both systems)
        for f in ["win/mod.rs", "mac/mod.rs"] {
            assert_eq!(n(f, "crate::sound::warm();"), 1, "{f}");
        }
        for f in ["win/settings.rs", "mac/settings.rs"] {
            assert_eq!(n(f, "Item::Sounds => crate::ui::settings::toggle_sounds()"), 1, "{f}");
        }
        // (and the countdown: its first number, and each one after)
        assert_eq!(n("ui/count.rs", "crate::sound::Sound::LastTick } else { crate::sound::Sound::Tick }"), 2);
    }

    /// For listening: `SKYSHOT_SOUNDS_DIR=folder cargo test --release sounds_to_files -- --ignored`
    /// writes every sound there as a WAV file.
    #[test]
    #[ignore]
    fn sounds_to_files() {
        let dir = std::path::PathBuf::from(std::env::var("SKYSHOT_SOUNDS_DIR").expect("SKYSHOT_SOUNDS_DIR: the folder to write to"));
        std::fs::create_dir_all(&dir).unwrap();
        for s in ALL {
            std::fs::write(dir.join(format!("{}.wav", s.name())), wav(s)).unwrap();
        }
    }
}
