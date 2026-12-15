//! The installer's window as a picture: install, update, working, done, failed, remove. The
//! same on every system but for a few words; the window that shows it and the work behind
//! it are each system's own (src/win/setupwin.rs, src/mac/setup.rs).

use crate::draw::*;
use crate::glass;
use crate::text::{self, Font};
use tiny_skia::{FillRule, PathBuilder, Pixmap, PixmapMut, Transform};

/// The words that differ between the systems.
fn sys(windows: &'static str, mac: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        windows
    }
}

// Design units (multiplied by the display scaling).
pub const W: f32 = 420.0;
pub const H: f32 = 308.0;
/// Room around the window for its shadow.
pub const M: f32 = 24.0;
const P: f32 = 20.0;
pub const HEAD: f32 = 92.0;
const CARD_Y: f32 = 100.0;
const CARD_H: f32 = 136.0;
const FOOT_H: f32 = 56.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Install,
    Remove,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Ask,
    Working,
    Done,
    Failed,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Item {
    /// The "Start with Windows" switch.
    Toggle,
    /// The coloured button: Install, Update, Remove, Done, Try again.
    Primary,
    /// Cancel or Close.
    Secondary,
}

/// What the window shows at this moment.
#[derive(Clone, Copy)]
pub struct View {
    pub mode: Mode,
    pub page: Page,
    /// An installed copy is already there: this replaces it.
    pub update: bool,
    pub autostart: bool,
    pub hover: Option<Item>,
    /// Where the moving part of the progress bar is, 0..1.
    pub phase: f32,
}

fn primary_label(v: &View) -> &'static str {
    match (v.mode, v.page) {
        (_, Page::Done) => "Done",
        (_, Page::Failed) => "Try again",
        (Mode::Remove, _) => "Remove",
        (Mode::Install, _) if v.update => "Update",
        (Mode::Install, _) => "Install",
    }
}

/// Every clickable part as (item, [x, y, w, h]) in design units.
pub fn items(v: &View) -> Vec<(Item, [f32; 4])> {
    let fy = H - FOOT_H + 12.0;
    let primary = (Item::Primary, [W - P - 92.0, fy, 92.0, 32.0]);
    let secondary = (Item::Secondary, [W - P - 92.0 - 8.0 - 76.0, fy, 76.0, 32.0]);
    match (v.mode, v.page) {
        (_, Page::Working) => vec![],
        (_, Page::Done) => vec![primary],
        (Mode::Install, Page::Ask) => vec![(Item::Toggle, [P, CARD_Y + 96.0, W - 2.0 * P, 40.0]), primary, secondary],
        _ => vec![primary, secondary],
    }
}

/// Draws the window into a premultiplied BGRA buffer of lw x lh pixels (the window and the
/// room for its shadow). `bd` is the blurred screen behind it; `place` is where the program
/// goes (the folder, as the user would read it).
pub fn draw(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, bd: Option<&Pixmap>, place: &str) {
    buf.fill(0);
    let version = concat!("Version ", env!("CARGO_PKG_VERSION"));
    // Text is laid on afterwards: (text, x, y, font, colour), in design units.
    let mut labels: Vec<(&str, f32, f32, Font, u32)> = Vec::new();
    let th = |f: Font| text::measure("Ag", f, s).1 as f32 / s;
    let tw = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
    let title = match (v.mode, v.update) {
        (Mode::Remove, _) => "Remove Skyshot",
        (Mode::Install, true) => "Update Skyshot",
        (Mode::Install, false) => "Install Skyshot",
    };
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        let o = M * s;
        let u = |x: f32| o + x * s;
        let bottom = u(H).round();
        glass::panel(&mut pm, bd, o, o, W * s, bottom - o, 14.0 * s, s, 132);

        // The footer: a darker strip that follows the window's bottom corners.
        let y_foot = H - FOOT_H;
        {
            let (x0, y0, x1, y1, r) = (u(0.0) + 1.0, u(y_foot).round(), u(W) - 1.0, bottom - 1.0, 13.0 * s);
            let k = r * 0.5523;
            let mut pb = PathBuilder::new();
            pb.move_to(x0, y0);
            pb.line_to(x1, y0);
            pb.line_to(x1, y1 - r);
            pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
            pb.line_to(x0 + r, y1);
            pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
            pb.close();
            if let Some(p) = pb.finish() {
                pm.fill_path(&p, &paint(0x000000, la(34)), FillRule::Winding, Transform::identity(), None);
            }
            fill_rect(&mut pm, u(0.0) + 1.0, u(y_foot).round(), W * s - 2.0, 1.0, layer(), la(20));
        }

        // Header: the feather, what this window does, the version.
        draw_logo(&mut pm, u(P + 4.0), u(P + 6.0), 52.0 * s);
        labels.push(("Screenshots and screen recording", P + 70.0, P + 40.0, Font::Small, muted()));
        labels.push((version, W - P - 4.0 - tw(version, Font::Small), P + 40.0, Font::Small, faint()));

        // The card in the middle.
        let top = u(CARD_Y).round();
        let height = u(CARD_Y + CARD_H).round() - top;
        fill_rrect(&mut pm, u(P).round(), top, ((W - 2.0 * P) * s).round(), height, 10.0 * s, layer(), la(13));
        stroke_rrect(&mut pm, u(P).round(), top, ((W - 2.0 * P) * s).round(), height, 10.0 * s, 1.0, layer(), la(20));
        let line = |pm: &mut PixmapMut, y: f32| fill_rect(pm, u(P + 12.0), u(y).round(), (W - 2.0 * P - 24.0) * s, 1.0, layer(), la(16));
        let mid = W / 2.0;
        match (v.mode, v.page) {
            (Mode::Install, Page::Ask) => {
                // Two things it does, and the one choice.
                draw_icon(&mut pm, Icon::Folder, u(P + 26.0), u(CARD_Y + 24.0), 18.0 * s, muted());
                labels.push((if v.update { sys("Replaces the copy in Program Files", "Replaces the copy in Applications") } else { sys("Goes into Program Files", "Goes into Applications") }, P + 52.0, CARD_Y + 7.0, Font::Body, soft()));
                labels.push((place, P + 52.0, CARD_Y + 26.0, Font::Small, muted()));
                line(&mut pm, CARD_Y + 48.0);
                draw_icon(&mut pm, Icon::Tiles, u(P + 26.0), u(CARD_Y + 72.0), 18.0 * s, muted());
                labels.push((sys("Added to the Start menu", "Lives in the menu bar"), P + 52.0, CARD_Y + 55.0, Font::Body, soft()));
                labels.push((sys("Lives in the tray; PrtSc captures", "Click the feather, or press Option+Shift+4"), P + 52.0, CARD_Y + 74.0, Font::Small, muted()));
                line(&mut pm, CARD_Y + 96.0);
                if v.hover == Some(Item::Toggle) {
                    hover_tile(&mut pm, u(P + 4.0), u(CARD_Y + 100.0), (W - 2.0 * P - 8.0) * s, 32.0 * s, 7.0 * s, 1.0, false, false, s);
                }
                labels.push((sys("Start with Windows", "Start at login"), P + 12.0, CARD_Y + 96.0 + (40.0 - th(Font::Body)) / 2.0, Font::Body, soft()));
                let (sw, sh) = (36.0, 20.0);
                let (sx, sy) = (W - P - 12.0 - sw, CARD_Y + 96.0 + (40.0 - sh) / 2.0);
                if v.autostart {
                    fill_rrect(&mut pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, ACCENT, 255);
                    fill_circle(&mut pm, u(sx + sw - 10.0), u(sy + 10.0), 6.5 * s, 0xffffff, 255);
                } else {
                    fill_rrect(&mut pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, layer(), la(30));
                    stroke_rrect(&mut pm, u(sx), u(sy), sw * s, sh * s, 10.0 * s, 1.0, layer(), la(36));
                    fill_circle(&mut pm, u(sx + 10.0), u(sy + 10.0), 6.0 * s, muted(), 255);
                }
            }
            (Mode::Remove, Page::Ask) | (Mode::Remove, Page::Failed) => {
                draw_icon(&mut pm, Icon::Trash, u(P + 26.0), u(CARD_Y + 34.0), 18.0 * s, muted());
                labels.push(("The program and its settings are removed", P + 52.0, CARD_Y + 17.0, Font::Body, soft()));
                labels.push((sys("Also its Start menu entry and starting with Windows", "Also starting at login"), P + 52.0, CARD_Y + 36.0, Font::Small, muted()));
                line(&mut pm, CARD_Y + 68.0);
                draw_icon(&mut pm, Icon::Folder, u(P + 26.0), u(CARD_Y + 102.0), 18.0 * s, muted());
                labels.push(("Your files stay", P + 52.0, CARD_Y + 85.0, Font::Body, soft()));
                labels.push(("Screenshots and recordings are left where they are", P + 52.0, CARD_Y + 104.0, Font::Small, muted()));
            }
            (_, Page::Working) => {
                let t = if v.update { "Updating Skyshot…" } else { "Installing Skyshot…" };
                labels.push((t, mid - tw(t, Font::Strong) / 2.0, CARD_Y + 34.0, Font::Strong, ink()));
                let t = sys("Confirm the Windows prompt to continue", "Copying into Applications");
                labels.push((t, mid - tw(t, Font::Small) / 2.0, CARD_Y + 58.0, Font::Small, muted()));
                // A bar with a part that travels: how long Windows takes is not known.
                let (bx, bw, by) = (P + 48.0, W - 2.0 * P - 96.0, CARD_Y + 94.0);
                fill_rrect(&mut pm, u(bx), u(by), bw * s, 4.0 * s, 2.0 * s, layer(), la(30));
                let part = bw * 0.3;
                let at = bx + (bw - part) * crate::ui::anim::to_and_fro(v.phase);
                fill_rrect(&mut pm, u(at), u(by), part * s, 4.0 * s, 2.0 * s, ACCENT, 255);
            }
            (_, Page::Done) => {
                fill_circle(&mut pm, u(mid), u(CARD_Y + 38.0), 19.0 * s, ACCENT, 255);
                draw_icon(&mut pm, Icon::Check, u(mid), u(CARD_Y + 38.0), 20.0 * s, 0xffffff);
                let t = if v.update { "Skyshot is updated" } else { "Skyshot is installed" };
                labels.push((t, mid - tw(t, Font::Strong) / 2.0, CARD_Y + 68.0, Font::Strong, ink()));
                let t = sys("Look for the feather in the tray, or press PrtSc", "Look for the feather in the menu bar");
                labels.push((t, mid - tw(t, Font::Small) / 2.0, CARD_Y + 94.0, Font::Small, muted()));
            }
            (Mode::Install, Page::Failed) => {
                // (what went wrong: the one colour and icon of every failure)
                draw_icon(&mut pm, Icon::Warn, u(mid), u(CARD_Y + 38.0), 38.0 * s, warn());
                let t = "Skyshot could not be installed";
                labels.push((t, mid - tw(t, Font::Strong) / 2.0, CARD_Y + 68.0, Font::Strong, ink()));
                let t = if BUSY.load(std::sync::atomic::Ordering::SeqCst) { "A recording is still being written. Stop it, then try again." } else { sys("Program Files could not be written to", "Applications could not be written to") };
                labels.push((t, mid - tw(t, Font::Small) / 2.0, CARD_Y + 94.0, Font::Small, muted()));
            }
        }

        // The footer: a word about what comes next, and the buttons.
        if v.page == Page::Ask {
            draw_icon(&mut pm, Icon::Info, u(P + 12.0), u(y_foot + FOOT_H / 2.0), 15.0 * s, faint());
            labels.push((sys("Windows will ask for permission", "macOS may ask for permission"), P + 26.0, y_foot + (FOOT_H - th(Font::Small)) / 2.0, Font::Small, faint()));
        }
        for (item, [x, y, w, h]) in items(v) {
            let hot = v.hover == Some(item);
            match item {
                Item::Primary => {
                    let t = primary_label(v);
                    // (white words on it: the darker red, as the darker blue)
                    let rgb = if v.mode == Mode::Remove && v.page == Page::Ask { RED_FILL } else { ACCENT_FILL };
                    if hot {
                        hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, rgb == RED_FILL, true, s);
                    }
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, rgb, 255);
                    if hot {
                        fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 0xffffff, FILL_LIT);
                    }
                    labels.push((t, x + (w - tw(t, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, 0xffffff));
                }
                Item::Secondary => {
                    let t = if v.page == Page::Failed { "Close" } else { "Cancel" };
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, layer(), la(18));
                    stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, layer(), la(20));
                    if hot {
                        hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, false, true, s);
                    }
                    labels.push((t, x + (w - tw(t, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, ink()));
                }
                Item::Toggle => {}
            }
        }
    }
    let o = M * s;
    for (t, x, y, font, rgb) in labels {
        text::draw(buf, lw, lh, (o + x * s).round() as i32, (o + y * s).round() as i32, t, font, rgb, 255, s);
    }
    // (the title is larger than any of the interface's fonts)
    text::draw_px(buf, lw, lh, (o + (P + 70.0) * s).round() as i32, (o + (P + 8.0) * s).round() as i32, title, 22.0 * s, ink());
}


/// Set by a system's installer when it gave up because a recording was still being written:
/// the failure page then says that, and not that the folder could not be written to.
pub static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
