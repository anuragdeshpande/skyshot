//! Text on Windows (see text.rs). Windows rasterises the glyphs (white on black, greyscale
//! anti-aliasing) and that coverage is blended into the BGRA buffer with a real alpha channel,
//! so text also works on see-through windows.

use crate::text::Font;
use crate::wide;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi::*;

const SW: i32 = 4096;
const SH: i32 = 256;

struct Tr {
    dc: HDC,
    bits: *mut u8,
    /// The fonts of the interface, by height in pixels and weight: made when first asked for
    /// and kept. (They were four for one scaling, made anew whenever another scaling was asked
    /// for: a menu at a size of its own draws at two scalings in every frame, and made eight
    /// fonts for each.)
    faces: HashMap<(i32, i32), HFONT>,
    /// Fonts for text typed onto a screenshot, by height in pixels.
    sized: HashMap<i32, HFONT>,
}

// One for the whole program, behind a lock. It used to be one for each thread, never given
// back: a program that draws text on many short-lived threads (the unit tests do) ran out of
// Windows' drawing handles, and giving them back as each thread ended crashed now and then.
// SAFETY: a memory drawing context, its picture and fonts are not tied to the thread that
// made them; the lock lets one thread at a time use them.
unsafe impl Send for Tr {}

static TR: std::sync::Mutex<Option<Tr>> = std::sync::Mutex::new(None);



fn make_font(px: i32, weight: i32) -> HFONT {
    let face = wide("Segoe UI Variable Text");
    unsafe { CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 4 /* ANTIALIASED */, 0, face.as_ptr()) }
}

/// Makes the drawing context on a thread of its own that never ends. Windows frees a memory
/// drawing context made from no other when the thread that made it ends; made on whichever
/// thread drew text first (a connection's, a test's), it would go with that thread.
fn make() -> Option<Tr> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("skyshot-text".into())
        .spawn(move || {
            let made = make_here();
            let lives = made.is_some();
            let _ = tx.send(made);
            // (it stays for as long as its context is in use; with nothing made it ends)
            if lives {
                loop {
                    std::thread::park();
                }
            }
        })
        .ok()?;
    rx.recv().ok()?
}

fn make_here() -> Option<Tr> {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = SW;
        bi.bmiHeader.biHeight = -SH;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = null_mut();
        let dib = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if dib.is_null() || bits.is_null() {
            DeleteDC(dc);
            return None;
        }
        SelectObject(dc, dib);
        SetBkMode(dc, 1 /* TRANSPARENT */);
        SetTextColor(dc, 0x00FF_FFFF);
        Some(Tr { dc, bits: bits as *mut u8, faces: HashMap::new(), sized: HashMap::new() })
    }
}

fn with<T>(f: impl FnOnce(&mut Tr) -> T) -> Option<T> {
    let mut t = TR.lock().unwrap_or_else(|e| e.into_inner());
    if t.is_none() {
        *t = make();
    }
    t.as_mut().map(f)
}

/// The font `font` of the interface at scaling `scale`.
fn face(tr: &mut Tr, font: Font, scale: f32) -> HFONT {
    let (px, weight) = [(13.0, 400), (13.0, 600), (11.5, 400), (15.0, 600)][font as usize];
    let px = ((px * scale).round() as i32).clamp(4, 400);
    // (never without end: should very many sizes ever have been asked for, all go and are
    // made again as they are needed; one of them is still selected for drawing, and a font
    // must not be deleted while it is, so the system's own takes its place first)
    if tr.faces.len() >= 160 && !tr.faces.contains_key(&(px, weight)) {
        unsafe {
            SelectObject(tr.dc, GetStockObject(13 /* SYSTEM_FONT */));
            for (_, f) in tr.faces.drain() {
                DeleteObject(f);
            }
        }
    }
    *tr.faces.entry((px, weight)).or_insert_with(|| make_font(px, weight))
}

fn sized(tr: &mut Tr, px: f32) -> HFONT {
    let px = (px.round() as i32).clamp(6, 240);
    *tr.sized.entry(px).or_insert_with(|| make_font(px, 600))
}

unsafe fn measure_with(tr: &Tr, font: HFONT, s: &str) -> (i32, i32) {
    let w: Vec<u16> = s.encode_utf16().collect();
    SelectObject(tr.dc, font);
    let mut sz: SIZE = zeroed();
    GetTextExtentPoint32W(tr.dc, w.as_ptr(), w.len() as i32, &mut sz);
    (sz.cx, sz.cy)
}

unsafe fn draw_with(tr: &Tr, font: HFONT, buf: &mut [u8], bw: i32, bh: i32, x: i32, y: i32, s: &str, rgb: u32, alpha: u8) {
    let w: Vec<u16> = s.encode_utf16().collect();
    SelectObject(tr.dc, font);
    let mut sz: SIZE = zeroed();
    GetTextExtentPoint32W(tr.dc, w.as_ptr(), w.len() as i32, &mut sz);
    // (wider than the picture it is drawn through: in two halves, one after the other. The
    // end of a very long line was simply missing.)
    if sz.cx > SW && s.chars().count() > 1 {
        let half = s.char_indices().nth(s.chars().count() / 2).map(|(i, _)| i).unwrap_or(s.len());
        let (a, b) = s.split_at(half);
        let first = measure_with(tr, font, a).0;
        draw_with(tr, font, buf, bw, bh, x, y, a, rgb, alpha);
        draw_with(tr, font, buf, bw, bh, x + first, y, b, rgb, alpha);
        return;
    }
    let (tw, th) = (sz.cx.min(SW), sz.cy.min(SH));
    if tw <= 0 || th <= 0 {
        return;
    }
    let scratch = std::slice::from_raw_parts_mut(tr.bits, (SW * SH * 4) as usize);
    for j in 0..th {
        let a = (j * SW * 4) as usize;
        scratch[a..a + (tw * 4) as usize].fill(0);
    }
    TextOutW(tr.dc, 0, 0, w.as_ptr(), w.len() as i32);
    GdiFlush();
    let (r, g, b) = ((rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff);
    let light_ink = r * 3 + g * 6 + b > 1275;
    for j in 0..th {
        let dy = y + j;
        if dy < 0 || dy >= bh {
            continue;
        }
        for i in 0..tw {
            let dx = x + i;
            if dx < 0 || dx >= bw {
                continue;
            }
            let cov = scratch[((j * SW + i) * 4 + 1) as usize] as u32;
            if cov == 0 {
                continue;
            }
            // Blended as is, light text on a dark ground comes out thin and dark text on a
            // light ground comes out heavy. So the soft edges are lifted a little for light
            // text and pulled back for dark text, and both keep the weight of the font.
            let cov = if light_ink {
                255 - (255 - cov) * (255 - cov) / 255 * 3 / 10 - (255 - cov) * 7 / 10
            } else {
                cov * 55 / 100 + cov * cov / 255 * 45 / 100
            };
            let a = cov * alpha as u32 / 255;
            let inv = 255 - a;
            let d = &mut buf[((dy * bw + dx) * 4) as usize..((dy * bw + dx) * 4 + 4) as usize];
            d[0] = ((b * a + d[0] as u32 * inv) / 255) as u8;
            d[1] = ((g * a + d[1] as u32 * inv) / 255) as u8;
            d[2] = ((r * a + d[2] as u32 * inv) / 255) as u8;
            d[3] = (a + d[3] as u32 * inv / 255).min(255) as u8;
        }
    }
}

/// Width and height of the text in pixels.
pub fn measure(s: &str, font: Font, scale: f32) -> (i32, i32) {
    with(|t| unsafe {
        let f = face(t, font, scale);
        measure_with(t, f, s)
    })
    .unwrap_or((0, 0))
}

/// Draws the text with its top-left corner at (x, y) into a BGRA buffer of bw x bh pixels.
pub fn draw(buf: &mut [u8], bw: i32, bh: i32, x: i32, y: i32, s: &str, font: Font, rgb: u32, alpha: u8, scale: f32) {
    with(|t| unsafe {
        let f = face(t, font, scale);
        draw_with(t, f, buf, bw, bh, x, y, s, rgb, alpha)
    });
}

/// The same for text of any height in pixels (the text tool).
pub fn measure_px(s: &str, px: f32) -> (i32, i32) {
    with(|t| unsafe {
        let f = sized(t, px);
        measure_with(t, f, s)
    })
    .unwrap_or((0, 0))
}

pub fn draw_px(buf: &mut [u8], bw: i32, bh: i32, x: i32, y: i32, s: &str, px: f32, rgb: u32) {
    with(|t| unsafe {
        let f = sized(t, px);
        draw_with(t, f, buf, bw, bh, x, y, s, rgb, 255)
    });
}
