//! Sounds on Windows: a finished WAV in memory, played by the system without waiting for it.
//! (What the sounds are and when they play: `crate::sound`.)

const SND_ASYNC: u32 = 0x0001;
const SND_NODEFAULT: u32 = 0x0002;
const SND_MEMORY: u32 = 0x0004;

#[link(name = "winmm")]
extern "system" {
    fn PlaySoundW(sound: *const u16, module: *mut core::ffi::c_void, flags: u32) -> i32;
}

/// Starts a WAV file held in memory and returns; whatever this played before is cut. The
/// memory has to stay (hence `'static`): the system plays straight from it. With no sound
/// card, or a file it cannot read, nothing is heard: never the system's own "ding".
pub fn play(wav: &'static [u8]) {
    start(wav, SND_ASYNC);
}

fn start(wav: &[u8], how: u32) -> bool {
    // SAFETY: with SND_MEMORY the first argument is the file's bytes, not a name; they are a
    // whole WAV file (crate::sound::wav_of) that outlives the playing.
    unsafe { PlaySoundW(wav.as_ptr() as *const u16, core::ptr::null_mut(), SND_MEMORY | SND_NODEFAULT | how) != 0 }
}

#[cfg(test)]
mod tests {
    /// The system takes the files made here: a stretch of pure silence, played to its end
    /// (nothing is heard). Needs something to play on, so it runs only when asked:
    /// `cargo test --release the_system_plays -- --ignored`.
    #[test]
    #[ignore]
    fn the_system_plays_what_is_made_here() {
        let silence = crate::sound::wav_of(&[0i16; 2205]);
        assert!(super::start(&silence, 0));
        // (and it says no to what is not a WAV file, without a sound of its own)
        assert!(!super::start(b"not a wav file at all, only some letters here", 0));
    }
}
