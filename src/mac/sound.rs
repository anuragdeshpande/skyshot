//! Sounds on a Mac: a finished WAV in memory, played by NSSound without waiting for it.
//! (What the sounds are and when they play: `crate::sound`.)

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use std::cell::RefCell;

thread_local! {
    /// The sound playing now: kept so that it lives until it ends, and so that the next one
    /// can cut it. (Only the sound thread plays.)
    static NOW: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    /// For the live test: sounds on this thread play at volume 0.
    static QUIET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Starts a WAV file held in memory and returns; whatever this played before is cut. A file
/// NSSound cannot read is not heard.
pub fn play(wav: &'static [u8]) {
    // SAFETY: plain Foundation and AppKit calls on objects made here. NSData copies the
    // bytes; NSSound may be used from any thread and plays on the system's own.
    // (the sound thread has no pool of its own: what the calls leave behind goes here)
    objc2::rc::autoreleasepool(|_| unsafe {
        let data: Retained<AnyObject> = msg_send![class!(NSData), dataWithBytes: wav.as_ptr() as *const std::ffi::c_void, length: wav.len()];
        let fresh: objc2::rc::Allocated<AnyObject> = msg_send![class!(NSSound), alloc];
        let sound: Option<Retained<AnyObject>> = msg_send![fresh, initWithData: &*data];
        NOW.with(|now| {
            if let Some(old) = now.borrow_mut().take() {
                let _: bool = msg_send![&*old, stop];
            }
            if let Some(sound) = sound {
                if QUIET.with(|q| q.get()) {
                    let _: () = msg_send![&*sound, setVolume: 0.0f32];
                }
                let _: bool = msg_send![&*sound, play];
                *now.borrow_mut() = Some(sound);
            }
        });
    });
}

/// For the live test: plays `wav` as `play` does, on a thread of its own as the sound thread is,
/// but silent (volume 0, so the owner hears nothing); then says whether NSSound took the file,
/// whether it was playing 50 ms later, and how long it is (s). (Whether it has ended cannot be
/// read here: NSSound tells that through a run loop, and the sound thread has none.)
pub fn test_play(wav: &'static [u8]) -> (bool, bool, f64) {
    std::thread::spawn(move || {
        QUIET.with(|q| q.set(true));
        play(wav);
        std::thread::sleep(std::time::Duration::from_millis(50));
        NOW.with(|now| {
            now.borrow().as_ref().map_or((false, false, 0.0), |s| unsafe {
                let playing: bool = msg_send![&**s, isPlaying];
                let long: f64 = msg_send![&**s, duration];
                (true, playing, long)
            })
        })
    })
    .join()
    .unwrap_or((false, false, 0.0))
}
