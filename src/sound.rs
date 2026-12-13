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
    /// Its last second: a touch higher.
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
            Sound::Error => -14.0,
            Sound::RecordStart | Sound::RecordStop => -15.0,
            Sound::LastTick | Sound::TextCopied => -16.0,
            Sound::Tick => -17.0,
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

/// The sound's samples.
pub fn samples(s: Sound) -> Vec<i16> {
    let ms = match s {
        Sound::Shutter => 130.0,
        Sound::Tick | Sound::LastTick | Sound::TextCopied => 50.0,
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
        // A clock's tick: one small click.
        Sound::Tick => click(&mut v, 1.0, 2300.0, 2.2, 420.0, 1.0, 0x71C4),
        // (the same, a touch higher)
        Sound::LastTick => click(&mut v, 1.0, 2900.0, 2.2, 520.0, 1.0, 0x71C4),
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

/// Sounds to choose from, for listening only (the program's are the ones above): three
/// shutters (a phone's, a mirror camera's, a film camera's) and three countdowns (a
/// self-timer's beep, a wooden tick, a soft heartbeat). Test code: nothing of it is in Skyshot.
/// `SKYSHOT_SHUTTER_DIR=folder SKYSHOT_COUNTDOWN_DIR=folder cargo test --release
/// shutter_candidates_to_files -- --ignored` writes them, today's beside them.
#[cfg(test)]
mod shutters {
    use super::*;

    /// The candidates: (file name, peak in dB, length in ms).
    pub const ALL: [(&str, f32, f32); 3] = [("s1-phone", -10.0, 200.0), ("s2-dslr", -10.0, 245.0), ("s3-film", -11.0, 295.0)];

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

    /// A bit of struck metal: a few out-of-tune partials around `pitch`, each falling a touch
    /// in pitch as it dies.
    fn ring(v: &mut [f32], start: f32, pitch: f32, fall: f32, level: f32) {
        for (times, loud, f) in [(1.0f32, 1.0f32, 1.0f32), (1.37, 0.7, 0.75), (1.71, 0.45, 0.55), (2.23, 0.25, 0.4)] {
            let p = pitch * times;
            glide(v, start, p * 1.035, p, fall * f, 0.08, level * loud);
        }
    }

    /// A few tiny clicks after `start`, ever softer: loose parts settling.
    fn rattle(v: &mut [f32], start: f32, span: f32, n: usize, level: f32, seed: u32) {
        let mut r = seed | 1;
        for i in 0..n {
            let t = start + span * (i as f32 + 0.5 + 0.4 * rnd(&mut r)) / n as f32;
            let pitch = 2600.0 + 1400.0 * rnd(&mut r);
            let loud = level * (1.0 - i as f32 / n as f32).powf(1.5) * (0.7 + 0.3 * rnd(&mut r));
            burst(v, t, pitch, 1.3, 0.35 + 0.15 * rnd(&mut r), loud, r);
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

    /// Nothing above about 11 kHz (a steep low-pass: Butterworth, eighth order), no standing
    /// offset, silence at both ends, and its loudness.
    fn done(mut v: Vec<f32>, peak_db: f32) -> Vec<i16> {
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
        let gain = 10f32.powf(peak_db / 20.0) * 32767.0 / peak;
        v.iter().map(|x| (x * gain).round() as i16).collect()
    }

    /// A candidate's samples, by its place in `ALL`.
    pub fn samples(which: usize) -> Vec<i16> {
        let (_, peak, ms) = ALL[which];
        let mut v = vec![0.0f32; at(ms)];
        match which {
            // A phone: a bright, metallic "k" and, 80 ms later, a softer, lower "chk"; a small
            // room around them.
            0 => {
                let k = 3.0;
                burst(&mut v, k, 4300.0, 0.9, 1.1, 2.6, 0x1F35);
                burst(&mut v, k, 7600.0, 1.0, 0.55, 1.3, 0x7A21);
                burst(&mut v, k, 2300.0, 0.8, 2.2, 1.1, 0x3C8D);
                ring(&mut v, k, 3650.0, 16.0, 0.16);
                glide(&mut v, k, 280.0, 170.0, 5.0, 0.6, 0.22);
                let chk = k + 80.0;
                burst(&mut v, chk, 2700.0, 0.8, 2.6, 0.75, 0x5B07);
                burst(&mut v, chk, 1500.0, 0.7, 4.5, 0.5, 0x24E9);
                burst(&mut v, chk, 5200.0, 1.0, 1.0, 0.25, 0x6611);
                hiss(&mut v, chk, 30.0, 3800.0, 0.6, 0.12, 0x0C3B, |t| rise(t, 1.5) * (-t / 7.0).exp());
                ring(&mut v, chk, 3050.0, 9.0, 0.06);
                glide(&mut v, chk, 210.0, 125.0, 8.0, 0.8, 0.2);
                room(&mut v, 0.14, 90.0);
            }
            // A mirror camera: a sharp click as it lets go, 40 ms later the mirror's heavy slap
            // with loose parts rattling after it, then the mirror coming back, softer.
            1 => {
                let click = 2.0;
                burst(&mut v, click, 3600.0, 1.0, 0.9, 2.2, 0x4D2B);
                burst(&mut v, click, 6300.0, 1.0, 0.45, 0.9, 0x18F3);
                glide(&mut v, click, 420.0, 260.0, 3.0, 0.4, 0.25);
                ring(&mut v, click, 2900.0, 6.0, 0.05);
                let slap = click + 40.0;
                hiss(&mut v, slap, 60.0, 650.0, 0.7, 1.6, 0x2E5D, |t| rise(t, 0.8) * (-t / 11.0).exp());
                burst(&mut v, slap, 1350.0, 0.8, 6.0, 1.6, 0x61C7);
                burst(&mut v, slap, 2700.0, 0.9, 2.8, 1.3, 0x0F92);
                burst(&mut v, slap, 4800.0, 1.0, 1.0, 0.5, 0x3A4E);
                glide(&mut v, slap, 190.0, 105.0, 18.0, 1.2, 0.75);
                glide(&mut v, slap, 330.0, 205.0, 11.0, 1.0, 0.45);
                ring(&mut v, slap + 1.0, 1750.0, 12.0, 0.05);
                rattle(&mut v, slap + 9.0, 55.0, 7, 0.9, 0x7E13);
                let back = slap + 105.0;
                burst(&mut v, back, 1150.0, 0.8, 4.5, 0.75, 0x5D88);
                burst(&mut v, back, 3000.0, 1.0, 1.4, 0.45, 0x2B17);
                glide(&mut v, back, 230.0, 140.0, 10.0, 1.0, 0.3);
                rattle(&mut v, back + 6.0, 25.0, 3, 0.3, 0x45A1);
            }
            // A film camera: a click, the spring's short whirr (noise that flutters, slowing
            // down as it runs), and a closing click.
            _ => {
                let open = 2.0;
                burst(&mut v, open, 3100.0, 1.0, 1.1, 2.4, 0x3E61);
                burst(&mut v, open, 5600.0, 1.0, 0.55, 0.9, 0x1A2F);
                glide(&mut v, open, 270.0, 170.0, 4.5, 0.5, 0.28);
                ring(&mut v, open, 2750.0, 9.0, 0.07);
                let (run, len) = (open + 14.0, 210.0);
                // (the flutter: from 110 a second down to 70, each beat a short push)
                let flutter = move |t: f32| {
                    let s = t / 1000.0;
                    let ph = std::f32::consts::TAU * (110.0 * s - 40.0 * s * s / (2.0 * len / 1000.0));
                    let beat = (0.5 + 0.5 * ph.sin()).powi(3);
                    rise(t, 14.0) * rise(len - t, 30.0) * (0.25 + 0.75 * beat)
                };
                hiss(&mut v, run, len, 1700.0, 0.7, 0.17, 0x6C05, flutter);
                hiss(&mut v, run, len, 3300.0, 3.5, 0.26, 0x0B9D, flutter);
                hiss(&mut v, run, len, 800.0, 1.2, 0.12, 0x52F7, flutter);
                let close = run + len + 6.0;
                burst(&mut v, close, 2400.0, 0.9, 1.6, 2.0, 0x7313);
                burst(&mut v, close, 4600.0, 1.0, 0.8, 0.7, 0x2D49);
                glide(&mut v, close, 210.0, 130.0, 7.0, 0.6, 0.35);
                ring(&mut v, close, 2350.0, 7.0, 0.05);
            }
        }
        done(v, peak)
    }

    /// Three countdowns to choose from, each a tick and its last: (file name prefix, peak in dB).
    pub const TICKS: [(&str, f32); 3] = [("t1", -14.0), ("t2", -15.0), ("t3", -13.0)];

    /// A tone held under `env` (ms in, 0..1 out), with a few quiet overtones: (times, how loud).
    fn beep(v: &mut [f32], pitch: f32, partials: &[(f32, f32)], mut env: impl FnMut(f32) -> f32) {
        for (i, x) in v.iter_mut().enumerate() {
            let t = i as f32 / RATE as f32;
            let sum: f32 = partials.iter().map(|&(times, loud)| loud * (std::f32::consts::TAU * pitch * times * t).sin()).sum();
            *x += env(t * 1000.0) * sum;
        }
    }

    /// A small wooden bar's overtones (not in tune with each other, as wood is): (times,
    /// how loud, the time in ms it takes to fall to about a third).
    const WOOD: &[(f32, f32, f32)] = &[(1.0, 1.0, 15.0), (2.76, 0.32, 6.5), (5.4, 0.1, 3.0)];
    /// (the last: the overtones louder, so it sounds brighter)
    const WOOD_LAST: &[(f32, f32, f32)] = &[(1.0, 1.0, 15.0), (2.76, 0.5, 7.0), (5.4, 0.2, 3.5)];

    /// A soft, low beat with a little click on top, `level` loud, from `start` on.
    fn pulse(v: &mut [f32], start: f32, pitch: f32, level: f32) {
        glide(v, start, pitch * 1.5, pitch, 26.0, 4.0, level);
        // (its octave and a muffled body, so that small speakers have something to say too)
        glide(v, start, pitch * 3.0, pitch * 2.0, 15.0, 3.0, level * 0.3);
        burst(v, start, 420.0, 1.0, 6.0, level * 0.55, 0x4B1D);
        burst(v, start + 0.5, 1700.0, 0.9, 0.8, level * 0.35, 0x2E77);
    }

    /// A countdown candidate's tick (or its last one), by its place in `TICKS`.
    pub fn tick(set: usize, last: bool) -> Vec<i16> {
        let ms = match (set, last) {
            (0, false) => 72.0,
            (0, true) => 142.0,
            (1, _) => 80.0,
            (_, false) => 125.0,
            (_, true) => 240.0,
        };
        let mut v = vec![0.0f32; at(ms)];
        match set {
            // A self-timer's beep: a clean tone that comes in gently, 70 ms; the last a minor
            // third higher and twice as long.
            0 => {
                let (pitch, len, out) = if last { (2380.0, 140.0, 45.0) } else { (2000.0, 70.0, 28.0) };
                beep(&mut v, pitch, &[(1.0, 1.0), (2.0, 0.05), (3.0, 0.015)], |t| rise(t, 6.0) * rise((len - t).max(0.0), out) * (-t / 260.0).exp());
            }
            // A wooden tick: a mallet's soft contact, a hollow breath and a short-lived warm
            // note; the last a little higher and brighter.
            1 => {
                let (pitch, bar) = if last { (860.0, WOOD_LAST) } else { (720.0, WOOD) };
                tone(&mut v, 0.5, pitch, bar, 0.6, 1.0);
                burst(&mut v, 0.5, pitch * 1.15, 2.0, 4.0, 0.9, 0x3D29);
                burst(&mut v, 0.5, 2600.0, 0.8, 0.5, if last { 0.6 } else { 0.4 }, 0x1C57);
            }
            // A soft heartbeat; the last two of them, the second a touch higher and softer.
            _ => {
                pulse(&mut v, 1.0, 100.0, 1.0);
                if last {
                    pulse(&mut v, 111.0, 115.0, 0.8);
                }
            }
        }
        done(v, TICKS[set].1)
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

        /// Its loudness, silence at both ends with no jump, no offset, and (from 13 kHz up)
        /// at least 40 dB under where its weight is.
        fn check(name: &str, v: &[i16], peak_db: f32) {
            let peak = v.iter().map(|x| x.unsigned_abs()).max().unwrap() as f32;
            assert!((db(peak) - peak_db).abs() < 0.05, "{name} peaks at {}", db(peak));
            assert_eq!(v[0], 0, "{name}");
            assert_eq!(*v.last().unwrap(), 0, "{name}");
            assert!(v[..at(0.2)].iter().all(|x| (x.unsigned_abs() as f32) < peak * 0.08), "{name} starts with a jump");
            assert!(v[v.len() - at(3.0)..].iter().all(|x| (x.unsigned_abs() as f32) < peak * 0.02), "{name} ends with a jump");
            let mean = v.iter().map(|x| *x as f64).sum::<f64>() / v.len() as f64;
            assert!(mean.abs() < 4.0, "{name} has an offset of {mean}");
            // (both by their average over 100 Hz steps; the weight is the loudest of the bands
            // up to 6 kHz)
            let band = |from: u32, to: u32| (from..to).step_by(100).map(|f| near(v, f as f32)).sum::<f64>() / ((to - from) / 100) as f64;
            let body = [band(100, 600), band(500, 6000)].into_iter().fold(0.0, f64::max);
            let top = 10.0 * (band(13_000, 20_000) / body).log10();
            assert!(top < -40.0, "{name}: {top} dB above 13 kHz");
        }

        #[test]
        fn the_candidates_are_whole_quiet_at_the_ends_and_band_limited() {
            for (i, (name, peak_db, ms)) in ALL.iter().enumerate() {
                let v = samples(i);
                assert_eq!(v, samples(i), "{name}");
                assert_eq!(v.len(), at(*ms), "{name}");
                check(name, &v, *peak_db);
            }
            for (i, (name, peak_db)) in TICKS.iter().enumerate() {
                for last in [false, true] {
                    let v = tick(i, last);
                    assert_eq!(v, tick(i, last), "{name}");
                    check(name, &v, *peak_db);
                    // (dry and short: a tick under 130 ms, its last under 250)
                    assert!(v.len() <= at(if last { 250.0 } else { 130.0 }), "{name} {last}");
                }
                // (the last is "now": longer, or brighter, or doubled)
                assert!(tick(i, true) != tick(i, false), "{name}");
            }
        }

        /// Each is its own sound, and none is today's.
        #[test]
        fn the_candidates_differ() {
            let today = super::super::samples(Sound::Shutter);
            for i in 0..ALL.len() {
                assert_ne!(samples(i), today);
                for j in i + 1..ALL.len() {
                    assert_ne!(samples(i), samples(j));
                }
            }
            for last in [false, true] {
                let today = super::super::samples(if last { Sound::LastTick } else { Sound::Tick });
                for i in 0..TICKS.len() {
                    assert_ne!(tick(i, last), today);
                    for j in i + 1..TICKS.len() {
                        assert_ne!(tick(i, last), tick(j, last));
                    }
                }
            }
            // (the self-timer's last is higher: it crosses the middle more often in its first 60 ms)
            let crossings = |v: &[i16]| v[..at(60.0)].windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
            assert!(crossings(&tick(0, true)) > crossings(&tick(0, false)) * 11 / 10);
        }

        /// For looking at: `cargo test --release shutter_candidates_in_numbers -- --ignored --nocapture`.
        #[test]
        #[ignore]
        fn shutter_candidates_in_numbers() {
            let all = ALL.iter().enumerate().map(|(i, (name, _, _))| (name.to_string(), samples(i)));
            let ticks = TICKS.iter().enumerate().flat_map(|(i, (name, _))| [(format!("{name}-tick"), tick(i, false)), (format!("{name}-last"), tick(i, true))]);
            for (name, v) in all.chain(ticks) {
                let rms = (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len() as f64).sqrt() as f32;
                let e: Vec<f32> = v.chunks(at(1.0)).map(|c| (c.iter().map(|x| (*x as f32).powi(2)).sum::<f32>() / c.len() as f32).sqrt()).collect();
                let top = e.iter().cloned().fold(1e-9, f32::max);
                println!("{name}: {:.0} ms, rms {:.1} dB", v.len() as f32 * 1000.0 / RATE as f32, db(rms));
                // (the loudest millisecond of every four)
                println!("  {:?}", e.chunks(4).map(|c| (20.0 * (c.iter().cloned().fold(1e-9, f32::max) / top).log10()).round() as i32).collect::<Vec<_>>());
            }
        }

        /// Writes the shutters to `SKYSHOT_SHUTTER_DIR` and the countdowns to
        /// `SKYSHOT_COUNTDOWN_DIR` (either may be left out), today's beside them.
        #[test]
        #[ignore]
        fn shutter_candidates_to_files() {
            let dir = |var: &str| std::env::var(var).ok().map(std::path::PathBuf::from);
            if let Some(dir) = dir("SKYSHOT_SHUTTER_DIR") {
                std::fs::create_dir_all(&dir).unwrap();
                for (i, (name, _, _)) in ALL.iter().enumerate() {
                    std::fs::write(dir.join(format!("{name}.wav")), wav_of(&samples(i))).unwrap();
                }
                std::fs::write(dir.join("current.wav"), wav(Sound::Shutter)).unwrap();
            }
            if let Some(dir) = dir("SKYSHOT_COUNTDOWN_DIR") {
                std::fs::create_dir_all(&dir).unwrap();
                for (i, (name, _)) in TICKS.iter().enumerate() {
                    std::fs::write(dir.join(format!("{name}-tick.wav")), wav_of(&tick(i, false))).unwrap();
                    std::fs::write(dir.join(format!("{name}-last.wav")), wav_of(&tick(i, true))).unwrap();
                }
                std::fs::write(dir.join("current-tick.wav"), wav(Sound::Tick)).unwrap();
                std::fs::write(dir.join("current-last.wav"), wav(Sound::LastTick)).unwrap();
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
                Sound::Tick | Sound::LastTick | Sound::TextCopied => top + 25,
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
        assert_eq!(samples(Sound::Tick).len(), samples(Sound::LastTick).len());
        // (a recording's two notes: up to begin, down to end; counted by how often they cross)
        let crossings = |v: &[i16]| v.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
        for (s, up) in [(Sound::RecordStart, true), (Sound::RecordStop, false)] {
            let v = samples(s);
            let (a, b) = (crossings(&v[at(5.0)..at(45.0)]), crossings(&v[at(110.0)..at(150.0)]));
            assert!(if up { b > a } else { b < a }, "{s:?}: {a} then {b}");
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
