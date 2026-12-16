//! Output: the cropped picture with its arrows, PNG, and where files go. The clipboard and the
//! folder picker are each system's own (win/files.rs, mac/files.rs).

use crate::draw::Mark;
use std::path::PathBuf;

#[cfg(target_os = "macos")]
pub use crate::mac::files::*;
#[cfg(windows)]
pub use crate::win::files::*;

/// A picture of part of the screen. Pixels are BGRA, top row first; (x, y) is its place on the
/// virtual screen.
pub struct Shot {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub px: Vec<u8>,
}

/// How many pixels the pictures have to the point, in percent (200 on a Retina screen); it is
/// written into the PNG. 0 leaves it out, as on Windows.
pub static PNG_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[derive(Clone)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    /// BGRA, top row first.
    pub px: Vec<u8>,
}

/// Cuts the rectangle (l, t, r, b) out of the shot and draws the arrows over it.
pub fn crop(shot: &Shot, l: i32, t: i32, r: i32, b: i32, arrows: &[Mark]) -> Option<Image> {
    let l = l.clamp(0, shot.w);
    let r = r.clamp(0, shot.w);
    let t = t.clamp(0, shot.h);
    let b = b.clamp(0, shot.h);
    if r <= l || b <= t {
        return None;
    }
    let (w, h) = ((r - l) as usize, (b - t) as usize);
    let mut px = vec![0u8; w * h * 4];
    let sw = shot.w as usize;
    // The marks are drawn where the overlay draws them: at the screen's own coordinates, kept
    // to the selection; the rectangle is cut out of that. Drawn on the cut-out piece instead, a
    // smooth edge came out a shade different in a pixel or two. They are drawn on the top left
    // part of the picture that holds the selection and every mark whole, with room to spare
    // (`marked_part`): the same coordinates, nothing cut off that the whole picture keeps, so
    // the same pixels, without a copy of the whole screen (all of a 4K screen for a small
    // area with one arrow; three screens of it with three monitors).
    let (mut marked, mut mw): (Vec<u8>, usize) = (Vec::new(), sw);
    if !arrows.is_empty() {
        let (gw, gh) = marked_part(shot.w, shot.h, r, b, arrows);
        marked = Vec::with_capacity(gw * gh * 4);
        for row in shot.px.chunks_exact(sw * 4).take(gh) {
            marked.extend_from_slice(&row[..gw * 4]);
        }
        mw = gw;
        if let Some(mut pm) = tiny_skia::PixmapMut::from_bytes(&mut marked, gw as u32, gh as u32) {
            // (the spotlights dim the rest of the picture, under everything else drawn on it)
            crate::draw::draw_spots(&mut pm, arrows, (l as f32, t as f32, r as f32, b as f32), 0.0, 0.0, 1.0);
            for a in arrows {
                crate::draw::draw_mark_in(&mut pm, a, 0.0, 0.0, 1.0, Some((l, t, r, b)));
            }
        }
    }
    let from: &[u8] = if marked.is_empty() { &shot.px } else { &marked };
    for row in 0..h {
        let s = ((t as usize + row) * mw + l as usize) * 4;
        px[row * w * 4..(row + 1) * w * 4].copy_from_slice(&from[s..s + w * 4]);
    }
    Some(Image { w: w as u32, h: h as u32, px })
}

/// The width and height of the top left part of a picture of `sw` x `sh` that marks are drawn
/// on for `crop`: past the selection's right and bottom edges (`r`, `b`) and past all that
/// each mark can reach, with room to spare; the whole picture where that is further than its
/// edge, or a mark's place cannot be told.
fn marked_part(sw: i32, sh: i32, r: i32, b: i32, marks: &[Mark]) -> (usize, usize) {
    let (mut right, mut bottom) = (r as f32, b as f32);
    for m in marks {
        let (_, _, mut mr, mut mb) = m.bbox();
        // (how far a stroke, a head, a shadow or text can stand out from its box, and more)
        let size = match m {
            Mark::Arrow(a) => {
                let (cx, cy) = a.ctrl();
                (mr, mb) = (mr.max(cx), mb.max(cy));
                a.width
            }
            Mark::Rect { width, .. } | Mark::Shape { width, .. } => *width,
            Mark::Pen { width, marker, .. } => crate::draw::pen_width(*width, *marker),
            Mark::Text { px, .. } | Mark::Callout { px, .. } | Mark::Label { px, .. } => *px,
            Mark::Step { r, .. } => *r,
            Mark::Lens { l, t, r, b, sx, sy } => {
                (mr, mb) = (mr.max(*sx + (r - l).abs() + (b - t).abs()), mb.max(*sy + (r - l).abs() + (b - t).abs()));
                0.0
            }
            Mark::Blur { .. } | Mark::BlurShape { .. } | Mark::Pixel { .. } | Mark::Spot { .. } => 0.0,
        };
        let reach = 64.0 + 8.0 * size;
        let (mr, mb) = (mr + reach, mb + reach);
        if !(mr.is_finite() && mb.is_finite()) {
            return (sw as usize, sh as usize);
        }
        (right, bottom) = (right.max(mr), bottom.max(mb));
    }
    ((right.ceil() as i64).clamp(r as i64, sw as i64) as usize, (bottom.ceil() as i64).clamp(b as i64, sh as i64) as usize)
}

/// Makes everything outside the freeform outline `pts` (in the picture's own pixels)
/// see-through: alpha 0 and white there, so that whatever ignores the alpha shows white; along
/// the edge the alpha is how much of the pixel is inside, for a smooth edge. Every other pixel
/// is made fully opaque.
pub fn cut_out(img: &mut Image, pts: &[(f32, f32)]) {
    let Some(cover) = crate::draw::outline_cover(pts, 0.0, 0.0, img.w, img.h) else { return };
    for (p, &c) in img.px.chunks_exact_mut(4).zip(&cover) {
        if c == 0 {
            p.copy_from_slice(&[255, 255, 255, 0]);
        } else {
            p[3] = c;
        }
    }
}

/// The edge a freeform area can be given (`config.cut_edge`): 0 none, 1 a white line along
/// its outline, 2 the line and a soft shadow under it, as a sticker.
pub const EDGES: [&str; 3] = ["none", "line", "line and shadow"];

/// A freeform area (made by `cut_out`, its outline `pts` in its own pixels) with an edge of
/// the kind `kind` (see `EDGES`), `s` pixels to the unit: the picture grows by the room the
/// edge needs on every side. Kind 0 gives it back as it is.
pub fn with_edge(img: &Image, pts: &[(f32, f32)], kind: u8, s: f32) -> Image {
    if kind == 0 || pts.len() < 3 {
        return img.clone();
    }
    let line = (3.0 * s).max(2.0);
    let m = if kind >= 2 { (16.0 * s).ceil() } else { line.ceil() };
    let (w, h) = (img.w + 2 * m as u32, img.h + 2 * m as u32);
    let Some(mut pm) = tiny_skia::Pixmap::new(w, h) else { return img.clone() };
    let moved: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| (x + m, y + m)).collect();
    if let Some(path) = crate::draw::outline_path(&moved, 0.0, 0.0) {
        let id = tiny_skia::Transform::identity();
        if kind >= 2 {
            // (a soft shadow, a little below: the shape widened step by step, fainter outward)
            let down = tiny_skia::Transform::from_translate(0.0, 3.0 * s);
            for i in (1..=7).rev() {
                let st = tiny_skia::Stroke { width: line + 2.0 * i as f32 * s, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
                let a = (10.0 * (1.0 - i as f32 / 8.0)).round().max(2.0) as u8;
                pm.stroke_path(&path, &crate::draw::paint(0x000000, a), &st, down, None);
            }
            pm.fill_path(&path, &crate::draw::paint(0x000000, 60), tiny_skia::FillRule::Winding, down, None);
        }
        if let Some(pic) = crate::ui::pin::prepare_clear(img) {
            pm.draw_pixmap(m as i32, m as i32, pic.as_ref(), &tiny_skia::PixmapPaint::default(), id, None);
        }
        let st = tiny_skia::Stroke { width: line, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
        pm.stroke_path(&path, &crate::draw::paint(0xffffff, 255), &st, id, None);
    }
    // (back to plain alpha; see-through pixels white, as `cut_out` leaves them)
    let mut px = pm.take();
    for p in px.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a == 0 {
            p.copy_from_slice(&[255, 255, 255, 0]);
        } else if a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Image { w, h, px }
}

/// The picture laid on white: what has no see-through pixels (a bitmap on the clipboard, a
/// PDF, paper) shows a freeform area this way.
pub fn on_white(img: &Image) -> Image {
    let mut px = img.px.clone();
    for p in px.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
            }
            p[3] = 255;
        }
    }
    Image { w: img.w, h: img.h, px }
}

/// A freeform area as PNG: with its see-through pixels (RGBA), at the density of the last
/// capture.
pub fn encode_png_clear(img: &Image) -> Option<Vec<u8>> {
    encode_png_clear_at(img, PNG_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

/// The same with the picture's own density, in percent (see `encode_png_at`).
pub fn encode_png_clear_at(img: &Image, scale: u32) -> Option<Vec<u8>> {
    encode_rows(img, scale, true)
}

/// A capture written as a file of the kind `ext`: a freeform area (`clear`) keeps its
/// see-through pixels in a PNG and is laid on white in a PDF.
pub fn encode_cut_at(img: &Image, ext: &str, clear: bool, scale: u32) -> Option<Vec<u8>> {
    match (clear, ext) {
        (false, _) => encode_as_at(img, ext, scale),
        (true, "pdf") => encode_pdf_at(&on_white(img), scale),
        (true, _) => encode_png_clear_at(img, scale),
    }
}

/// The same at the density of the last capture.
pub fn encode_cut(img: &Image, ext: &str, clear: bool) -> Option<Vec<u8>> {
    encode_cut_at(img, ext, clear, PNG_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

/// Lossless PNG (RGB, 8 bits per channel), with the density of the last capture (`PNG_SCALE`).
pub fn encode_png(img: &Image) -> Option<Vec<u8>> {
    encode_png_at(img, PNG_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

/// The same with the picture's own density, in percent (200 for a Retina picture; 100 or less
/// leaves it out): for a picture that was taken earlier, on another screen.
pub fn encode_png_at(img: &Image, scale: u32) -> Option<Vec<u8>> {
    encode_rows(img, scale, false)
}

/// Rows of the picture packed at a time (`encode_rows`).
const PNG_BAND: usize = 32;

/// A PNG of the picture, RGB or with its see-through pixels (`alpha`): packed a band of rows at a
/// time, as it is turned from BGRA, straight into the file. (No second copy of the whole picture
/// in the file's own layout, nor of the packed data: a 4K picture needed 30 MB more for that.)
fn encode_rows(img: &Image, scale: u32, alpha: bool) -> Option<Vec<u8>> {
    let (w, n) = (img.w as usize, if alpha { 4 } else { 3 });
    if img.px.len() != w * img.h as usize * 4 {
        return None;
    }
    let mut out = Vec::with_capacity(img.px.len() / 8);
    {
        let mut enc = png::Encoder::new(&mut out, img.w, img.h);
        enc.set_color(if alpha { png::ColorType::Rgba } else { png::ColorType::Rgb });
        enc.set_depth(png::BitDepth::Eight);
        // (lossless either way; the fast setting saves a 4K picture several times quicker for a
        // slightly larger file)
        enc.set_compression(png::Compression::Fast);
        // (a Retina picture says so, as the Mac's own screenshots do, and shows at its real size)
        if scale > 100 {
            let ppm = (72.0 * scale as f64 / 100.0 / 0.0254).round() as u32;
            enc.set_pixel_dims(Some(png::PixelDimensions { xppu: ppm, yppu: ppm, unit: png::Unit::Meter }));
        }
        let mut wr = enc.write_header().ok()?;
        let mut st = wr.stream_writer_with_size(1 << 20).ok()?;
        let mut band = vec![0u8; w * n * PNG_BAND];
        for rows in img.px.chunks(w * 4 * PNG_BAND) {
            let len = rows.len() / 4 * n;
            if alpha {
                for (d, p) in band[..len].as_chunks_mut::<4>().0.iter_mut().zip(rows.as_chunks::<4>().0) {
                    *d = [p[2], p[1], p[0], p[3]];
                }
            } else {
                for (d, p) in band[..len].as_chunks_mut::<3>().0.iter_mut().zip(rows.as_chunks::<4>().0) {
                    *d = [p[2], p[1], p[0]];
                }
            }
            std::io::Write::write_all(&mut st, &band[..len]).ok()?;
        }
        st.finish().ok()?;
        wr.finish().ok()?;
    }
    Some(out)
}

/// The width and height a PNG says it has, without unpacking it.
pub fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    let reader = png::Decoder::new(std::io::Cursor::new(data)).read_info().ok()?;
    let info = reader.info();
    Some((info.width, info.height))
}

/// A PNG back to a picture (BGRA); None when it is not one this can read. Unpacked a row at
/// a time, so that only the picture itself is held, not a second copy in the file's own layout.
pub fn decode_png(data: &[u8]) -> Option<Image> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let (w, h) = (reader.info().width, reader.info().height);
    if reader.info().interlaced {
        // (rows of an interlaced picture do not come in order; Skyshot never writes one)
        return None;
    }
    let (color, _) = reader.output_color_type();
    let n = match color {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        _ => return None,
    };
    let bytes = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    let mut px = Vec::new();
    px.try_reserve_exact(bytes).ok()?;
    for _ in 0..h {
        let row = reader.next_row().ok()??;
        for p in row.data().chunks_exact(n).take(w as usize) {
            let (r, g, b) = if n >= 3 { (p[0], p[1], p[2]) } else { (p[0], p[0], p[0]) };
            px.extend_from_slice(&[b, g, r, 255]);
        }
    }
    if px.len() != bytes {
        return None;
    }
    Some(Image { w, h, px })
}

/// A PNG back to a picture that keeps its see-through pixels (alpha, not premultiplied), and
/// whether it has any: a freeform area that came from another computer. A picture with none
/// is the same as `decode_png` gives.
pub fn decode_png_clear(data: &[u8]) -> Option<(Image, bool)> {
    let mut img = decode_png(data)?;
    let mut dec = png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let (color, _) = reader.output_color_type();
    let n = match color {
        png::ColorType::Rgba => 4,
        png::ColorType::GrayscaleAlpha => 2,
        _ => return Some((img, false)),
    };
    let w = img.w as usize;
    let mut clear = false;
    for y in 0..img.h as usize {
        let Ok(Some(row)) = reader.next_row() else { return Some((img, false)) };
        for (x, p) in row.data().chunks_exact(n).take(w).enumerate() {
            let a = p[n - 1];
            img.px[(y * w + x) * 4 + 3] = a;
            clear |= a < 255;
        }
    }
    Some((img, clear))
}

/// The picture made smaller to fit in max_w x max_h (each new pixel the average of the ones
/// it covers); a picture that already fits is copied as it is.
pub fn shrink(img: &Image, max_w: u32, max_h: u32) -> Image {
    let k = (max_w as f64 / img.w as f64).min(max_h as f64 / img.h as f64).min(1.0);
    let (w, h) = (((img.w as f64 * k).round() as u32).max(1), ((img.h as f64 * k).round() as u32).max(1));
    let mut px = vec![0u8; w as usize * h as usize * 4];
    for y in 0..h {
        let (y0, y1) = ((y as u64 * img.h as u64 / h as u64) as u32, (((y + 1) as u64 * img.h as u64 / h as u64) as u32).max(1));
        for x in 0..w {
            let (x0, x1) = ((x as u64 * img.w as u64 / w as u64) as u32, (((x + 1) as u64 * img.w as u64 / w as u64) as u32).max(1));
            let (mut sum, mut n) = ([0u64; 3], 0u64);
            // (every second row and column is plenty for a thumbnail of a big picture)
            let step = (((y1 - y0).max(x1 - x0)) / 8).max(1);
            for sy in (y0..y1.max(y0 + 1)).step_by(step as usize) {
                for sx in (x0..x1.max(x0 + 1)).step_by(step as usize) {
                    let i = (sy as usize * img.w as usize + sx as usize) * 4;
                    if i + 2 < img.px.len() {
                        sum[0] += img.px[i] as u64;
                        sum[1] += img.px[i + 1] as u64;
                        sum[2] += img.px[i + 2] as u64;
                        n += 1;
                    }
                }
            }
            let o = (y as usize * w as usize + x as usize) * 4;
            let n = n.max(1);
            px[o..o + 4].copy_from_slice(&[(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, 255]);
        }
    }
    Image { w, h, px }
}

/// The picture as a one-page PDF: the page is the picture's size (a pixel is 0.75 point on
/// Windows, as at 96 dpi; on a Mac a point is a point), and the picture is stored without loss
/// (8-bit RGB, deflated), so it looks exactly as the PNG would.
pub fn encode_pdf(img: &Image) -> Option<Vec<u8>> {
    encode_pdf_at(img, PNG_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

/// The same with the picture's own density, in percent (see `encode_png_at`).
pub fn encode_pdf_at(img: &Image, scale: u32) -> Option<Vec<u8>> {
    let (w, h) = (img.w as usize, img.h as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let mut rgb = Vec::with_capacity(w * h * 3);
    for p in img.px.chunks_exact(4) {
        rgb.extend_from_slice(&[p[2], p[1], p[0]]);
    }
    let data = miniz_oxide::deflate::compress_to_vec_zlib(&rgb, 6);
    drop(rgb);
    let per = if scale > 0 { 100.0 / scale as f64 } else { 0.75 };
    let (pw, ph) = (w as f64 * per, h as f64 * per);
    let content = format!("q {pw:.3} 0 0 {ph:.3} 0 0 cm /Im0 Do Q");

    let mut out: Vec<u8> = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    let mut obj = |out: &mut Vec<u8>, body: &[u8]| {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    obj(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
    obj(&mut out, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    obj(&mut out, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.3} {ph:.3}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>").as_bytes());
    let mut image = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n", data.len()).into_bytes();
    image.extend_from_slice(&data);
    image.extend_from_slice(b"\nendstream");
    obj(&mut out, &image);
    obj(&mut out, format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).as_bytes());
    obj(&mut out, b"<< /Producer (Skyshot) /Creator (Skyshot) >>");
    // (every entry of the cross-reference table is exactly 20 bytes, line end included)
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for o in &offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).as_bytes());
    Some(out)
}

/// The picture packed as the file kind asked for: "pdf", or else PNG.
/// A picture packed for a file of this kind ("pdf", else PNG), with its own density in
/// percent (see `encode_png_at`).
#[cfg_attr(windows, allow(dead_code))]
pub fn encode_as_at(img: &Image, ext: &str, scale: u32) -> Option<Vec<u8>> {
    if ext == "pdf" {
        encode_pdf_at(img, scale)
    } else {
        encode_png_at(img, scale)
    }
}

pub fn encode_as(img: &Image, ext: &str) -> Option<Vec<u8>> {
    if ext == "pdf" {
        encode_pdf(img)
    } else {
        encode_png(img)
    }
}

/// "Screenshot 7.png": one more than the highest number already used in the folder by files
/// named "<prefix> <number>" (whatever their extension), starting from 1.
pub fn numbered(dir: &std::path::Path, prefix: &str, ext: &str) -> String {
    let want = prefix.to_lowercase() + " ";
    let mut top = 0u64;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name);
            if let Some(n) = stem.strip_prefix(&want).and_then(|n| n.trim().parse::<u64>().ok()) {
                top = top.max(n);
            }
        }
    }
    format!("{} {}.{}", prefix, top.saturating_add(1), ext)
}

/// The next free numbered name in `dir`, taken by creating the file at once (empty): two
/// Skyshots saving into the same folder at the same moment, on one computer or two sharing
/// a folder, cannot pick the same name.
pub fn reserve(dir: &std::path::Path, prefix: &str, ext: &str) -> PathBuf {
    for _ in 0..50 {
        let p = dir.join(numbered(dir, prefix, ext));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(_) => return p,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            // (the folder cannot be written: the save that follows says so)
            Err(_) => return p,
        }
    }
    // Every numbered name it tried is taken (the numbers have run out, or others keep taking
    // them): a name of its own, never a file that is already there.
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    for n in 0..1000u32 {
        let p = dir.join(format!("{prefix} {secs}-{n}.{ext}"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(_) => return p,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return p,
        }
    }
    dir.join(format!("{prefix} {secs}-{:016x}.{ext}", u64::from_le_bytes(crate::sync::proto::random())))
}

/// What the save dialog came to.
pub enum Saved {
    To(PathBuf),
    /// The user chose Cancel.
    Cancelled,
    /// The dialog could not be shown or gave no place: nothing was chosen, nothing is lost.
    Failed,
}

/// Why there is no place for the next file.
#[cfg_attr(test, derive(Debug, PartialEq))]
pub enum Unplaced {
    /// The user cancelled the save dialog.
    Cancelled,
    /// The save dialog could not be shown, or gave no place: nothing was chosen.
    NoDialog,
    /// A portable copy's own folder (in "Skyshot data") cannot be made: nothing is saved
    /// anywhere else instead without a word.
    Unavailable(PathBuf),
}

/// Where the next file goes: the folder chosen in the panel under the next free number, or,
/// with "Ask where to save each file" on, wherever the system's save dialog is told (it opens
/// in that folder with that name filled in). None when the dialog was cancelled, or when a
/// portable copy's own folder cannot be made (that is said here).
/// `owner` is the window the dialog belongs to (0 for none).
pub fn target(videos: bool, prefix: &str, ext: &str, owner: isize) -> Option<PathBuf> {
    match place(videos, prefix, ext, owner) {
        Ok(p) => Some(p),
        Err(Unplaced::Unavailable(dir)) => {
            unavailable(&dir);
            None
        }
        Err(_) => None,
    }
}

/// `target`, saying why there is no place.
pub fn place(videos: bool, prefix: &str, ext: &str, owner: isize) -> Result<PathBuf, Unplaced> {
    let dir = if videos { videos_place() } else { pictures_place() };
    let cfg = crate::config::get();
    // The folder chosen in Settings cannot be used (a drive that is not there, a folder that
    // may not be written): the file goes to the usual folder, and that is said, not done quietly.
    let wanted = if videos { cfg.videos_dir } else { cfg.shots_dir };
    if let Ok(dir) = &dir {
        if !wanted.is_empty() && crate::test_env("SKYSHOT_OUT_DIR").is_none() && *dir != PathBuf::from(&wanted) {
            crate::notify("The chosen folder is not available", &format!("Saving to {} instead", dir.display()));
        }
    }
    let dir = match dir {
        Ok(dir) => dir,
        // (asked where each file goes, the user chooses: the dialog opens in "Skyshot data")
        Err(dir) if cfg.ask_save => dir.parent().map(|p| p.to_path_buf()).unwrap_or(dir),
        Err(dir) => return Err(Unplaced::Unavailable(dir)),
    };
    if cfg.ask_save {
        let name = numbered(&dir, prefix, ext);
        match save_dialog(&dir, &name, ext, owner) {
            Saved::To(p) => Ok(p),
            Saved::Cancelled => Err(Unplaced::Cancelled),
            Saved::Failed => Err(Unplaced::NoDialog),
        }
    } else {
        Ok(reserve(&dir, prefix, ext))
    }
}

/// Says that a portable copy's own folder `dir` cannot be made, so nothing was put there.
pub fn unavailable(dir: &std::path::Path) {
    crate::notify("Can't write to Skyshot data", &format!("{} could not be made, so nothing was saved there. Choose a folder in Settings.", dir.display()));
}

/// A recording is written into the recordings folder as it goes. With "Ask where to save each
/// file" on, the finished file is moved to where the save dialog says. Cancelling the dialog
/// means the recording is not wanted: it is deleted. (A dialog that failed is not a cancel:
/// the recording stays in the folder.) Returns where the file is now, or None when it was
/// thrown away.
pub fn ask_where_recording(path: PathBuf) -> Option<PathBuf> {
    if !crate::config::get().ask_save {
        return Some(path);
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
    let dir = path.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // (while the dialog is up the file waits under another name: offered its own name in its
    // own folder, the dialog would ask whether to replace it)
    // (a name of its own each time: a recording left waiting by a dialog that never came
    // back, with the same name, was written over by the next one)
    let held = dir.join(format!(".{name}.{:016x}.saving", u64::from_le_bytes(crate::sync::proto::random())));
    let parked = std::fs::rename(&path, &held).is_ok();
    let from = if parked { held } else { path.clone() };
    // (its own name back, when it waited under another: never over a file that took the name
    // meanwhile, such as the next recording)
    let back = |from: PathBuf| if parked { put_back(&from, &path).unwrap_or(from) } else { from };
    let to = match save_dialog(&dir, &name, &ext, 0) {
        Saved::To(p) => p,
        Saved::Cancelled => {
            if std::fs::remove_file(&from).is_ok() || !from.exists() {
                return None;
            }
            // (it could not be deleted: it is still there, and the note says where)
            return Some(back(from));
        }
        // (the dialog failed: the recording stays in its folder)
        Saved::Failed => return Some(back(from)),
    };
    if to == path && parked {
        // (the folder and name it had: as putting it back)
        return Some(back(from));
    }
    if to != from && (std::fs::rename(&from, &to).is_ok() || copy_whole(&from, &to)) {
        return Some(to);
    }
    // (it could not go where it was sent: back under its own name, or where it waited)
    Some(back(from))
}

/// Gives a file that waited under another name its own name back. A file that has taken the
/// name meanwhile is never replaced: then it gets the next free name beside it ("Recording 1
/// (2).mp4"). None when it could not be moved at all (it is where it was).
fn put_back(from: &std::path::Path, path: &std::path::Path) -> Option<PathBuf> {
    let stem = path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut to = path.to_path_buf();
    for n in 2..=100 {
        // (the name is taken by making an empty file there, which fails when one exists:
        // then the recording is moved onto its own empty file, and onto nothing else)
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&to) {
            Ok(reserved) => {
                // (closed first: not every disk lets a file be moved onto one that is open)
                drop(reserved);
                if std::fs::rename(from, &to).is_ok() {
                    return Some(to);
                }
                let _ = std::fs::remove_file(&to);
                return None;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => to = path.with_file_name(format!("{stem} ({n}){ext}")),
            Err(_) => return None,
        }
    }
    None
}

/// Copies a file to another disk: into a temporary file beside the place it goes, then put
/// in place; only then is the original removed. A failure halfway leaves both as they were.
fn copy_whole(from: &std::path::Path, to: &std::path::Path) -> bool {
    // (a name of its own beside the place it goes, so that no file already there is touched)
    let name = to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let part = to.with_file_name(format!(".{name}.{:016x}.part", u64::from_le_bytes(crate::sync::proto::random())));
    // (opened for writing to be put on the disk: Windows refuses that through a read-only handle)
    let on_disk = |p: &std::path::Path| std::fs::OpenOptions::new().write(true).open(p).and_then(|f| f.sync_all()).is_ok();
    let ok = std::fs::copy(from, &part).is_ok() && on_disk(&part) && std::fs::rename(&part, to).is_ok();
    if !ok {
        let _ = std::fs::remove_file(&part);
        return false;
    }
    let _ = std::fs::remove_file(from);
    true
}

fn chosen(dir: &str) -> Option<PathBuf> {
    // (the test runs keep their files out of the real folders: SKYSHOT_OUT_DIR)
    if let Some(d) = crate::test_env("SKYSHOT_OUT_DIR") {
        return Some(PathBuf::from(d));
    }
    if dir.is_empty() {
        return None;
    }
    let p = PathBuf::from(dir);
    std::fs::create_dir_all(&p).ok().map(|_| p)
}

/// Where screenshots go: the folder chosen in the panel, or Pictures\Skyshot.
/// (A portable copy's: "Skyshot data\Screenshots" until a folder is chosen, and never
/// Pictures instead: should it not be made, that folder all the same, where nothing can be
/// written. `pictures_place` says so.)
pub fn pictures_dir() -> PathBuf {
    pictures_place().unwrap_or_else(|dir| dir)
}

/// Where recordings go: the folder chosen in the panel, or Videos\Skyshot.
/// (A portable copy's: "Skyshot data\Recordings" until a folder is chosen; as above.)
pub fn videos_dir() -> PathBuf {
    videos_place().unwrap_or_else(|dir| dir)
}

/// `pictures_dir`, or Err with a portable copy's own folder when it cannot be made.
pub fn pictures_place() -> Result<PathBuf, PathBuf> {
    place_of(&crate::config::get().shots_dir, false)
}

/// `videos_dir`, or Err with a portable copy's own folder when it cannot be made.
pub fn videos_place() -> Result<PathBuf, PathBuf> {
    place_of(&crate::config::get().videos_dir, true)
}

fn place_of(chosen_dir: &str, videos: bool) -> Result<PathBuf, PathBuf> {
    if let Some(d) = chosen(chosen_dir) {
        return Ok(d);
    }
    match crate::config::portable_out(videos) {
        Some(out) => out,
        None => Ok(default_dir(videos)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = crate::config::dir().join(name);
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_recording_put_back_takes_its_own_name_when_it_is_free() {
        let d = folder("put back, free");
        let (from, path) = (d.join(".Recording 1.mp4.0001.saving"), d.join("Recording 1.mp4"));
        std::fs::write(&from, b"first").unwrap();
        assert_eq!(put_back(&from, &path), Some(path.clone()));
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        assert!(!from.exists());
    }

    #[test]
    fn a_recording_put_back_never_replaces_the_one_that_took_its_name() {
        let d = folder("put back, taken");
        let (from, path) = (d.join(".Recording 1.mp4.0001.saving"), d.join("Recording 1.mp4"));
        std::fs::write(&from, b"first").unwrap();
        // (the next recording took the name while the first one's dialog was open)
        std::fs::write(&path, b"second").unwrap();
        let to = put_back(&from, &path).expect("a place");
        assert_eq!(to, d.join("Recording 1 (2).mp4"));
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert_eq!(std::fs::read(&to).unwrap(), b"first");
        assert!(!from.exists());
        // (and a third finds the next name)
        std::fs::write(&from, b"third").unwrap();
        assert_eq!(put_back(&from, &path), Some(d.join("Recording 1 (3).mp4")));
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
    }

    /// A portable copy whose own folders cannot be made ("Screenshots" and "Recordings" are
    /// files in "Skyshot data"): nothing goes to Pictures or Videos instead without a word.
    /// A folder chosen in Settings is used as ever.
    #[test]
    fn a_portable_copy_never_saves_outside_its_folder_without_a_word() {
        let _lock = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = folder("portable, blocked");
        let data = d.join(crate::config::PORTABLE_FOLDER);
        std::fs::create_dir(&data).unwrap();
        for name in ["Screenshots", "Recordings"] {
            std::fs::write(data.join(name), b"").unwrap();
        }
        crate::config::PORTABLE_MADE_UP.with(|p| *p.borrow_mut() = Some(data.clone()));
        let (shots, films) = (data.join("Screenshots"), data.join("Recordings"));
        // ("not portable" and "portable, but its folder cannot be made" are told apart)
        assert_eq!(crate::config::portable_out(false), Some(Err(shots.clone())));
        assert_eq!(crate::config::portable_out(true), Some(Err(films.clone())));
        assert_eq!((pictures_place(), videos_place()), (Err(shots.clone()), Err(films.clone())));
        // (where a file would go is that folder, never Pictures or Videos)
        assert_eq!((pictures_dir(), videos_dir()), (shots.clone(), films.clone()));
        // and the save says so, with nothing written anywhere
        assert_eq!(place(false, "Screenshot", "png", 0), Err(Unplaced::Unavailable(shots.clone())));
        assert_eq!(place(true, "Recording", "mp4", 0), Err(Unplaced::Unavailable(films.clone())));
        assert!(std::fs::metadata(&shots).unwrap().is_file() && std::fs::read_dir(&data).unwrap().count() == 2);
        // A folder chosen in Settings is used as ever.
        let mine = folder("portable, chosen");
        crate::config::update(|c| c.shots_dir = mine.to_string_lossy().to_string());
        assert_eq!(pictures_place(), Ok(mine.clone()));
        let p = place(false, "Screenshot", "png", 0).expect("a place");
        assert_eq!(p, mine.join("Screenshot 1.png"));
        crate::config::update(|c| c.shots_dir = String::new());
        // (once the folder can be made, it is)
        std::fs::remove_file(&shots).unwrap();
        assert_eq!(pictures_place(), Ok(shots.clone()));
        assert!(shots.is_dir());
        crate::config::PORTABLE_MADE_UP.with(|p| *p.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&mine);
    }

    #[test]
    fn a_picture_says_its_own_density_whatever_the_last_capture_was() {
        let img = Image { w: 4, h: 4, px: vec![128; 64] };
        let plain = encode_png_at(&img, 100).unwrap();
        let retina = encode_png_at(&img, 200).unwrap();
        let has = |d: &[u8]| d.windows(4).any(|w| w == b"pHYs");
        assert!(!has(&plain));
        assert!(has(&retina));
        // (both are the same picture)
        assert_eq!(decode_png(&plain).unwrap().px, decode_png(&retina).unwrap().px);
    }

    /// A picture like a screen: windows of colour with lines of "text" on them, a little noise.
    fn screen_like(w: u32, h: u32) -> Image {
        let mut seed = 0x2545F491u32;
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let (bx, by) = (x / 480, y / 270);
                let text = (y % 24) < 12 && (x / 7 + y / 24 * 3) % 9 < 6 && (seed & 3) != 0;
                let v = if text { [20, 20, 24] } else { [(40 + bx * 23) as u8, (60 + by * 19) as u8, (90 + (bx + by) * 11) as u8] };
                px.extend_from_slice(&[v[0], v[1], v[2], 255]);
            }
        }
        Image { w, h, px }
    }

    /// A PNG packed as it was before `encode_rows`: the whole picture turned first, then packed
    /// in one piece (`alpha`: with its see-through pixels).
    fn whole_png(img: &Image, alpha: bool) -> Vec<u8> {
        let n = if alpha { 4 } else { 3 };
        let mut raw = Vec::with_capacity(img.w as usize * img.h as usize * n);
        for p in img.px.as_chunks::<4>().0 {
            raw.extend_from_slice(&[p[2], p[1], p[0], p[3]][..n]);
        }
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, img.w, img.h);
            enc.set_color(if alpha { png::ColorType::Rgba } else { png::ColorType::Rgb });
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            enc.write_header().unwrap().write_image_data(&raw).unwrap();
        }
        out
    }

    /// The PNG packed a band of rows at a time is the same picture as one packed whole, with and
    /// without its see-through pixels, at any height (a last band that is not whole too), and
    /// no larger.
    #[test]
    fn a_png_packed_by_bands_is_the_same_picture() {
        for (w, h) in [(1, 1), (37, 5), (300, 77), (640, 400)] {
            let mut img = screen_like(w, h);
            for (i, p) in img.px.chunks_exact_mut(4).enumerate() {
                p[3] = (i * 7 % 256) as u8;
            }
            for alpha in [false, true] {
                let ours = if alpha { encode_png_clear_at(&img, 0) } else { encode_png_at(&img, 0) }.unwrap();
                let whole = whole_png(&img, alpha);
                let (a, b) = (decode_png(&ours).unwrap(), decode_png(&whole).unwrap());
                assert_eq!((a.w, a.h), (w, h));
                assert!(a.px == b.px, "{w} x {h}, alpha {alpha}: another picture");
                assert!(ours.len() <= whole.len() + 64, "{w} x {h}: {} bytes, whole {}", ours.len(), whole.len());
            }
        }
        // (a picture whose pixels do not fill it is no PNG)
        assert!(encode_png(&Image { w: 10, h: 10, px: vec![0; 12] }).is_none());
    }

    /// (by hand) How long a 4K screen takes to pack as a PNG, a band of rows at a time and, as it
    /// was, whole; and how large it is:
    /// `cargo test --release png_time -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn png_time() {
        let img = screen_like(3840, 2160);
        for (name, f) in [("by bands", &(|i: &Image| encode_png(i).unwrap()) as &dyn Fn(&Image) -> Vec<u8>), ("whole", &|i: &Image| whole_png(i, false))] {
            let mut times = Vec::new();
            let mut size = 0;
            for _ in 0..9 {
                let t = std::time::Instant::now();
                size = f(&img).len();
                times.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(|a, b| a.total_cmp(b));
            eprintln!("4K PNG {name}: median {:.1} ms, best {:.1} ms, {:.2} MB", times[4], times[0], size as f64 / 1048576.0);
        }
    }

    /// The picture with its marks as `crop` made it before `marked_part`: drawn on a copy of the
    /// whole screen.
    fn crop_on_whole(shot: &Shot, l: i32, t: i32, r: i32, b: i32, marks: &[Mark]) -> Image {
        let mut marked = shot.px.clone();
        {
            let mut pm = tiny_skia::PixmapMut::from_bytes(&mut marked, shot.w as u32, shot.h as u32).unwrap();
            crate::draw::draw_spots(&mut pm, marks, (l as f32, t as f32, r as f32, b as f32), 0.0, 0.0, 1.0);
            for a in marks {
                crate::draw::draw_mark_in(&mut pm, a, 0.0, 0.0, 1.0, Some((l, t, r, b)));
            }
        }
        let whole = Shot { x: 0, y: 0, w: shot.w, h: shot.h, px: marked };
        crop(&whole, l, t, r, b, &[]).unwrap()
    }

    /// Marks of every kind drawn for a picture are the same pixels, to the last one, as when
    /// they were drawn on a copy of the whole screen: in an area in the middle, at the
    /// screen's edges, with marks that run out of the area, past the screen's edge, bent,
    /// very wide, a lens that shows a place far from it.
    #[test]
    fn the_marks_are_drawn_as_on_the_whole_screen() {
        use crate::draw::{Arrow, ShapeKind};
        let (sw, sh) = (900, 600);
        let shot = Shot { x: 0, y: 0, w: sw, h: sh, px: screen_like(sw as u32, sh as u32).px };
        let c = crate::ui::overlay::COLORS[0];
        let marks_at = |x: f32, y: f32| -> Vec<Mark> {
            let mut bent = Arrow::new(x, y, x + 260.0, y + 40.0, c, 6.0);
            (bent.bx, bent.by) = (30.0, 120.0);
            let mut two = Arrow::new(x + 300.0, y + 200.0, x - 40.0, y + 10.0, c, 22.0);
            two.heads = 2;
            vec![
                Mark::Arrow(bent),
                Mark::Arrow(two),
                Mark::Arrow(Arrow::new(x + 10.5, y + 300.3, x + 700.0, y + 520.7, c, 40.0)),
                Mark::Rect { l: x - 20.3, t: y + 5.0, r: x + 140.7, b: y + 90.2, color: c, width: 9.0 },
                Mark::Shape { l: x + 40.0, t: y + 60.0, r: x + 200.5, b: y + 180.0, color: c, width: 7.0, kind: ShapeKind::Star },
                Mark::Shape { l: x + 100.0, t: y - 30.0, r: x + 260.0, b: y + 70.0, color: c, width: 5.0, kind: ShapeKind::Ellipse },
                Mark::Shape { l: x + 150.0, t: y + 150.0, r: x + 230.0, b: y + 240.0, color: c, width: 5.0, kind: ShapeKind::Triangle },
                Mark::Pen { pts: vec![(x, y + 100.0), (x + 50.3, y + 140.0), (x + 90.0, y + 90.6), (x + 400.0, y + 330.0)], color: c, width: 6.0, marker: false },
                Mark::Pen { pts: vec![(x + 20.0, y + 200.0), (x + 300.0, y + 210.0)], color: c, width: 10.0, marker: true },
                Mark::Text { x: x + 30.4, y: y + 250.6, text: "Marks at the edge".into(), color: c, px: 28.0 },
                Mark::Callout { x: x + 220.0, y: y + 20.0, text: "Callout".into(), color: c, px: 20.0, dx: 60.0, dy: -40.0 },
                Mark::Label { x: x + 260.0, y: y + 280.0, text: "Label".into(), color: c, px: 18.0 },
                Mark::Step { x: x + 10.0, y: y + 10.0, n: 3, color: c, r: 16.0 },
                Mark::Blur { l: x + 60.0, t: y + 20.0, r: x + 200.0, b: y + 120.0, k: 1.0 },
                Mark::BlurShape { l: x + 220.0, t: y + 100.0, r: x + 320.0, b: y + 220.0, k: 1.0, pts: vec![(0.0, 0.0), (1.0, 0.2), (0.6, 1.0)] },
                Mark::Pixel { l: x + 120.0, t: y + 200.0, r: x + 260.0, b: y + 300.0, k: 1.0 },
                Mark::Spot { l: x + 30.0, t: y + 30.0, r: x + 160.0, b: y + 130.0 },
                Mark::Lens { l: x + 150.0, t: y + 40.0, r: x + 250.0, b: y + 140.0, sx: x + 500.0, sy: y + 380.0 },
            ]
        };
        let mut checked = 0;
        for (l, t, r, b) in [(200, 150, 520, 400), (0, 0, 300, 200), (600, 380, 900, 600), (10, 300, 890, 590), (0, 0, 900, 600)] {
            for (x, y) in [(l as f32 + 20.0, t as f32 + 15.0), (r as f32 - 60.0, b as f32 - 50.0), (l as f32 - 100.0, t as f32 - 80.0)] {
                let marks = marks_at(x, y);
                // (each kind alone, and all of them together)
                for (k, one) in (0..marks.len()).map(|k| vec![marks[k].clone()]).chain(std::iter::once(marks.clone())).enumerate() {
                    let ours = crop(&shot, l, t, r, b, &one).unwrap();
                    let whole = crop_on_whole(&shot, l, t, r, b, &one);
                    assert!(ours.px == whole.px, "area {:?}, marks at {:?}: mark {k} (all of them: {})", (l, t, r, b), (x, y), marks.len());
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 5 * 3 * 19);
        // (only the part that holds them is copied: here much less than the whole screen)
        let (gw, gh) = marked_part(sw, sh, 300, 200, &[Mark::Rect { l: 20.0, t: 20.0, r: 100.0, b: 100.0, color: c, width: 4.0 }]);
        assert!(gw * gh < (sw * sh / 2) as usize, "{gw} x {gh}");
        // (and the whole picture where a mark reaches past every bound)
        assert_eq!(marked_part(sw, sh, 300, 200, &[Mark::Rect { l: 20.0, t: 20.0, r: f32::INFINITY, b: 100.0, color: c, width: 4.0 }]), (900, 600));
    }
}
