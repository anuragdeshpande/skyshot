//! The C functions of macOS that Skyshot calls directly (Core Graphics, Core Text, Core
//! Foundation, Carbon's hotkeys), declared by hand: only what is used.
#![allow(non_upper_case_globals, non_snake_case, dead_code)]

use objc2_foundation::{NSPoint, NSRect};
use std::ffi::c_void;

pub type Ref = *const c_void;

/// Core Graphics' own types, for where Objective-C methods take or return them: the
/// messages are checked against these names.
#[repr(C)]
pub struct CGImage([u8; 0]);
#[repr(C)]
pub struct CGContext([u8; 0]);

#[repr(C)]
pub struct CFString([u8; 0]);
#[repr(C)]
pub struct CMSampleBuffer([u8; 0]);
#[repr(C)]
pub struct CVBuffer([u8; 0]);

unsafe impl objc2::RefEncode for CFString {
    const ENCODING_REF: objc2::Encoding = objc2::Encoding::Pointer(&objc2::Encoding::Struct("__CFString", &[]));
}
unsafe impl objc2::RefEncode for CMSampleBuffer {
    const ENCODING_REF: objc2::Encoding = objc2::Encoding::Pointer(&objc2::Encoding::Struct("opaqueCMSampleBuffer", &[]));
}
unsafe impl objc2::RefEncode for CVBuffer {
    const ENCODING_REF: objc2::Encoding = objc2::Encoding::Pointer(&objc2::Encoding::Struct("__CVBuffer", &[]));
}

/// Core Media's time: `value` over `timescale` seconds.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CMTime {
    pub value: i64,
    pub timescale: i32,
    pub flags: u32,
    pub epoch: i64,
}

impl CMTime {
    pub fn millis(ms: i64) -> CMTime {
        CMTime { value: ms, timescale: 1000, flags: 1, epoch: 0 }
    }
}

unsafe impl objc2::Encode for CMTime {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("?", &[objc2::Encoding::LongLong, objc2::Encoding::Int, objc2::Encoding::UInt, objc2::Encoding::LongLong]);
}

unsafe impl objc2::RefEncode for CGImage {
    const ENCODING_REF: objc2::Encoding = objc2::Encoding::Pointer(&objc2::Encoding::Struct("CGImage", &[]));
}
unsafe impl objc2::RefEncode for CGContext {
    const ENCODING_REF: objc2::Encoding = objc2::Encoding::Pointer(&objc2::Encoding::Struct("CGContext", &[]));
}

// CGImageAlphaInfo and byte order: BGRA in memory, premultiplied, as tiny-skia draws it.
pub const ALPHA_ONLY: u32 = 7;
pub const BGRA_PREMUL: u32 = 2 | (2 << 12); // premultiplied first, 32-bit little endian
pub const BGRX: u32 = 6 | (2 << 12); // no alpha (skip first), 32-bit little endian

// (classes are looked up by name, so the frameworks they live in are linked by hand)
#[link(name = "AppKit", kind = "framework")]
extern "C" {}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub fn CFRelease(o: Ref);
    pub fn CFRetain(o: Ref) -> Ref;
    pub fn CFArrayGetCount(a: Ref) -> isize;
    pub fn CFArrayGetValueAtIndex(a: Ref, i: isize) -> Ref;
    pub fn CFDictionaryGetValue(d: Ref, key: Ref) -> Ref;
    pub fn CFNumberGetValue(n: Ref, kind: isize, out: *mut c_void) -> bool;
    pub fn CFAttributedStringCreate(alloc: Ref, string: Ref, attributes: Ref) -> Ref;
    pub fn CFDataGetBytePtr(d: Ref) -> *const u8;
    pub fn CFDataGetLength(d: Ref) -> isize;
    pub fn CFMachPortCreateRunLoopSource(alloc: Ref, port: Ref, order: isize) -> Ref;
    pub fn CFRunLoopGetMain() -> Ref;
    pub fn CFRunLoopAddSource(rl: Ref, src: Ref, mode: Ref);
    pub fn CFRunLoopRemoveSource(rl: Ref, src: Ref, mode: Ref);
    pub fn CFMachPortInvalidate(port: Ref);
    pub static kCFRunLoopCommonModes: Ref;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    pub fn CGEventTapCreate(tap: u32, place: u32, options: u32, mask: u64, callback: extern "C" fn(Ref, u32, Ref, *mut c_void) -> Ref, user: *mut c_void) -> Ref;
    pub fn CGEventTapEnable(tap: Ref, on: bool);
    pub fn CGEventTapPostEvent(proxy: Ref, e: Ref);
    pub fn CGEventGetFlags(e: Ref) -> u64;
    pub fn CGEventGetIntegerValueField(e: Ref, field: u32) -> i64;
    pub fn CGEventSetIntegerValueField(e: Ref, field: u32, value: i64);
    pub static kCGColorSpaceSRGB: Ref;
    pub static kCGColorSpaceExtendedSRGB: Ref;
    pub fn CGColorSpaceCreateWithName(name: Ref) -> Ref;
    pub fn CGColorSpaceRelease(s: Ref);

    pub fn CGBitmapContextCreate(data: *mut c_void, w: usize, h: usize, bits: usize, row: usize, space: Ref, info: u32) -> Ref;
    pub fn CGBitmapContextCreateImage(ctx: Ref) -> Ref;
    pub fn CGContextRelease(c: Ref);
    pub fn CGContextSetTextPosition(c: Ref, x: f64, y: f64);
    pub fn CGContextDrawImage(c: Ref, r: NSRect, image: Ref);
    pub fn CGContextSaveGState(c: Ref);
    pub fn CGContextRestoreGState(c: Ref);
    pub fn CGContextTranslateCTM(c: Ref, x: f64, y: f64);
    pub fn CGContextScaleCTM(c: Ref, x: f64, y: f64);
    pub fn CGContextSetInterpolationQuality(c: Ref, q: i32);
    pub fn CGContextSetBlendMode(c: Ref, mode: i32);
    pub fn CGContextSetAlpha(c: Ref, a: f64);

    pub fn CGDataProviderCreateWithData(info: *mut c_void, data: *const c_void, size: usize, release: Option<extern "C" fn(*mut c_void, *const c_void, usize)>) -> Ref;
    pub fn CGDataProviderCreateWithCFData(data: Ref) -> Ref;
    pub fn CGDataProviderRelease(p: Ref);
    pub fn CGImageCreate(w: usize, h: usize, bits: usize, bits_px: usize, row: usize, space: Ref, info: u32, provider: Ref, decode: *const f64, interpolate: bool, intent: i32) -> Ref;
    pub fn CGImageCreateWithImageInRect(image: Ref, r: NSRect) -> Ref;
    pub fn CGImageRelease(i: Ref);
    pub fn CGImageGetWidth(i: Ref) -> usize;
    pub fn CGImageGetHeight(i: Ref) -> usize;

    pub fn CGMainDisplayID() -> u32;
    pub fn CGDisplayBounds(d: u32) -> NSRect;
    pub fn CGPreflightScreenCaptureAccess() -> bool;
    pub fn CGRequestScreenCaptureAccess() -> bool;
    pub fn CGWindowListCopyWindowInfo(option: u32, relative: u32) -> Ref;
    pub static kCGWindowBounds: Ref;
    pub static kCGWindowLayer: Ref;
    pub static kCGWindowOwnerPID: Ref;
    pub static kCGWindowOwnerName: Ref;
    pub static kCGWindowName: Ref;
    pub static kCGWindowAlpha: Ref;
    pub static kCGWindowNumber: Ref;
    pub fn CGRectMakeWithDictionaryRepresentation(d: Ref, r: *mut NSRect) -> bool;

    pub fn CGEventCreate(source: Ref) -> Ref;
    pub fn CGEventGetLocation(e: Ref) -> NSPoint;
    pub fn CGEventCreateScrollWheelEvent(source: Ref, units: u32, count: u32, wheel1: i32, ...) -> Ref;
    pub fn CGEventPost(tap: u32, e: Ref);
    pub fn CGPreflightPostEventAccess() -> bool;
    pub fn CGRequestPostEventAccess() -> bool;
    pub fn CGEventSetLocation(e: Ref, p: NSPoint);
    pub fn CGEventCreateKeyboardEvent(source: Ref, key: u16, down: bool) -> Ref;
    pub fn CGEventSetFlags(e: Ref, flags: u64);
    pub fn CGEventCreateMouseEvent(source: Ref, kind: u32, p: NSPoint, button: u32) -> Ref;
    pub fn CGWarpMouseCursorPosition(p: NSPoint) -> i32;
    pub fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
    pub fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
}

#[link(name = "CoreText", kind = "framework")]
extern "C" {
    pub static kCTFontAttributeName: Ref;
    pub fn CTLineCreateWithAttributedString(s: Ref) -> Ref;
    pub fn CTLineGetTypographicBounds(line: Ref, ascent: *mut f64, descent: *mut f64, leading: *mut f64) -> f64;
    pub fn CTLineDraw(line: Ref, ctx: Ref);
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    pub fn AXIsProcessTrusted() -> bool;
    pub fn AXIsProcessTrustedWithOptions(options: Ref) -> bool;
    pub fn AXUIElementCreateApplication(pid: i32) -> Ref;
    pub fn AXUIElementCopyAttributeValue(element: Ref, attribute: Ref, value: *mut Ref) -> i32;
    pub fn AXUIElementIsAttributeSettable(element: Ref, attribute: Ref, settable: *mut u8) -> i32;
    pub fn AXUIElementSetMessagingTimeout(element: Ref, seconds: f32) -> i32;
    pub static kAXTrustedCheckOptionPrompt: Ref;
}

// Carbon's global hotkeys: old, but still the way that needs no permission.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct EventHotKeyID {
    pub signature: u32,
    pub id: u32,
}

#[repr(C)]
pub struct EventTypeSpec {
    pub class: u32,
    pub kind: u32,
}

pub const kEventClassKeyboard: u32 = u32::from_be_bytes(*b"keyb");
pub const kEventHotKeyPressed: u32 = 5;
pub const kEventParamDirectObject: u32 = u32::from_be_bytes(*b"----");
pub const typeEventHotKeyID: u32 = u32::from_be_bytes(*b"hkid");

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    pub fn GetApplicationEventTarget() -> Ref;
    pub fn InstallEventHandler(target: Ref, handler: extern "C" fn(Ref, Ref, *mut c_void) -> i32, n: usize, list: *const EventTypeSpec, user: *mut c_void, out: *mut Ref) -> i32;
    pub fn RegisterEventHotKey(code: u32, mods: u32, id: EventHotKeyID, target: Ref, options: u32, out: *mut Ref) -> i32;
    pub fn UnregisterEventHotKey(hk: Ref) -> i32;
    pub fn GetEventParameter(event: Ref, name: u32, kind: u32, actual: *mut u32, size: usize, actual_size: *mut usize, out: *mut c_void) -> i32;
}

/// sRGB: the colour space every buffer of Skyshot is in.
/// (made once for the whole program, whichever thread asks first; it lives as long as Skyshot)
pub fn srgb() -> Ref {
    static SPACE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *SPACE.get_or_init(|| unsafe { CGColorSpaceCreateWithName(kCGColorSpaceSRGB) as usize }) as Ref
}

/// A Core Foundation object that this code holds one reference to: released when dropped, on
/// whichever thread that happens, so that none is lost on an early return or a timeout.
pub struct Owned(pub Ref);
unsafe impl Send for Owned {}

impl Owned {
    /// Takes a reference of its own to an object that is only lent.
    pub fn retain(r: Ref) -> Option<Owned> {
        (!r.is_null()).then(|| Owned(unsafe { CFRetain(r) }))
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}
