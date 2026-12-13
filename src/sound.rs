//! Sounds: a soft shutter, the countdown's ticks, a chime when a recording starts and stops.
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
    /// Its last second: a little brighter.
    LastTick,
    /// A recording begins.
    RecordStart,
    /// A recording was stopped and saved.
    RecordStop,
    /// "Copy text" put the text on the clipboard: softer than the shutter.
    TextCopied,
    /// Something did not work: gentle, not an alarm.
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
            Sound::Shutter | Sound::RecordStart | Sound::RecordStop => -14.0,
            Sound::LastTick | Sound::Error => -15.0,
            Sound::Tick => -16.0,
            Sound::TextCopied => -17.0,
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

/// A tone's overtones: (times the note's pitch, how loud, the time in ms it takes to fall to
/// about a third). The higher ones are quieter and die sooner, which is what makes a struck
/// thing sound soft instead of electronic.
type Partials = [(f32, f32, f32)];

/// A small struck bar, between a bell and a marimba: the chimes. The upper overtones sit a
/// little off the whole multiples, as a real bar's do, and are gone long before the note.
const CHIME: &Partials = &[(1.0, 1.0, 80.0), (2.0, 0.42, 50.0), (3.01, 0.22, 30.0), (4.07, 0.12, 18.0), (5.43, 0.055, 10.0)];
/// The same, duller and rounder: the error.
const DULL: &Partials = &[(1.0, 1.0, 50.0), (2.0, 0.45, 34.0), (3.01, 0.2, 22.0), (4.1, 0.09, 13.0)];
/// A small block of wood (a bar's second way of swinging is 2.76 times its first).
const WOOD: &Partials = &[(1.0, 1.0, 10.0), (2.76, 0.28, 4.5), (5.4, 0.07, 2.0)];
/// The same block, struck so that it rings a little longer and clearer.
const WOOD_BRIGHT: &Partials = &[(1.0, 1.0, 18.0), (2.0, 0.3, 9.0), (2.76, 0.22, 5.5), (5.4, 0.07, 2.0)];
/// The note alone, long: the quiet voice an octave under a note.
const UNDER: &Partials = &[(1.0, 1.0, 70.0)];

/// A full note: the struck bar, the same again a hair sharp and quieter (the two drift apart
/// slowly, which is what makes one voice sound like more), and a quiet voice an octave under.
fn note(v: &mut [f32], start: f32, pitch: f32, partials: &Partials, attack: f32, level: f32) {
    tone(v, start, pitch, partials, attack, level);
    tone(v, start, pitch * 1.004, partials, attack * 1.3, level * 0.3);
    tone(v, start, pitch * 0.5, UNDER, attack * 1.6, level * 0.13);
}

/// The sound's samples.
pub fn samples(s: Sound) -> Vec<i16> {
    // (how long, and how much of the small room is mixed in)
    let (ms, room) = match s {
        Sound::Shutter => (175.0, 0.9),
        Sound::Tick => (84.0, 0.8),
        Sound::LastTick => (128.0, 0.8),
        Sound::RecordStart | Sound::RecordStop => (348.0, 1.0),
        Sound::TextCopied => (112.0, 1.0),
        Sound::Error => (340.0, 0.9),
    };
    let mut v = vec![0.0f32; at(ms)];
    match s {
        // Two soft parts, as a shutter opens and closes: each a short breath of noise around
        // one pitch with a lower, warmer one under it, and a thump that drops in pitch and
        // gives it a body.
        Sound::Shutter => {
            burst(&mut v, 2.0, 2400.0, 0.9, 5.0, 0.85, 0x51A7);
            burst(&mut v, 2.0, 800.0, 0.8, 7.0, 0.3, 0x2C91);
            glide(&mut v, 2.0, 320.0, 190.0, 13.0, 2.0, 0.13);
            burst(&mut v, 62.0, 1500.0, 0.8, 9.0, 1.0, 0x0B5E);
            burst(&mut v, 62.0, 600.0, 0.8, 12.0, 0.4, 0x6D03);
            glide(&mut v, 62.0, 250.0, 140.0, 22.0, 2.0, 0.2);
        }
        // (the block, the knock of what struck it, and the low of the hand behind it)
        Sound::Tick => {
            tone(&mut v, 1.0, 1000.0, WOOD, 0.6, 1.0);
            burst(&mut v, 1.0, 3000.0, 0.7, 1.5, 0.25, 0x71C4);
            glide(&mut v, 1.0, 430.0, 300.0, 8.0, 1.2, 0.3);
        }
        // (a fourth higher, and it rings a little longer)
        Sound::LastTick => {
            tone(&mut v, 1.0, 1333.0, WOOD_BRIGHT, 0.6, 1.0);
            tone(&mut v, 1.0, 1333.0 * 1.005, WOOD_BRIGHT, 0.8, 0.25);
            burst(&mut v, 1.0, 3400.0, 0.7, 1.5, 0.25, 0x71C5);
            glide(&mut v, 1.0, 520.0, 380.0, 9.0, 1.2, 0.28);
        }
        // Two notes a fifth apart (D and A): up to begin, down to end.
        Sound::RecordStart => {
            note(&mut v, 0.0, 587.33, CHIME, 5.0, 1.0);
            note(&mut v, 105.0, 880.0, CHIME, 5.0, 0.88);
        }
        Sound::RecordStop => {
            note(&mut v, 0.0, 880.0, CHIME, 5.0, 0.88);
            note(&mut v, 105.0, 587.33, CHIME, 5.0, 1.0);
        }
        // One round drop that rises a little, with its own octave above (quiet, gone sooner)
        // and below.
        Sound::TextCopied => {
            glide(&mut v, 0.0, 520.0, 700.0, 22.0, 4.0, 1.0);
            glide(&mut v, 0.0, 523.0, 704.0, 22.0, 5.0, 0.3);
            glide(&mut v, 0.0, 1040.0, 1400.0, 12.0, 4.0, 0.3);
            glide(&mut v, 0.0, 1565.0, 2110.0, 7.0, 4.0, 0.1);
            glide(&mut v, 0.0, 260.0, 350.0, 26.0, 6.0, 0.14);
        }
        // Two low, round notes, the second lower: "hm-hm", not an alarm.
        Sound::Error => {
            note(&mut v, 0.0, 392.0, DULL, 8.0, 1.0);
            note(&mut v, 125.0, 311.13, DULL, 8.0, 0.92);
        }
    }
    finish(v, s.peak_db(), room)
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

/// A struck note from `start` on: its overtones, each dying at its own speed.
fn tone(v: &mut [f32], start: f32, pitch: f32, partials: &Partials, attack: f32, level: f32) {
    let from = at(start);
    for (i, x) in v.iter_mut().enumerate().skip(from) {
        let t = (i - from) as f32 / RATE as f32;
        let ms = t * 1000.0;
        let mut sum = 0.0;
        for &(times, loud, fall) in partials {
            sum += loud * (-ms / fall).exp() * (std::f32::consts::TAU * pitch * times * t).sin();
        }
        *x += level * rise(ms, attack) * sum;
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
        *x += level * rise(ms, 1.0) * (-ms / fall).exp() * band * k;
    }
}

/// What every sound gets at the end: a little air from a small room, the harsh top taken off,
/// no standing offset, silence at both ends, and its loudness.
fn finish(mut v: Vec<f32>, peak_db: f32, room: f32) -> Vec<i16> {
    // A small, soft room. First what comes back from its walls within 30 ms: eight echoes at
    // uneven times, some turned over, each duller than the sound and much quieter. Then a
    // very short tail: three loops of uneven length that feed themselves, duller each time
    // round, and fall by 60 dB in about 0.15 s. Both are far under the sound itself: air
    // around it, nothing that smears.
    if room > 0.0 {
        let dry = v.clone();
        for (ms, loud) in [(4.7, 0.10f32), (7.3, -0.09), (10.9, 0.08), (13.3, 0.07), (17.9, -0.06), (21.1, 0.05), (25.7, -0.04), (29.9, 0.035)] {
            let d = at(ms);
            let mut low = 0.0f32;
            for i in d..v.len() {
                low += 0.32 * (dry[i - d] - low);
                v[i] += room * loud * low;
            }
        }
        for (ms, loud) in [(19.3, 0.05f32), (24.1, -0.045), (30.7, 0.04)] {
            let d = at(ms);
            // (so that each time round is quieter by the same share of the 60 dB)
            let back = 10f32.powf(-3.0 * ms / 150.0);
            let mut line = vec![0.0f32; v.len()];
            let mut low = 0.0f32;
            for i in d..v.len() {
                low += 0.3 * (dry[i - d] + back * line[i - d] - low);
                line[i] = low;
                v[i] += room * loud * low;
            }
        }
    }
    // The top taken off, twice over (gently above 6 kHz), then anything standing still
    // (below 35 Hz) taken out.
    let c = 1.0 - (-std::f32::consts::TAU * 6000.0 / RATE as f32).exp();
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
            assert!((40.0..=350.0).contains(&ms), "{s:?} lasts {ms} ms");
        }
    }

    #[test]
    fn every_sound_is_quiet_but_there() {
        for s in ALL {
            let v = samples(s);
            let peak = db(v.iter().map(|x| x.unsigned_abs()).max().unwrap() as f32);
            assert!((peak - s.peak_db()).abs() < 0.05, "{s:?} peaks at {peak} dB");
            assert!((-18.0..=-13.5).contains(&peak), "{s:?} peaks at {peak} dB");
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
            // (no jump anywhere either: neighbours never differ by more than a third of the peak)
            let step = v.windows(2).map(|w| (w[1] as i32 - w[0] as i32).unsigned_abs()).max().unwrap() as f32 / peak;
            assert!(step < 0.34, "{s:?} jumps by {step} of its peak");
        }
    }

    /// Nothing harsh: how fast the samples change against how big they are says where the
    /// energy sits (a pure tone at 5 kHz gives 0.49, at 2 kHz 0.08).
    #[test]
    fn no_sound_is_harsh() {
        for s in ALL {
            let v = samples(s);
            let moved: f64 = v.windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum();
            let size: f64 = v.iter().map(|x| (*x as f64).powi(2)).sum();
            assert!(moved / size < 0.2, "{s:?} is bright: {}", moved / size);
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
