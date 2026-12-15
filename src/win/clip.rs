//! The clipboard on Windows: copied text goes into the clipboard history (src/history.rs) and,
//! with sharing (src/sync), to the other computers of the group; theirs is put on this
//! clipboard.
//!
//! Windows tells the tray window when the clipboard changes (WM_CLIPBOARDUPDATE). What a
//! password manager marks as private is never sent. Text that arrives is handed from the
//! connection's thread to the main one, and put on the clipboard there.

use crate::{config, sync};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// A clip came from another computer; wParam carries it (to the tray window).
pub const WM_SYNC_CLIP: u32 = WM_APP + 7;
/// A screenshot came from another computer (to the tray window; it waits in PICTURE).
pub const WM_SYNC_PICTURE: u32 = WM_APP + 8;
/// A picture came to be pinned on this screen.
pub const WM_SYNC_PIN: u32 = WM_APP + 9;

/// The pictures that came to be pinned and wait for the main thread, with where each is from.
static TO_PIN: std::sync::Mutex<Vec<(Vec<u8>, String)>> = std::sync::Mutex::new(Vec::new());

/// (on a connection's thread) Hands the picture to be pinned to the main thread.
fn arrived_pin(png: Vec<u8>, from: String) {
    let mut q = TO_PIN.lock().unwrap_or_else(|e| e.into_inner());
    // (no more wait than can be pinned)
    if q.len() < crate::ui::pin::MAX {
        q.push((png, from));
    }
    drop(q);
    unsafe {
        PostMessageW(TRAY.load(Ordering::SeqCst) as HWND, WM_SYNC_PIN, 0, 0);
    }
}

/// (main thread) The pictures that came to be pinned are pinned.
pub fn deliver_pins() {
    let all: Vec<(Vec<u8>, String)> = std::mem::take(&mut *TO_PIN.lock().unwrap_or_else(|e| e.into_inner()));
    for (png, from) in all {
        if config::get().share_pins && sync::active() {
            super::pin::arrived(&png, &from);
        }
    }
}
pub const WM_CLIPBOARDUPDATE: u32 = 0x031D;
const CF_UNICODETEXT: u32 = 13;

static TRAY: AtomicIsize = AtomicIsize::new(0);
/// Clips that came in, waiting for the main thread (a few at most: older ones go), each with
/// the name of the computer it came from.
static INBOX: std::sync::Mutex<std::collections::VecDeque<(String, String)>> = std::sync::Mutex::new(std::collections::VecDeque::new());
/// The newest screenshot that came in, waiting for the main thread, and where it came from.
static PICTURE: std::sync::Mutex<Option<(Vec<u8>, String)>> = std::sync::Mutex::new(None);
/// The clipboard's sequence number right after Skyshot itself put a clip there: that change
/// is not sent back.
static OURS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Starts listening to the clipboard on the tray window, and takes the clips that arrive.
pub fn start(tray: HWND) {
    TRAY.store(tray as isize, Ordering::SeqCst);
    unsafe {
        AddClipboardFormatListener(tray);
    }
    sync::on_clip(arrived);
    sync::on_picture(arrived_picture);
    sync::on_pin(arrived_pin);
    sync::on_removed(super::devices::taken_out);
    sync::take_pictures(config::get().share_pictures);
    sync::take_pins(config::get().share_pins);
    crate::sync::take_text(config::get().share_clip);
}

/// (on a connection's thread) Hands the screenshot to the main thread.
fn arrived_picture(png: Vec<u8>, from: String) {
    *PICTURE.lock().unwrap_or_else(|e| e.into_inner()) = Some((png, from));
    unsafe {
        PostMessageW(TRAY.load(Ordering::SeqCst) as HWND, WM_SYNC_PICTURE, 0, 0);
    }
}

/// (main thread) A screenshot that came in goes on the clipboard, as a picture and as a PNG;
/// with the notes on, its card slides in at the corner and says where it came from.
pub fn deliver_picture() {
    let Some((png, from)) = PICTURE.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    if !config::get().share_pictures || !sync::active() {
        return;
    }
    if let Some(img) = crate::output::decode_png(&png) {
        let tray = TRAY.load(Ordering::SeqCst) as HWND;
        // (what came from the group stays with the group, as with text: Windows' cloud
        // clipboard is told not to take it further, in the same opening of the clipboard
        // that puts the picture there)
        // (the number is this write's own, read while the clipboard was still held: a copy
        // made here right after it is not taken for it)
        if let Some(seq) = super::files::copy_marked(tray, &img, Some(&png), true) {
            OURS.store(seq, Ordering::SeqCst);
            if config::get().toasts && super::signal::may_show() {
                crate::sound::play(crate::sound::Sound::TextCopied);
                super::thumb::show_from(img, &from);
            }
        }
    }
}

/// A screenshot Skyshot copied here: to the other computers too, when sharing is on.
pub fn share_picture(png: Vec<u8>) {
    if config::get().share_pictures && sync::active() {
        sync::send_picture(png);
    }
}

/// (on a connection's thread) Hands the text to the main thread.
fn arrived(text: String, from: String) {
    {
        let mut q = INBOX.lock().unwrap_or_else(|e| e.into_inner());
        q.push_back((text, from));
        while q.len() > 4 {
            q.pop_front();
        }
    }
    // (the message only wakes the main thread; it carries nothing)
    unsafe {
        PostMessageW(TRAY.load(Ordering::SeqCst) as HWND, WM_SYNC_CLIP, 0, 0);
    }
}

/// (main thread) A clip that arrived goes on the clipboard, with Windows' line ends; with the
/// notes on, a small chip near the corner says where it came from (nothing more: text comes
/// often, and must not be in the way).
pub fn deliver() {
    // (the newest one: the clipboard holds one thing)
    let Some((text, from)) = INBOX.lock().unwrap_or_else(|e| e.into_inner()).drain(..).last() else { return };
    // (no sound: text comes often, from the other computer's every copy, and a click for each
    // was heard as clicks out of nowhere; the quiet chip says it, owner's report, 15 Dec 2026)
    if config::get().share_clip && sync::active() && set_text(&text.replace('\n', "\r\n"), false) && config::get().toasts {
        super::signal::chip_near_corner(&super::signal::text_from(&from));
    }
}

/// (main thread) The clipboard changed: text goes into the history and to the other computers.
pub fn changed() {
    // (not the change Skyshot made itself: that one is taken care of where it is made)
    if unsafe { GetClipboardSequenceNumber() } == OURS.load(Ordering::SeqCst) {
        return;
    }
    if let Some(t) = read_text() {
        copied(&t);
    }
}

/// Text copied on this computer: to the top of the history, and out to the group.
fn copied(t: &str) {
    crate::history::add(t, None);
    if config::get().share_clip && sync::active() {
        sync::send_text(t);
    }
}

/// (main thread) Puts an entry of the clipboard history back on the clipboard, as if it was
/// copied here.
pub fn copy_again(text: &str) -> bool {
    let ok = set_text(&text.replace("\r\n", "\n").replace('\n', "\r\n"), true);
    if ok {
        copied(text);
    }
    ok
}

/// Another program may hold the clipboard for a moment: a few tries.
unsafe fn open(owner: HWND) -> bool {
    for _ in 0..8 {
        if OpenClipboard(owner) != 0 {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    false
}

fn format(name: &str) -> u32 {
    let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    unsafe { RegisterClipboardFormatW(w.as_ptr()) }
}

/// The clipboard's text, unless there is none or it is marked private (a password manager
/// marks what it copies so that clipboard history and cloud clipboards leave it alone).
fn read_text() -> Option<String> {
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            return None;
        }
        let exclude = format("ExcludeClipboardContentFromMonitorProcessing");
        let history = format("CanIncludeInClipboardHistory");
        let cloud = format("CanUploadToCloudClipboard");
        if !open(null_mut()) {
            return None;
        }
        let mut private = IsClipboardFormatAvailable(exclude) != 0;
        // (each a DWORD: 0 means "keep out of the history" or "not to other devices")
        for f in [history, cloud] {
            if !private && IsClipboardFormatAvailable(f) != 0 {
                let h = GetClipboardData(f);
                // (a mark that cannot be read counts as "keep it here")
                private = true;
                if !h.is_null() && GlobalSize(h) >= 4 {
                    let p = GlobalLock(h) as *const u32;
                    if !p.is_null() {
                        private = std::ptr::read_unaligned(p) == 0;
                        GlobalUnlock(h);
                    }
                }
            }
        }
        let mut out = None;
        if !private {
            let h = GetClipboardData(CF_UNICODETEXT);
            // (too long to be shared: not even read)
            if !h.is_null() && GlobalSize(h) <= sync::proto::CLIP_MAX * 2 + 2 {
                let p = GlobalLock(h) as *const u16;
                if !p.is_null() {
                    let cap = GlobalSize(h) / 2;
                    let mut n = 0;
                    while n < cap && *p.add(n) != 0 {
                        n += 1;
                    }
                    out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
                    GlobalUnlock(h);
                }
            }
        }
        CloseClipboard();
        out
    }
}

/// Puts text on the clipboard. `ours` is text of this computer (from the history); text that
/// came from the group is marked so that Windows' cloud clipboard does not take it further.
fn set_text(text: &str, ours: bool) -> bool {
    let w: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2);
        if h.is_null() {
            return false;
        }
        let p = GlobalLock(h) as *mut u16;
        if p.is_null() {
            GlobalFree(h);
            return false;
        }
        std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
        GlobalUnlock(h);
        if !open(TRAY.load(Ordering::SeqCst) as HWND) {
            GlobalFree(h);
            return false;
        }
        EmptyClipboard();
        let ok = !SetClipboardData(CF_UNICODETEXT, h).is_null();
        // (what came from the group stays with the group: Windows' cloud clipboard is told
        // not to take it further)
        if ok && !ours {
            let no = global_dword(0);
            if !no.is_null() && SetClipboardData(format("CanUploadToCloudClipboard"), no).is_null() {
                GlobalFree(no);
            }
        }
        CloseClipboard();
        if ok {
            OURS.store(GetClipboardSequenceNumber(), Ordering::SeqCst);
        } else {
            GlobalFree(h);
        }
        ok
    }
}

/// A clipboard block holding one DWORD.
unsafe fn global_dword(v: u32) -> windows_sys::Win32::Foundation::HGLOBAL {
    let h = GlobalAlloc(GMEM_MOVEABLE, 4);
    if h.is_null() {
        return h;
    }
    let p = GlobalLock(h) as *mut u32;
    if p.is_null() {
        GlobalFree(h);
        return null_mut();
    }
    std::ptr::write_unaligned(p, v);
    GlobalUnlock(h);
    h
}
