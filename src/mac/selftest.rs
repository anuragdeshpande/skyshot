//! Renders for checking the look without anyone at the mouse, each into a PNG:
//! `--selftest`, `--selftest-menu`, `--selftest-note`, `--selftest-pill`, `--selftest-icon`.
//! They draw over a made-up desktop, so they need no permission and show nobody's screen.

use crate::draw::*;
use crate::output::{self, Image, Shot};
use crate::ui::overlay::{Overlay, R, COLORS};
use crate::ui::{note, panel, recpill};
use crate::{glass, icon};
use tiny_skia::PixmapMut;

/// The scaling the renders are made at (2 is a Retina screen); SKYSHOT_SCALE overrides it.
fn scale() -> f32 {
    std::env::var("SKYSHOT_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(2.0)
}

/// A made-up desktop: a soft gradient, a light window with lines of "text", a dark window.
fn desktop(w: i32, h: i32, s: f32) -> Vec<u8> {
    // (`SKYSHOT_SELFTEST_BACK=file.png`: a real picture behind the window instead, its top-left
    // part, to see the glass over busy content)
    if let Some(img) = std::env::var("SKYSHOT_SELFTEST_BACK").ok().and_then(|p| std::fs::read(p).ok()).and_then(|d| crate::output::decode_png(&d)) {
        if img.w as i32 >= w && img.h as i32 >= h {
            let mut px = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h as usize {
                let row = y * img.w as usize * 4;
                px.extend_from_slice(&img.px[row..row + w as usize * 4]);
            }
            return px;
        }
    }
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let i = ((y * w + x) * 4) as usize;
            px[i] = (200.0 - 90.0 * fy + 30.0 * fx) as u8;
            px[i + 1] = (110.0 + 60.0 * fx - 40.0 * fy) as u8;
            px[i + 2] = (70.0 + 150.0 * fx * fy) as u8;
            px[i + 3] = 255;
        }
    }
    if let Some(mut pm) = PixmapMut::from_bytes(&mut px, w as u32, h as u32) {
        let (ww, wh) = (w as f32 * 0.5, h as f32 * 0.62);
        fill_rrect(&mut pm, w as f32 * 0.08, h as f32 * 0.1, ww, wh, 10.0 * s, 0xf6f7f9, 255);
        for i in 0..14 {
            let lw = ww * (0.35 + 0.5 * ((i * 37 % 11) as f32 / 11.0));
            fill_rrect(&mut pm, w as f32 * 0.08 + 24.0 * s, h as f32 * 0.1 + (30.0 + i as f32 * 22.0) * s, lw, 8.0 * s, 4.0 * s, 0x2b2f36, 200);
        }
        fill_rrect(&mut pm, w as f32 * 0.52, h as f32 * 0.38, w as f32 * 0.4, h as f32 * 0.5, 10.0 * s, 0x1d2026, 255);
        fill_rrect(&mut pm, w as f32 * 0.52 + 20.0 * s, h as f32 * 0.38 + 20.0 * s, 120.0 * s, 80.0 * s, 8.0 * s, 0x4a90ff, 255);
        fill_rrect(&mut pm, w as f32 * 0.52 + 160.0 * s, h as f32 * 0.38 + 20.0 * s, 120.0 * s, 80.0 * s, 8.0 * s, 0xffcc00, 255);
    }
    px
}

/// Lays a premultiplied layer over an opaque picture of the same size.
fn over(base: &mut [u8], layer: &[u8]) {
    for (d, sp) in base.as_chunks_mut::<4>().0.iter_mut().zip(layer.chunks_exact(4)) {
        let inv = 255 - sp[3] as u32;
        for i in 0..3 {
            d[i] = (sp[i] as u32 + d[i] as u32 * inv / 255).min(255) as u8;
        }
    }
}

fn save(path: &str, w: i32, h: i32, px: Vec<u8>) {
    let img = Image { w: w as u32, h: h as u32, px };
    if let Some(d) = output::encode_png(&img) {
        let _ = std::fs::write(path, d);
    }
}

/// The window's own layer alone, with see-through around it and its own shadow, as a PNG with
/// an alpha channel (`SKYSHOT_SELFTEST_ALPHA=1`, for pictures on the website).
fn save_alpha(path: &str, w: i32, h: i32, layer: &[u8]) {
    // (the layer is premultiplied BGRA; a PNG wants straight RGBA)
    let mut rgba = Vec::with_capacity(layer.len());
    for p in layer.chunks_exact(4) {
        let a = p[3] as u32;
        let un = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a / 2) / a).min(255) as u8 };
        rgba.extend_from_slice(&[un(p[2]), un(p[1]), un(p[0]), p[3]]);
    }
    let Ok(file) = std::fs::File::create(path) else { return };
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    if let Ok(mut wr) = enc.write_header() {
        let _ = wr.write_image_data(&rgba);
    }
}

/// Runs the render `flag` names into `path`; false when `flag` is not one of them.
pub fn run(flag: &str, path: &str) -> bool {
    let s = scale();
    match flag {
        "--selftest" => overlay(path, s),
        "--selftest-menu" => menu(path, s),
        "--selftest-note" => a_note(path, s),
        "--selftest-pill" => pill(path, s),
        "--selftest-setup" => setup(path, s),
        "--selftest-update" => update(path, s),
        "--selftest-devices" => devices(path, s),
        "--selftest-history" => history(path, s),
        "--selftest-card" => card(path, s),
        "--selftest-pin" => pinned(path, s),
        "--selftest-settings" => settings(path, s),
        "--selftest-welcome" => welcome(path, s),
        "--selftest-guides-time" => guides_time(path),
        "--selftest-cursor" => cursor_shots(path),
        "--selftest-ocr" => crate::mac::ocr::selftest(path),
        "--selftest-keychain" => keychain(path),
        "--selftest-icon" => icon::selftest(path),
        "--selftest-png" => png_roundtrip(path),
        "--selftest-claim" => { let _ = std::fs::write(path, match crate::mac::rec::claim_busy() { Ok(Some(_)) => "taken", Ok(None) => "unguarded", Err(()) => "held elsewhere" }); }
        // (`SKYSHOT_OCR_IN=picture.png`: the private details found in it, with their boxes)
        "--selftest-private" => {
            let img = std::env::var("SKYSHOT_OCR_IN").ok().and_then(|p| std::fs::read(p).ok()).and_then(|d| crate::output::decode_png(&d));
            let out = match img.map(crate::mac::ocr::read) {
                Some(crate::mac::ocr::Read::Words(w)) => {
                    let found = crate::ui::private::find(&w);
                    let mut t = format!("{} words, {} found\n", w.len(), found.len());
                    for f in found {
                        t += &format!("{:?} {:.0} {:.0} {:.0} {:.0}\n", f.kind, f.rect.0, f.rect.1, f.rect.2, f.rect.3);
                    }
                    t
                }
                Some(crate::mac::ocr::Read::Nothing) => "nothing read\n".into(),
                Some(crate::mac::ocr::Read::Unavailable) => "unavailable\n".into(),
                None => "no picture\n".into(),
            };
            let _ = std::fs::write(path, out);
        }
        "--selftest-autostart" => {
            let _ = std::fs::write(path, format!("{}", crate::mac::login_status()));
        }
        "--selftest-busy" => { let _ = std::fs::write(path, format!("{}", crate::mac::rec::recording_elsewhere())); }
        "--make-iconset" => iconset(path),
        _ => return false,
    }
    true
}

/// The overlay with a selection, marks and the toolbar (as the Windows `--selftest`).
fn overlay(path: &str, sc: f32) {
    // (`SKYSHOT_SELFTEST_SCREEN="w h"`: a screen of that size in points, 1400 by 900 if not)
    let (pw, ph) = std::env::var("SKYSHOT_SELFTEST_SCREEN").ok().and_then(|v| {
        let n: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        (n.len() == 2).then(|| (n[0], n[1]))
    }).unwrap_or((1400.0, 900.0));
    let (w, h) = ((pw * sc / 2.0) as i32 * 2, (ph * sc / 2.0) as i32 * 2);
    let shot = Shot { x: 0, y: 0, w, h, px: desktop(w, h, sc) };
    let screen = R { l: 0, t: 0, r: w, b: h };
    // (`SKYSHOT_SELFTEST_LAID="w h"`: a made-up picture of that many pixels opened to be marked
    // up again, as the overlay's `try_open_picture` lays it: in the middle of the screen without
    // a menu bar of 25 points and a Dock of 70; the menu open on it, drawn at its end)
    if let Some((lw, lh)) = std::env::var("SKYSHOT_SELFTEST_LAID").ok().and_then(|v| {
        let n: Vec<u32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        (n.len() == 2).then(|| (n[0], n[1]))
    }) {
        let px = (0..lw * lh).flat_map(|i| if (i % lw / 40 + i / lw / 40) % 2 == 0 { [235, 235, 235, 255] } else { [60, 150, 210, 255] }).collect();
        let area = R { l: 0, t: (25.0 * sc) as i32, r: w, b: h - (70.0 * sc) as i32 };
        let mut ov = Overlay::with_picture(shot, crate::output::Image { w: lw, h: lh, px }, area, sc, Vec::new(), vec![screen], 0xff3b30, 5.0);
        ov.animate = false;
        let mut frame = vec![0u8; (w * h * 4) as usize];
        ov.compose(&mut frame, ov.bounds());
        save(path, w, h, frame);
        return;
    }
    let mut ov = Overlay::new(shot, sc, false, None, Vec::new(), vec![screen], 0xff3b30, 5.0);
    let s = R { l: w / 5, t: h / 5, r: w * 4 / 5, b: h * 7 / 10 };
    ov.sel = Some(s);
    let u = |v: f32| (v * sc) as i32;
    for (i, c) in COLORS.iter().enumerate() {
        let y = (s.t + u(40.0) + i as i32 * u(45.0)) as f32;
        ov.marks.push(Mark::Arrow(Arrow::new((s.l + u(60.0)) as f32, y, (s.l + u(360.0) + i as i32 * u(40.0)) as f32, y + 30.0 * sc, *c, [3.0, 5.0, 8.0][i % 3] * sc)));
    }
    ov.selected = Some(2);
    ov.marks.push(Mark::Blur { l: (s.l + u(40.0)) as f32, t: (s.b - u(130.0)) as f32, r: (s.l + u(400.0)) as f32, b: (s.b - u(30.0)) as f32, k: sc });
    ov.marks.push(Mark::Text { x: (s.l + u(430.0)) as f32, y: (s.b - u(120.0)) as f32, text: "Text on the picture".to_string(), color: 0xffcc00, px: text_px(5.0, sc) });
    ov.marks.push(Mark::Step { x: (s.r - u(60.0)) as f32, y: (s.t + u(60.0)) as f32, n: 1, color: 0x0a84ff, r: step_r(5.0, sc) });
    if let Some(bar) = ov.layout() {
        let r = bar.items[bar.items.len() - 4].1;
        ov.mouse = ((r.l + r.r) / 2, (r.t + r.b) / 2);
    }
    if std::env::var_os("SKYSHOT_SELFTEST_PALETTE").is_some() {
        ov.palette = true;
    }
    if std::env::var_os("SKYSHOT_SELFTEST_MENU").is_some() {
        ov.open_menu(s.l + u(470.0), s.t + u(150.0));
        ov.mouse = (s.l + u(520.0), s.t + u(150.0) + ov.px(55.0));
    }
    // (`SKYSHOT_SELFTEST_RING="1; move dx dy; click dx dy; rclick dx dy; key esc|left|right|enter"`,
    // and the commands below:
    // the round menu with one or two rings, opened in the middle of the area, then the mouse and
    // keys, in points from that middle; drawn still, everything at its end)
    if let Ok(spec) = std::env::var("SKYSHOT_SELFTEST_RING") {
        ov.animate = false;
        let (cx, cy) = ((s.l + s.r) / 2, (s.t + s.b) / 2);
        for part in spec.split(';') {
            let w: Vec<&str> = part.split_whitespace().collect();
            let n = |i: usize| w.get(i).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
            let (x, y) = (cx + u(n(1)), cy + u(n(2)));
            use crate::ui::overlay::{radial::Kind, Key};
            match w.first().copied() {
                Some("1") | Some("2") => {
                    ov.ring_kind = Some(if w[0] == "1" { Kind::One } else { Kind::Two });
                    ov.mouse = (cx, cy);
                    ov.open_ring(cx, cy);
                }
                Some("move") => ov.mouse_move(x, y),
                Some("click") => {
                    ov.mouse_move(x, y);
                    ov.lbutton_down(x, y);
                    let _ = ov.lbutton_up(x, y);
                }
                Some("rclick") => {
                    ov.rbutton_up(x, y);
                }
                // (`drag dx1 dy1 dx2 dy2`: pressed at the one point, let go at the other)
                Some("drag") => {
                    let (x2, y2) = (cx + u(n(3)), cy + u(n(4)));
                    ov.mouse_move(x, y);
                    ov.lbutton_down(x, y);
                    ov.mouse_move((x + x2) / 2, (y + y2) / 2);
                    ov.mouse_move(x2, y2);
                    let _ = ov.lbutton_up(x2, y2);
                }
                // (`tool i v`: the tool `i` of `Tool::ALL` taken, with its variant `v`; `row k`
                // and `swatch k`: the mouse on the row's button `k` or the palette's colour `k`;
                // `palette`: the palette opened; `menu`: the text menu opened at the middle)
                Some("tool") => {
                    let t = crate::ui::overlay::Tool::ALL[(n(1) as usize).min(6)];
                    ov.vars[t.idx()] = (n(2) as u8).min(t.count() - 1);
                    ov.tool = t;
                    ov.selected = None;
                    // (the toolbar's tile and row as they are once open)
                    ov.refresh();
                }
                Some("row") => {
                    if let Some(r) = ov.row_layout().and_then(|row| row.items.get(n(1) as usize).map(|i| i.1)) {
                        ov.mouse_move((r.l + r.r) / 2, (r.t + r.b) / 2);
                    }
                }
                // (`bar k`: the mouse on the toolbar's tool button `k`, `bclick k`: clicked)
                Some("bar") | Some("bclick") => {
                    let b = ov.layout().and_then(|bar| bar.items.iter().filter(|(b, _)| matches!(b, crate::ui::overlay::Btn::Tool(_))).nth(n(1) as usize).map(|i| i.1));
                    if let Some(r) = b {
                        let (bx, by) = ((r.l + r.r) / 2, (r.t + r.b) / 2);
                        ov.mouse_move(bx, by);
                        if w[0] == "bclick" {
                            ov.lbutton_down(bx, by);
                            let _ = ov.lbutton_up(bx, by);
                        }
                    }
                }
                // (`rtool k d` / `ract i d`: the ring's tool `k` or command `i` clicked, `d` units
                // out from its middle; `rhover k d` / `rahover i d`: only the mouse there)
                Some("rtool") | Some("ract") | Some("rhover") | Some("rahover") => {
                    let at = ov.ring.as_ref().map(|r| {
                        let ang = if w[0] == "ract" || w[0] == "rahover" { r.act_angle(n(1) as usize) } else { r.tool_angle(n(1) as usize) }.to_radians();
                        ((r.cx as f32 + ang.cos() * n(2) * ov.scale).round() as i32, (r.cy as f32 + ang.sin() * n(2) * ov.scale).round() as i32)
                    });
                    if let Some((px, py)) = at {
                        ov.mouse_move(px, py);
                        if w[0] != "rhover" && w[0] != "rahover" {
                            ov.lbutton_down(px, py);
                            let _ = ov.lbutton_up(px, py);
                        }
                    }
                }
                // (`brec`: the mouse on the toolbar's Record, `wait ms`: time passes (its
                // choices open after a moment), `bsound i`: the mouse on Record's sound chip `i`)
                Some("brec") => {
                    let r = ov.layout().and_then(|bar| bar.items.iter().find(|(b, _)| *b == crate::ui::overlay::Btn::Record).map(|i| i.1));
                    if let Some(r) = r {
                        ov.mouse_move((r.l + r.r) / 2, (r.t + r.b) / 2);
                    }
                }
                Some("wait") => {
                    let until = std::time::Instant::now() + std::time::Duration::from_millis(n(1) as u64);
                    while std::time::Instant::now() < until {
                        ov.tick();
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
                Some("bsound") => {
                    let i = n(1) as u8;
                    let r = ov.row_layout().and_then(|l| l.items.iter().find(|(b, _)| *b == crate::ui::overlay::Btn::Sound(i)).map(|x| x.1));
                    if let Some(r) = r {
                        ov.mouse_move((r.l + r.r) / 2, (r.t + r.b) / 2);
                    }
                }
                // (`bitem i`: the mouse on the toolbar's button `i`, whatever it is)
                Some("bitem") => {
                    if let Some(r) = ov.layout().and_then(|bar| bar.items.get(n(1) as usize).map(|i| i.1)) {
                        ov.mouse_move((r.l + r.r) / 2, (r.t + r.b) / 2);
                    }
                }
                // (`palette`: "More colours" open; `custom hue saturation`: with its ring of hues;
                // `recent rrggbb ...`: the colours under "Recent"; `colour rrggbb`: the colour in
                // use; `part pick|custom|hue|sat|tone k`: the mouse on that part of the palette;
                // `dropper dx dy`: the eyedropper out, there)
                // (`more`: the toolbar's "More" list open)
                Some("more") => {
                    let b = ov.layout().and_then(|bar| bar.items.iter().find(|(x, _)| *x == crate::ui::overlay::Btn::More).map(|i| i.1));
                    if let Some(r) = b {
                        let (bx, by) = ((r.l + r.r) / 2, (r.t + r.b) / 2);
                        ov.mouse_move(bx, by);
                        ov.lbutton_down(bx, by);
                        let _ = ov.lbutton_up(bx, by);
                    }
                }
                Some("palette") | Some("custom") => {
                    ov.selftest_palette();
                    if w[0] == "custom" {
                        ov.palette_custom(true);
                        if w.len() > 1 {
                            (ov.pal_hue, ov.pal_sat) = (n(1), if w.len() > 2 { n(2) } else { 0.9 });
                        }
                        ov.selftest_palette();
                    }
                }
                Some("recent") => ov.recent = w[1..].iter().filter_map(|v| u32::from_str_radix(v, 16).ok()).collect(),
                Some("colour") => ov.color = w.get(1).and_then(|v| u32::from_str_radix(v, 16).ok()).unwrap_or(ov.color),
                Some("part") => {
                    if let Some(p) = ov.palette_parts() {
                        let r = match w.get(1).copied() {
                            Some("pick") => Some(p.pick),
                            Some("custom") => Some(p.custom),
                            Some("sat") => p.wheel.as_ref().map(|wh| wh.sat),
                            Some("tone") => p.wheel.as_ref().and_then(|wh| wh.tones.get(n(2) as usize).map(|t| t.1)),
                            Some("hue") => p.wheel.as_ref().map(|wh| {
                                let (x, y) = (wh.cx, wh.cy - ((wh.r0 + wh.r1) / 2.0) as i32);
                                crate::ui::overlay::R { l: x, t: y, r: x + 1, b: y + 1 }
                            }),
                            _ => None,
                        };
                        if let Some(r) = r {
                            ov.mouse_move((r.l + r.r) / 2, (r.t + r.b) / 2);
                        }
                    }
                }
                Some("dropper") => {
                    ov.palette = false;
                    ov.dropper = true;
                    ov.mouse_move(x, y);
                }
                Some("swatch") => {
                    if let Some(r) = ov.palette_layout().and_then(|(_, sw)| sw.get(n(1) as usize).map(|i| i.1)) {
                        ov.mouse_move((r.l + r.r) / 2, (r.t + r.b) / 2);
                    }
                }
                Some("menu") => {
                    ov.open_menu(cx, cy);
                    ov.mouse_move(cx + u(40.0), cy + ov.px(55.0));
                }
                // (`backdrop k pad`: that ground with that margin on; `backdrop-open`: its
                // choices open; `cmd b`: Cmd and that letter, as the keyboard gives them;
                // `shadow`: "Shadow on clicked windows" on; `win l t r b round`: a made-up
                // window there (points from the middle), its corners that round (points), to
                // be lit and picked by a click)
                Some("backdrop") => {
                    use crate::ui::overlay::backdrop::{Choice, KINDS};
                    ov.backdrop = Some(Choice { kind: (n(1) as u8).min(KINDS - 1), pad: (n(2) as u8).min(2) });
                }
                Some("backdrop-open") => ov.backdrop_open(),
                Some("cmd") => {
                    let c = w.get(1).and_then(|v| v.bytes().next()).unwrap_or(b'B').to_ascii_uppercase();
                    let _ = ov.key_down(Key::Letter(c), true, false);
                }
                Some("shadow") => crate::config::update(|c| c.window_shadow = true),
                // (`unselect`: no area chosen, as the overlay opens without one)
                Some("unselect") => ov.sel = None,
                Some("win") => {
                    let r = R { l: cx + u(n(1)), t: cy + u(n(2)), r: cx + u(n(3)), b: cy + u(n(4)) };
                    ov.wins.push(r);
                    ov.win_round.push((r, n(5) * sc));
                }
                Some("key") => {
                    let k = match w.get(1).copied() {
                        Some("esc") => Key::Esc,
                        Some("left") => Key::Left,
                        Some("right") => Key::Right,
                        Some("up") => Key::Up,
                        Some("down") => Key::Down,
                        _ => Key::Enter,
                    };
                    let _ = ov.key_down(k, false, false);
                }
                _ => {}
            }
            // (each step at its end: a ring opening or turning is drawn as it ends up)
            for _ in 0..200 {
                if !ov.animating() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                ov.tick();
            }
        }
        if let Some(f) = super::test_env("SKYSHOT_SELFTEST_RING_LOG") {
            let r = ov.ring.as_ref();
            let _ = std::fs::write(f, format!("ring {} opts {} tool {:?} peek {:?} more {} palette {} marks {} extent {:?}\n", r.is_some(), r.map(|r| r.opts.is_some()).unwrap_or(false), ov.tool, ov.row_peek, ov.layout().map(|b| b.items.iter().any(|(x, _)| *x == crate::ui::overlay::Btn::More)).unwrap_or(false), ov.palette, ov.marks.len(), ov.ring_extent().map(|e| (e.l, e.t, e.r, e.b))));
        }
    }
    // (`SKYSHOT_SELFTEST_COPY=file`: what Copy would give, written there: `picture_out`, with
    // its see-through pixels where it has them)
    if let Some(f) = super::test_env("SKYSHOT_SELFTEST_COPY") {
        let png = ov.picture_out().and_then(|i| if ov.clear() { crate::output::encode_png_clear(&i) } else { crate::output::encode_png(&i) });
        let _ = std::fs::write(f, png.unwrap_or_default());
    }
    let mut frame = vec![0u8; (w * h * 4) as usize];
    ov.compose(&mut frame, ov.bounds());
    save(path, w, h, frame);
}

/// The panel behind the menu bar icon, over the made-up desktop.
fn menu(path: &str, s: f32) {
    let (_, ph) = panel::layout(s);
    let (ww, wh) = (((panel::W + 2.0 * panel::M) * s).round() as i32, ((ph + 2.0 * panel::M) * s).round() as i32);
    let (pw, php, m) = ((panel::W * s) as i32, (ph * s) as i32, (panel::M * s).round() as i32);
    let mut base = desktop(ww, wh, s);
    let bd = glass::backdrop(&base, ww as usize, wh as usize, m, m, pw, php);
    let mut layer = vec![0u8; (ww * wh * 4) as usize];
    panel::render(&mut layer, ww, wh, s, Some(panel::Item::Act(0)), bd.as_ref());
    // (`SKYSHOT_BENCH=file`: how long a frame of the panel takes to draw, on average, with the
    // mouse going from row to row)
    if let Some(f) = super::test_env("SKYSHOT_BENCH") {
        let mut l = vec![0u8; layer.len()];
        let t0 = std::time::Instant::now();
        for k in 0..40 {
            panel::render(&mut l, ww, wh, s, Some(panel::Item::Act(k % 5)), bd.as_ref());
        }
        let _ = std::fs::write(f, format!("{:.2} ms per frame at scale {s}", t0.elapsed().as_secs_f64() * 1000.0 / 40.0));
        return;
    }
    if std::env::var_os("SKYSHOT_SELFTEST_ALPHA").is_some() {
        save_alpha(path, ww, wh, &layer);
        return;
    }
    over(&mut base, &layer);
    save(path, ww, wh, base);
}

/// A note ("Screenshot saved").
fn a_note(path: &str, s: f32) {
    let title = "Screenshot saved";
    let (detail, w) = note::measure(title, "/Users/you/Pictures/Skyshot/Screenshot 12.png", s);
    let (ww, wh) = (((w + 2.0 * note::M) * s).round() as i32, ((note::H + 2.0 * note::M) * s).round() as i32);
    let (pw, ph, m) = ((w * s).round() as i32, (note::H * s).round() as i32, (note::M * s).round() as i32);
    let mut base = desktop(ww, wh, s);
    let bd = glass::backdrop(&base, ww as usize, wh as usize, m, m, pw, ph);
    let mut layer = vec![0u8; (ww * wh * 4) as usize];
    note::render(&mut layer, ww, wh, s, title, &detail, bd.as_ref(), pw, ph, true);
    over(&mut base, &layer);
    save(path, ww, wh, base);
}

/// The control that shows while a recording runs.
fn pill(path: &str, s: f32) {
    // (`SKYSHOT_PILL_SOUNDS="sys mic"`: the sounds the film has, each with how loud it is and
    // `m` after the level if it is muted, e.g. "0.7 0.2m"; the pointer on the first sound's
    // button with `SKYSHOT_PILL_HOVER=sound`)
    let spec = std::env::var("SKYSHOT_PILL_SOUNDS").unwrap_or_default();
    let parts: Vec<&str> = spec.split_whitespace().collect();
    let on = [!parts.is_empty(), parts.len() > 1];
    recpill::SOUNDS.reset(on);
    let mut bars = [0.0f32; 2];
    for (i, p) in parts.iter().take(2).enumerate() {
        bars[i] = p.trim_end_matches('m').parse().unwrap_or(0.0);
        if p.ends_with('m') {
            recpill::SOUNDS.toggle_mute(i);
        }
    }
    let hover = match std::env::var("SKYSHOT_PILL_HOVER").as_deref() {
        Ok("sound") => Some(recpill::Button::Sound(0)),
        _ => Some(recpill::Button::Pause),
    };
    let (ww, wh) = (((recpill::pill_w() + 2.0 * recpill::PM) * s).round() as i32, ((recpill::PH + 2.0 * recpill::PM) * s).round() as i32);
    let mut base = desktop(ww, wh, s);
    let mut layer = vec![0u8; (ww * wh * 4) as usize];
    let look = recpill::Look { bars, t: 0.4, ..recpill::Look::at_rest(hover) };
    recpill::render_with(&mut layer, ww, wh, s, 83, false, true, false, look);
    over(&mut base, &layer);
    save(path, ww, wh, base);
}

/// The app's icon at the sizes of a Mac icon set, as PNG files in the folder `dir`
/// (`iconutil` makes the .icns from it; see mac/bundle.sh).
fn iconset(dir: &str) {
    let _ = std::fs::create_dir_all(dir);
    let shapes = icon::logo();
    for (name, size) in [
        ("icon_16x16", 16u32),
        ("icon_16x16@2x", 32),
        ("icon_32x32", 32),
        ("icon_32x32@2x", 64),
        ("icon_128x128", 128),
        ("icon_128x128@2x", 256),
        ("icon_256x256", 256),
        ("icon_256x256@2x", 512),
        ("icon_512x512", 512),
        ("icon_512x512@2x", 1024),
    ] {
        let Some(mut pix) = tiny_skia::Pixmap::new(size, size) else { return };
        let off = -(icon::ZOOM - 1.0) / 2.0 * size as f32;
        icon::draw_shapes(&mut pix.as_mut(), &shapes, off, off, size as f32 * icon::ZOOM);
        // The surface is premultiplied BGRA; PNG wants straight RGBA.
        let mut rgba = Vec::with_capacity((size * size * 4) as usize);
        for p in pix.data().as_chunks::<4>().0 {
            let a = p[3] as u32;
            let un = |v: u8| if a == 0 { 0 } else { ((v as u32 * 255 + a / 2) / a).min(255) as u8 };
            rgba.extend_from_slice(&[un(p[2]), un(p[1]), un(p[0]), p[3]]);
        }
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, size, size);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let Ok(mut wr) = enc.write_header() else { return };
            if wr.write_image_data(&rgba).is_err() {
                return;
            }
        }
        let _ = std::fs::write(std::path::Path::new(dir).join(format!("{name}.png")), out);
    }
}

/// The installer's window on the page SKYSHOT_SETUP_PAGE names (ask, update, working, done,
/// failed), over the made-up desktop.
fn setup(path: &str, s: f32) {
    use crate::ui::setup::{draw, Item, Mode, Page, View, H, M, W};
    let page = std::env::var("SKYSHOT_SETUP_PAGE").unwrap_or_default();
    let view = View {
        mode: Mode::Install,
        page: match page.as_str() {
            "working" => Page::Working,
            "done" => Page::Done,
            "failed" => Page::Failed,
            _ => Page::Ask,
        },
        update: page == "update",
        autostart: true,
        hover: (page == "ask" || page.is_empty()).then_some(Item::Primary),
        phase: 0.3,
    };
    let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
    let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
    let mut base = desktop(ww, wh, s);
    let bd = glass::backdrop(&base, ww as usize, wh as usize, m, m, pw, ph);
    let mut layer = vec![0u8; (ww * wh * 4) as usize];
    draw(&mut layer, ww, wh, s, &view, bd.as_ref(), "/Applications");
    over(&mut base, &layer);
    save(path, ww, wh, base);
}

/// The window that offers a newer version, on the page SKYSHOT_UPDATE_PAGE names (offer,
/// working, failed), over the made-up desktop.
fn update(path: &str, s: f32) {
    use crate::ui::update::{draw_with, height, lay_out, scroll_max, Item, Page, View, M, W};
    let page = std::env::var("SKYSHOT_UPDATE_PAGE").unwrap_or_default();
    let view = View {
        page: match page.as_str() {
            "working" => Page::Working,
            "failed" => Page::Failed,
            _ => Page::Offer,
        },
        hover: (page == "offer" || page.is_empty()).then_some(Item::Primary),
        phase: 0.3,
    };
    // (`SKYSHOT_UPDATE_RELEASES=releases.json`, GitHub's list: what is new since the version
    // `SKYSHOT_UPDATE_HAVE` (the one before the newest when not set) up to the newest, scrolled
    // by `SKYSHOT_UPDATE_SCROLL` lines)
    let json = std::env::var("SKYSHOT_UPDATE_RELEASES").ok().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let tags: Vec<String> = serde_json::from_str::<serde_json::Value>(&json).ok().and_then(|v| v.as_array().map(|a| a.iter().filter_map(|r| r.get("tag_name")?.as_str().map(|t| t.trim_start_matches('v').to_string())).collect())).unwrap_or_default();
    let newest = tags.first().cloned().unwrap_or_else(|| "1.4.0".into());
    let have = std::env::var("SKYSHOT_UPDATE_HAVE").unwrap_or_else(|_| tags.get(1).cloned().unwrap_or_else(|| "0.0.0".into()));
    let news = lay_out(&crate::update::news_since(&json, &have, &newest, crate::update::SYSTEM), s);
    let scroll = std::env::var("SKYSHOT_UPDATE_SCROLL").ok().and_then(|v| v.parse().ok()).unwrap_or(0usize).min(scroll_max(&news));
    let h = height(!news.is_empty());
    let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((h + 2.0 * M) * s).round() as i32);
    let (pw, ph, m) = ((W * s) as i32, (h * s) as i32, (M * s).round() as i32);
    let mut base = desktop(ww, wh, s);
    let bd = glass::backdrop(&base, ww as usize, wh as usize, m, m, pw, ph);
    let mut layer = vec![0u8; (ww * wh * 4) as usize];
    let shown = (!news.is_empty()).then_some((&news[..], scroll));
    draw_with(&mut layer, ww, wh, s, &view, bd.as_ref(), &newest, shown);
    over(&mut base, &layer);
    save(path, ww, wh, base);
}

/// The Devices window on the page SKYSHOT_DEVICES_PAGE names (0 outside a group, 1 a group,
/// 2 the code, 3 joining with a wrong code typed, 4 joining under way), over the made-up desktop.
fn devices(path: &str, s: f32) {
    use crate::sync::{PeerView, View as Sync};
    use crate::ui::devices::{draw, Page, View, H, M, W};
    let n: u32 = std::env::var("SKYSHOT_DEVICES_PAGE").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let peers = vec![PeerView { id: "a1".into(), name: "HOME-PC".into(), connected: true }, PeerView { id: String::new(), name: "OFFICE-PC".into(), connected: false }];
    let sync = Sync {
        running: true,
        name: "MacBook Pro".into(),
        in_group: n != 0 && n != 3 && n != 4,
        code: if n == 2 { Some(("482915".into(), 104)) } else { None },
        peers: if n == 1 { peers } else { vec![] },
        note: if n == 1 { "Joined through HOME-PC".into() } else { String::new() },
    };
    let (page, typed, error) = match n {
        2 => (Page::Code, "", ""),
        3 => (Page::Join, "48291", "The code was not accepted"),
        4 => (Page::Joining, "482915", ""),
        _ => (Page::Main, "", ""),
    };
    let view = View { page, hover: None, sync, typed: typed.into(), share_clip: true, share_pictures: true, clip_note: (std::env::var_os("SKYSHOT_DEVICES_NOTE").is_some()).then(|| crate::mac::clip::NOT_ALLOWED.to_string()), error: error.into(), phase: 0.3, editing: None, caret: None, removing: None };
    // (`SKYSHOT_DEVICES_EDIT`: the second computer being renamed, with what is typed;
    // `SKYSHOT_DEVICES_HOVER`: the pointer on its row)
    let mut view = view;
    view.editing = std::env::var("SKYSHOT_DEVICES_EDIT").ok().map(|t| (Some("a1".into()), t));
    // (`SKYSHOT_DEVICES_CARET`: where the caret stands in it; `SKYSHOT_DEVICES_REMOVE`: the
    // second computer's row asks whether to take it out)
    view.caret = std::env::var("SKYSHOT_DEVICES_CARET").ok().and_then(|c| c.parse().ok());
    if std::env::var_os("SKYSHOT_DEVICES_REMOVE").is_some() {
        view.removing = Some((Some("a1".into()), "HOME-PC".into()));
    }
    match std::env::var("SKYSHOT_DEVICES_HOVER").as_deref() {
        // (`clip` or `pictures`: the pointer on a sharing switch)
        Ok("clip") => view.hover = Some(crate::ui::devices::Item::ShareClip),
        Ok("pictures") => view.hover = Some(crate::ui::devices::Item::SharePictures),
        Ok(_) => view.hover = Some(crate::ui::devices::Item::Name(1)),
        Err(_) => {}
    }
    let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
    let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
    let mut base = desktop(ww, wh, s);
    let bd = glass::backdrop(&base, ww as usize, wh as usize, m, m, pw, ph);
    let mut layer = vec![0u8; (ww * wh * 4) as usize];
    draw(&mut layer, ww, wh, s, &view, bd.as_ref());
    over(&mut base, &layer);
    save(path, ww, wh, base);
}

/// The Settings window over the made-up desktop (`SKYSHOT_SETTINGS_TAB`: the tab, from 0, as
/// `TABS`), and the live preview beside it (`SKYSHOT_SETTINGS_LIVE`, below).
fn settings(path: &str, s: f32) {
    use crate::ui::setlive;
    use crate::ui::settings::{draw, switches, View, H, M, TABS, W};
    let tab: usize = std::env::var("SKYSHOT_SETTINGS_TAB").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    // (`SKYSHOT_SETTINGS_HOVER`: the pointer on `tab N`, `close`, `guides`, `devices` or `link N`)
    let hv = std::env::var("SKYSHOT_SETTINGS_HOVER").unwrap_or_default();
    let hn = hv.split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0usize);
    let hover = match hv.split_whitespace().next() {
        Some("tab") => Some(crate::ui::settings::Item::Tab(hn)),
        Some("close") => Some(crate::ui::settings::Item::Close),
        Some("guides") => Some(crate::ui::settings::Item::Guides),
        Some("devices") => Some(crate::ui::settings::Item::OpenDevices),
        Some("sounds") => Some(crate::ui::settings::Item::Sounds),
        Some("shareclip") => Some(crate::ui::settings::Item::ShareClip),
        Some("link") => Some(crate::ui::settings::Item::Link(hn)),
        _ => None,
    };
    let view = View { tab: tab.min(TABS.len() - 1), hover, hover_a: 1.0, knobs: switches().map(|on| if on { 1.0 } else { 0.0 }), slide: 0.0, height: 0.0, focus: None };
    // (`SKYSHOT_SETTINGS_FOCUS=n`: Tab pressed n times, as from the keyboard)
    let mut view = view;
    for _ in 0..std::env::var("SKYSHOT_SETTINGS_FOCUS").ok().and_then(|v| v.parse().ok()).unwrap_or(0usize) {
        view.focus = crate::ui::settings::focus_step(&view, s, false);
    }
    // (`SKYSHOT_SETTINGS_LIVE="option ms"`: the live preview beside the window too, as on
    // Windows: the picture is then wider by it, with that option of the Appearance tab pointed
    // at (menu, look, size, count, see, far, fav, order, grad, names, keys; none: nothing)
    // `ms` into its play)
    let live = std::env::var("SKYSHOT_SETTINGS_LIVE").ok().and_then(|v| {
        use crate::ui::settings::Opt;
        let (o, ms) = v.split_once(' ')?;
        let o = match o {
            "menu" => Some(Opt::Menu),
            "look" => Some(Opt::Look),
            "size" => Some(Opt::Size),
            "count" => Some(Opt::Count),
            "see" => Some(Opt::See),
            "far" => Some(Opt::Far),
            "fav" => Some(Opt::Fav),
            "order" => Some(Opt::Order),
            "grad" => Some(Opt::Grad),
            "names" => Some(Opt::Names),
            "keys" => Some(Opt::Keys),
            _ => None,
        };
        Some((o, ms.parse::<u64>().ok()?))
    });
    if let Some((o, _)) = live {
        view.hover = o.and_then(|o| crate::ui::settings::items(&view, 1.0).into_iter().map(|(i, _)| i).find(|i| crate::ui::settings::opt_of(*i) == Some(o)));
    }
    let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
    let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
    let (sw, sh) = setlive::window(setlive::WIDE, H, s);
    let cw = if live.is_some() { ww - m + sw } else { ww };
    let mut base = desktop(cw, wh, s);
    let t0 = std::time::Instant::now();
    let bd = glass::backdrop(&base, cw as usize, wh as usize, m, m, pw, ph);
    eprintln!("backdrop {pw} x {ph} px in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0);
    let mut layer = vec![0u8; (ww * wh * 4) as usize];
    draw(&mut layer, ww, wh, s, &view, bd.as_ref());
    let Some((o, ms)) = live else {
        over(&mut base, &layer);
        save(path, ww, wh, base);
        return;
    };
    // The preview: its own clock, stepped a frame at a time up to the moment asked for.
    let hh = crate::ui::settings::shown_height(&view, s);
    let px0 = ww - m + (setlive::GAP * s).round() as i32;
    let sbd = glass::backdrop(&base, cw as usize, wh as usize, px0, m, (setlive::WIDE * s) as i32, ph);
    let mut side = vec![0u8; (sw * sh * 4) as usize];
    crate::ui::anim::set_film_time(Some(0));
    setlive::draw(&mut side, sw, sh, s, true, setlive::WIDE, hh, sbd.as_ref());
    // (the menu has opened and rests before the option is pointed at)
    crate::ui::anim::set_film_time(Some(3_000_000));
    setlive::draw(&mut side, sw, sh, s, true, setlive::WIDE, hh, sbd.as_ref());
    setlive::point(o, s);
    let mut t = 0;
    // (how long each frame of the play took to draw: said on stderr)
    let (mut n, mut sum, mut most) = (0u32, 0.0f64, 0.0f64);
    loop {
        crate::ui::anim::set_film_time(Some(3_000_000 + t * 1000));
        let t0 = std::time::Instant::now();
        setlive::draw(&mut side, sw, sh, s, true, setlive::WIDE, hh, sbd.as_ref());
        let took = t0.elapsed().as_secs_f64() * 1000.0;
        (n, sum, most) = (n + 1, sum + took, most.max(took));
        if t >= ms {
            break;
        }
        t = (t + 8).min(ms);
    }
    crate::ui::anim::set_film_time(None);
    eprintln!("live preview: {n} frames drawn, {:.2} ms each on average, {most:.2} ms at most", sum / n.max(1) as f64);
    // (both windows on one sheet, the preview where it stands beside the other)
    let mut both = vec![0u8; (cw * wh * 4) as usize];
    for y in 0..wh {
        let (a, b) = ((y * cw * 4) as usize, (y * ww * 4) as usize);
        both[a..a + (ww * 4) as usize].copy_from_slice(&layer[b..b + (ww * 4) as usize]);
    }
    for y in 0..wh.min(sh) {
        for x in 0..sw {
            let (i, j) = (((y * cw + ww - m + x) * 4) as usize, ((y * sw + x) * 4) as usize);
            let k = 255 - side[j + 3] as u32;
            for c in 0..4 {
                both[i + c] = (side[j + c] as u32 + (both[i + c] as u32 * k + 127) / 255).min(255) as u8;
            }
        }
    }
    over(&mut base, &both);
    save(path, cw, wh, base);
}

/// One step of the welcome over the made-up desktop: `SKYSHOT_WELCOME_PAGE` the step,
/// `SKYSHOT_WELCOME_TIME` the moment of its illustration in seconds, `SKYSHOT_WELCOME_ACCESS`
/// the three permissions as letters (N needs, G granted, R needs a restart),
/// `SKYSHOT_WELCOME_WARN` the line about Screen Recording.
fn welcome(path: &str, s: f32) {
    use crate::ui::welcome::{draw, pages, Access, View, H, M, W};
    let mut view = View::new();
    view.page = std::env::var("SKYSHOT_WELCOME_PAGE").ok().and_then(|v| v.parse().ok()).unwrap_or(0usize).min(pages().len() - 1);
    view.dot = view.page as f32;
    view.time = std::env::var("SKYSHOT_WELCOME_TIME").ok().and_then(|v| v.parse().ok()).unwrap_or(100.0);
    if let Ok(a) = std::env::var("SKYSHOT_WELCOME_ACCESS") {
        for (i, c) in a.chars().take(2).enumerate() {
            view.access[i] = match c {
                'G' => Access::Granted,
                'R' => Access::NeedsRestart,
                _ => Access::Needs,
            };
            view.pop[i] = if view.access[i] == Access::Needs { 0.0 } else { 1.0 };
        }
    }
    view.warn = std::env::var_os("SKYSHOT_WELCOME_WARN").is_some();
    // (`SKYSHOT_WELCOME_HOVER`: the pointer on `next`, `back`, `close` or `try`)
    view.hover = match std::env::var("SKYSHOT_WELCOME_HOVER").as_deref() {
        Ok("next") => Some(crate::ui::welcome::Item::Next),
        Ok("back") => Some(crate::ui::welcome::Item::Back),
        Ok("close") => Some(crate::ui::welcome::Item::Close),
        Ok("try") => Some(crate::ui::welcome::Item::Try),
        // (the "Start with the system" row)
        Ok("login") => Some(crate::ui::welcome::Item::P(crate::ui::panel::Item::Toggle(5))),
        _ => view.hover,
    };
    view.hover_a = 1.0;
    let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
    let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
    let mut base = desktop(ww, wh, s);
    let bd = glass::backdrop(&base, ww as usize, wh as usize, m, m, pw, ph);
    let mut layer = vec![0u8; (ww * wh * 4) as usize];
    draw(&mut layer, ww, wh, s, &view, bd.as_ref());
    over(&mut base, &layer);
    save(path, ww, wh, base);
}

/// How long the overlay takes to draw a frame while the pointer moves with no selection
/// (with and without the guide lines), on a screen of `SKYSHOT_TIME_W` x `SKYSHOT_TIME_H`
/// pixels (by default a 14-inch MacBook Pro's 3024 x 1964); the result goes into `path`.
fn guides_time(path: &str) {
    let w: i32 = std::env::var("SKYSHOT_TIME_W").ok().and_then(|v| v.parse().ok()).unwrap_or(3024);
    let h: i32 = std::env::var("SKYSHOT_TIME_H").ok().and_then(|v| v.parse().ok()).unwrap_or(1964);
    let mut out = String::new();
    for on in [true, false] {
        crate::config::update(|c| c.guides = on);
        let shot = Shot { x: 0, y: 0, w, h, px: desktop(w, h, 2.0) };
        let mut ov = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], 0xff3b30, 5.0);
        let mut frame = vec![0u8; (w * h * 4) as usize];
        ov.update_frame(&mut frame);
        let n = 120;
        let mut worst = 0.0f64;
        let mut area = 0i64;
        let t0 = std::time::Instant::now();
        for i in 0..n {
            let t = std::time::Instant::now();
            ov.mouse_move(w / 3 + i * 7, h / 3 + i * 3);
            if let Some(d) = ov.dirty() {
                area += (d.w() as i64) * (d.h() as i64);
            }
            ov.update_frame(&mut frame);
            worst = worst.max(t.elapsed().as_secs_f64() * 1000.0);
        }
        let avg = t0.elapsed().as_secs_f64() * 1000.0 / n as f64;
        out.push_str(&format!("guides {on}: {avg:.2} ms a frame on average, {worst:.2} ms at worst, {:.0} % of the screen redrawn a frame\n", area as f64 / n as f64 / (w as f64 * h as f64) * 100.0));
    }
    let _ = std::fs::write(path, out);
}

/// The screen under the pointer taken three ways (the plain rectangle, and through a filter
/// with and without the pointer), each cut to 120 points around the pointer and written as
/// `path`-rect.png, -on.png, -off.png; how long each took goes into `path`.txt.
fn cursor_shots(path: &str) {
    use crate::mac::capture;
    let (mx, my) = capture::mouse();
    let Some(sc) = capture::screen_at(mx, my) else { return };
    let mut times = String::new();
    let mut cut = |name: &str, got: Option<(i32, i32, Vec<u8>)>, ms: f64| {
        times.push_str(&format!("{name}: {} in {ms:.0} ms\n", got.as_ref().map(|g| format!("{} x {}", g.0, g.1)).unwrap_or("nothing".into())));
        let Some((w, h, px)) = got else { return };
        let k = w as f64 / sc.w;
        let (cx, cy) = (((mx - sc.x) * k) as i32, ((my - sc.y) * k) as i32);
        let half = (60.0 * k) as i32;
        let (l, t) = ((cx - half).max(0), (cy - half).max(0));
        let (r, b) = ((cx + half).min(w), (cy + half).min(h));
        let mut out = Vec::new();
        for y in t..b {
            let a = ((y * w + l) * 4) as usize;
            out.extend_from_slice(&px[a..a + ((r - l) * 4) as usize]);
        }
        save(&format!("{path}-{name}.png"), r - l, b - t, out);
    };
    let t = std::time::Instant::now();
    let a = capture::capture_points(sc.x, sc.y, sc.w, sc.h);
    cut("rect", a, t.elapsed().as_secs_f64() * 1000.0);
    let t = std::time::Instant::now();
    let b = capture::capture_screen(&sc, true);
    cut("on", b, t.elapsed().as_secs_f64() * 1000.0);
    let t = std::time::Instant::now();
    let c = capture::capture_screen(&sc, false);
    cut("off", c, t.elapsed().as_secs_f64() * 1000.0);
    let _ = std::fs::write(format!("{path}.txt"), times);
}

/// Stores a made-up key in `group.key`, reads it back (and checks that only this user may read
/// it) and forgets it, and writes what came of it into `path`. Only in a test folder
/// (SKYSHOT_CONFIG_DIR), and only when no key is there: a real one is never touched.
fn keychain(path: &str) {
    use crate::mac::secret;
    use std::os::unix::fs::PermissionsExt;
    let out = if std::env::var_os("SKYSHOT_CONFIG_DIR").is_none() {
        "SKYSHOT_CONFIG_DIR is needed: the real key is never touched".to_string()
    } else if secret::load().is_some() {
        "a key is already stored: not touched".to_string()
    } else {
        let key: Vec<u8> = (0..32u8).map(|i| i.wrapping_mul(37).wrapping_add(11)).collect();
        let stored = secret::store(&key);
        let back = secret::load();
        let mode = std::fs::metadata(crate::config::dir().join("group.key")).map(|m| m.permissions().mode() & 0o777).unwrap_or(0);
        secret::forget();
        let gone = secret::load().is_none();
        format!("stored {stored}, read back the same {}, mode {mode:o}, forgotten {gone}", back.as_deref() == Some(&key[..]))
    };
    let _ = std::fs::write(path, out);
}

/// The clipboard history window with made-up entries (SKYSHOT_HISTORY_EMPTY: none), over the
/// made-up desktop. `SKYSHOT_HISTORY_MARKUP=row|pen`: two of the rows are pictures, and the
/// pointer is on the first of them, or on its "Mark up". `SKYSHOT_HISTORY_SEARCH=words`: the
/// window searched for those words, its field with the keyboard (the pictures have made-up
/// words on them).
fn history(path: &str, s: f32) {
    use crate::history::Entry;
    use crate::ui::history::{draw, Item, View, H, M, W};
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let texts = [
        ("https://github.com/zoranmod/skyshot/releases/latest", "", 20),
        ("Meeting moved to Thursday at 10:30, room 4.", "HOME-PC", 300),
        ("cargo build --release && sh mac/bundle.sh", "", 1500),
        ("Dear Ana,\nthank you for the files; the second one is the one we need.", "", 7200),
        ("Sarajevo, Zmaja od Bosne 8", "OFFICE-PC", 90_000),
        ("1 512 × 736", "", 200_000),
        ("čćžšđ ČĆŽŠĐ", "HOME-PC", 300_000),
        ("SELECT * FROM orders WHERE created_at > now() - interval '7 days';", "", 400_000),
        ("Ninth entry, under the fold", "", 500_000),
        ("Tenth", "", 600_000),
    ];
    let entries = if std::env::var_os("SKYSHOT_HISTORY_EMPTY").is_some() {
        vec![]
    } else {
        texts.iter().map(|(t, f, ago)| Entry { text: t.to_string(), at: now - ago, from: f.to_string(), ..Default::default() }).collect()
    };
    let mut entries = entries;
    let markup = std::env::var("SKYSHOT_HISTORY_MARKUP").ok();
    let search = std::env::var("SKYSHOT_HISTORY_SEARCH").ok();
    if markup.is_some() || search.is_some() {
        for (i, size) in [(1usize, (2880, 1800)), (3, (640, 400))] {
            if let Some(e) = entries.get_mut(i) {
                (e.text, e.image, e.size) = (String::new(), format!("made-up-{i}"), size);
            }
        }
    }
    if let Some(q) = &search {
        for (e, words) in entries.iter_mut().filter(|e| e.is_image()).zip(["Račun 2026-118 · Šišanje i brijanje · ukupno 24,00 EUR", "Thursday plan: meeting notes, budget, release"]) {
            e.words = Some(words.into());
        }
        crate::ui::history::set_query(q);
        crate::ui::history::set_focus(true);
        entries = crate::ui::history::Found::of(entries).shown();
    }
    // (the pills count these made-up rows, not what this computer's history holds)
    crate::ui::history::count_shown();
    // (`SKYSHOT_HISTORY_PINNED`: the window pinned, with the sign of a paste on its second row)
    let pinned = std::env::var_os("SKYSHOT_HISTORY_PINNED").is_some();
    let hover = match markup.as_deref() {
        _ if search.is_some() => None,
        Some("pen") => Some(Item::RowEdit(1)),
        Some(_) => Some(Item::Row(1)),
        None if pinned => None,
        None => Some(Item::Row(1)),
    };
    let view = View { entries, scroll: 0, selected: if markup.is_some() && search.is_none() { 1 } else { 0 }, hover, this: "This Mac", pinned, flash: pinned.then_some((1, 0.2, crate::ui::history::Did::Pasted)) };
    let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
    let (pw, ph, m) = ((W * s) as i32, (H * s) as i32, (M * s).round() as i32);
    let mut base = desktop(ww, wh, s);
    let bd = glass::backdrop(&base, ww as usize, wh as usize, m, m, pw, ph);
    let mut layer = vec![0u8; (ww * wh * 4) as usize];
    draw(&mut layer, ww, wh, s, &view, bd.as_ref());
    // (`SKYSHOT_BENCH=file`: how long a frame of scrolling takes to draw, on average)
    if let Some(f) = super::test_env("SKYSHOT_BENCH") {
        let mut v = View { entries: (0..50).map(|i| Entry { text: format!("Entry number {i} with some text"), at: now - i * 60, ..Default::default() }).collect(), ..view };
        let mut l = vec![0u8; layer.len()];
        let t0 = std::time::Instant::now();
        for k in 0..40 {
            v.scroll = k % 40;
            draw(&mut l, ww, wh, s, &v, bd.as_ref());
        }
        let _ = std::fs::write(f, format!("{:.2} ms per frame at scale {s}", t0.elapsed().as_secs_f64() * 1000.0 / 40.0));
        return;
    }
    over(&mut base, &layer);
    save(path, ww, wh, base);
}

/// A made-up screenshot for the card and the pin: a frame and stripes.
fn made_up_shot(w: u32, h: u32) -> crate::output::Image {
    let px = (0..w * h).flat_map(|i| if (i % w / 40 + i / w / 40) % 2 == 0 { [235, 235, 235, 255] } else { [210, 150, 60, 255] }).collect();
    crate::output::Image { w, h, px }
}

/// `--selftest-card out.png`: a screenshot's card, over the made-up desktop, with the pointer on
/// its pen ("Mark up").
fn card(path: &str, s: f32) {
    use crate::ui::thumb::{draw_of, small_of, Item, Kind, View, H, M, W};
    let Some(small) = small_of(&made_up_shot(1280, 800), s, false) else { return };
    let (ww, wh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
    let (pw, ph, m) = ((W * s).round() as i32, (H * s).round() as i32, (M * s).round() as i32);
    let mut base = desktop(ww, wh, s);
    let bd = glass::backdrop(&base, ww as usize, wh as usize, m, m, pw, ph);
    let mut layer = vec![0u8; (ww * wh * 4) as usize];
    draw_of(&mut layer, ww, wh, s, &View { label: "Copied".into(), hover: Some(Item::MarkUp) }, Kind::Shot, bd.as_ref(), &small);
    over(&mut base, &layer);
    save(path, ww, wh, base);
}

/// `--selftest-pin out.png`: a pinned picture, over the made-up desktop, with the pointer on its
/// pen ("Mark up" on its plate).
fn pinned(path: &str, s: f32) {
    use crate::ui::pin::{draw_with, prepare, size, Item, View, M};
    let img = made_up_shot(640, 400);
    let Some(pm) = prepare(&img) else { return };
    let (pw, ph) = size(img.w, img.h, 1.0);
    let m = (M * s).round() as i32;
    let (ww, wh) = (pw + 2 * m, ph + 2 * m);
    let mut base = desktop(ww, wh, s);
    let mut layer = vec![0u8; (ww * wh * 4) as usize];
    draw_with(&mut layer, ww, wh, s, pw, ph, &View { pm: &pm, zoom: 1.0, over: true, hover: Some(Item::MarkUp), send: false }, false);
    over(&mut base, &layer);
    save(path, ww, wh, base);
}

/// `--selftest-png out.png`: a picture written as a Retina screenshot is (at 200 percent, the
/// density in the file), then read back; "same" or "differs" is written beside it (out.png.txt).
fn png_roundtrip(path: &str) {
    use crate::output::{decode_png, encode_png, Image, PNG_SCALE};
    let (w, h) = (37u32, 23u32);
    let px: Vec<u8> = (0..w * h).flat_map(|i| [(i * 7) as u8, (i * 13) as u8, (i * 29) as u8, 255]).collect();
    PNG_SCALE.store(200, std::sync::atomic::Ordering::Relaxed);
    let Some(data) = encode_png(&Image { w, h, px: px.clone() }) else { return };
    let _ = crate::config::write_safely(std::path::Path::new(path), &data);
    let back = std::fs::read(path).ok().and_then(|d| decode_png(&d));
    let same = back.map(|b| b.w == w && b.h == h && b.px == px).unwrap_or(false);
    let _ = std::fs::write(format!("{path}.txt"), if same { "same" } else { "differs" });
}
