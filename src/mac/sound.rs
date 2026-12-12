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
                let _: bool = msg_send![&*sound, play];
                *now.borrow_mut() = Some(sound);
            }
        });
    });
}
