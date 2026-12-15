//! The window that offers a newer version, as a picture: the offer, downloading, failed. The
//! same on every system, in the look of the installer's window; the window that shows it and
//! the work behind it are each system's own (src/win/update.rs, src/mac/update.rs). When the
//! release says what is new in it, the window is taller and lists that under the offer, to be
//! scrolled with the wheel when it is longer than its box.

use crate::draw::*;
use crate::glass;
use crate::text::{self, Font};
use tiny_skia::{FillRule, PathBuilder, Pixmap, PixmapMut, Transform};

// Design units (multiplied by the display scaling): the same size as the installer's window.
pub const W: f32 = 420.0;
pub const H: f32 = 308.0;
/// Room around the window for its shadow.
pub const M: f32 = 24.0;
const P: f32 = 20.0;
const CARD_Y: f32 = 100.0;
const CARD_H: f32 = 136.0;
const FOOT_H: f32 = 56.0;

/// What is new: the gap under the card, the line that says so, and the box of points.
const NEWS_GAP: f32 = 14.0;
const NEWS_HEAD: f32 = 24.0;
const NEWS_BOX: f32 = 168.0;
/// Inside the box: the room at its edges, a line of text, the gap between two points, and
/// where the text of a point begins (its dot stands before it).
const NEWS_PAD: f32 = 10.0;
const NEWS_LINE: f32 = 18.0;
const NEWS_SEP: f32 = 6.0;
const NEWS_TEXT_X: f32 = 26.0;
/// How far the text may reach in the box (room is kept for the scroll bar).
const NEWS_TEXT_W: f32 = W - 2.0 * P - NEWS_TEXT_X - 18.0;

/// How tall the window is: taller when it says what is new.
pub fn height(news: bool) -> f32 {
    if news {
        H + NEWS_GAP + NEWS_HEAD + NEWS_BOX
    } else {
        H
    }
}

/// One line of what is new, laid out once for the window's scale: its pieces of text (the
/// text, whether bold, where it begins from the text's left edge, in design units), whether it
/// begins a point (it has the dot), whether it names the version the points under it came in
/// (when there are more versions), and how far down the list it is, in design units.
#[derive(Clone, Debug, PartialEq)]
pub struct NewsLine {
    pub runs: Vec<(String, bool, f32)>,
    pub first: bool,
    pub head: bool,
    pub y: f32,
}

/// Lays out what is new, by version (`update::Release::news`: each version's points as
/// pieces of (text, bold)), into lines that fit the box at scale `s`, broken between words.
/// With more than one version, each begins with a line that names it.
pub fn lay_out(groups: &[(String, Vec<Vec<(String, bool)>>)], s: f32) -> Vec<NewsLine> {
    let width = |t: &str, bold: bool| text::measure(t, if bold { Font::Strong } else { Font::Body }, s).0 as f32 / s;
    let mut lines: Vec<NewsLine> = Vec::new();
    let mut y = 0.0;
    let named = groups.len() > 1;
    let mut i = 0;
    for (version, points) in groups {
        if named {
            if !lines.is_empty() {
                y += 2.0 * NEWS_SEP;
            }
            lines.push(NewsLine { runs: vec![(format!("Skyshot {version}"), true, 0.0)], first: false, head: true, y });
            y += NEWS_LINE + 2.0;
            i = 0;
        }
        for point in points {
            if i > 0 {
                y += NEWS_SEP;
            }
            i += 1;
            // (each word with its boldness, and whether a space comes before it)
            let mut words: Vec<(String, bool, bool)> = Vec::new();
            let mut gap = false;
            for (t, bold) in point {
                let mut first = true;
                for w in t.split(' ') {
                    if !first {
                        gap = true;
                    }
                    first = false;
                    if w.is_empty() {
                        continue;
                    }
                    words.push((w.to_string(), *bold, gap && !words.is_empty()));
                    gap = false;
                }
            }
            let mut line = NewsLine { runs: Vec::new(), first: true, head: false, y };
            let mut x = 0.0;
            for (w, bold, space) in words {
                let piece = if space && x > 0.0 { format!(" {w}") } else { w.clone() };
                let ww = width(&piece, bold);
                if x > 0.0 && x + ww > NEWS_TEXT_W {
                    lines.push(std::mem::replace(&mut line, NewsLine { runs: Vec::new(), first: false, head: false, y: 0.0 }));
                    y += NEWS_LINE;
                    line.y = y;
                    x = 0.0;
                    let ww = width(&w, bold);
                    line.runs.push((w, bold, 0.0));
                    x += ww;
                    continue;
                }
                // (a piece goes on the last one when it is as bold as it)
                match line.runs.last_mut() {
                    Some(last) if last.1 == bold => last.0.push_str(&piece),
                    _ => line.runs.push((piece, bold, x)),
                }
                x += ww;
            }
            if !line.runs.is_empty() {
                lines.push(line);
                y += NEWS_LINE;
            }
        }
    }
    lines
}

/// How many lines can be scrolled past: the first line shown when the last one is at the
/// bottom of the box (0 when all of them fit).
pub fn scroll_max(lines: &[NewsLine]) -> usize {
    let Some(last) = lines.last() else { return 0 };
    let room = NEWS_BOX - 2.0 * NEWS_PAD;
    lines.iter().position(|l| last.y + NEWS_LINE - l.y <= room + 0.5).unwrap_or(0)
}


#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    /// A newer version is there: Update or Later.
    Offer,
    /// It is being downloaded and put in place.
    Working,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    /// The coloured button: Update, Try again.
    Primary,
    /// Later or Close.
    Secondary,
}

thread_local! {
    /// The page drawn last and since when it shows (None: from the first frame on, so nothing
    /// of it plays).
    static SHOWN: std::cell::Cell<Option<(Page, Option<std::time::Instant>)>> = const { std::cell::Cell::new(None) };
}

/// Seconds since `page` came up in this window; large when it showed from the first frame.
fn page_age(page: Page) -> f32 {
    use crate::ui::anim;
    SHOWN.with(|c| {
        let at = match c.get() {
            Some((p, at)) if p == page => at,
            Some(_) => Some(anim::now()),
            None => None,
        };
        c.set(Some((page, at)));
        at.map(|t| anim::since(t).as_secs_f32()).unwrap_or(f32::MAX)
    })
}

/// True while the failure's words fade in (D13): the window asks for frames meanwhile.
pub fn animating() -> bool {
    use crate::ui::anim;
    !anim::reduced() && SHOWN.with(|c| matches!(c.get(), Some((Page::Failed, Some(t))) if anim::since(t).as_secs_f32() < anim::HOVER_IN))
}

/// The window closed: the next one starts afresh.
pub fn closed() {
    SHOWN.with(|c| c.set(None));
}

/// What the window shows at this moment.
#[derive(Clone, Copy)]
pub struct View {
    pub page: Page,
    pub hover: Option<Item>,
    /// Where the moving part of the progress bar is, 0..1.
    pub phase: f32,
}

/// Every clickable part as (item, [x, y, w, h]) in design units.
#[allow(dead_code)]
pub fn items(v: &View) -> Vec<(Item, [f32; 4])> {
    items_in(v, false)
}

/// The same for a window that says what is new (`news`), or not.
pub fn items_in(v: &View, news: bool) -> Vec<(Item, [f32; 4])> {
    let fy = height(news) - FOOT_H + 12.0;
    match v.page {
        Page::Working => vec![],
        _ => vec![(Item::Primary, [W - P - 92.0, fy, 92.0, 32.0]), (Item::Secondary, [W - P - 92.0 - 8.0 - 132.0, fy, 132.0, 32.0])],
    }
}

/// Draws the window into a premultiplied BGRA buffer of lw x lh pixels (the window and the
/// room for its shadow). `bd` is the blurred screen behind it; `version` is the one on offer.
#[allow(dead_code)]
pub fn draw(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, bd: Option<&Pixmap>, version: &str) {
    draw_with(buf, lw, lh, s, v, bd, version, None)
}

/// The same, with what is new in the release when it says so: its lines (`lay_out`) and the
/// first one shown.
#[allow(clippy::too_many_arguments)]
pub fn draw_with(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, bd: Option<&Pixmap>, version: &str, news: Option<(&[NewsLine], usize)>) {
    buf.fill(0);
    let news = news.filter(|(l, _)| !l.is_empty());
    let wh = height(news.is_some());
    let whats_new = match news {
        Some((l, _)) if l.iter().any(|l| l.head) => "What's new since your version".to_string(),
        _ => format!("What's new in {version}"),
    };
    let have = concat!("Version ", env!("CARGO_PKG_VERSION"));
    let found = format!("Skyshot {version} is available");
    let yours = concat!("You have ", env!("CARGO_PKG_VERSION"));
    let loading = format!("Downloading Skyshot {version}…");
    let age = page_age(v.page);
    // Text is laid on afterwards: (text, x, y, font, colour), in design units; the two from
    // `fading` on are the failure's words, which fade in over `anim::HOVER_IN` (Try again
    // works from the first frame).
    let mut labels: Vec<(&str, f32, f32, Font, u32)> = Vec::new();
    let mut fading = usize::MAX;
    let mut news_labels: Vec<(String, f32, f32, Font, u32)> = Vec::new();
    let th = |f: Font| text::measure("Ag", f, s).1 as f32 / s;
    let tw = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        let o = M * s;
        let u = |x: f32| o + x * s;
        let bottom = u(wh).round();
        glass::panel(&mut pm, bd, o, o, W * s, bottom - o, 14.0 * s, s, 132);

        // The footer: a darker strip that follows the window's bottom corners.
        let y_foot = wh - FOOT_H;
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

        // Header: the feather, what this window does, the version in use.
        draw_logo(&mut pm, u(P + 4.0), u(P + 6.0), 52.0 * s);
        labels.push(("Screenshots and screen recording", P + 70.0, P + 40.0, Font::Small, muted()));
        labels.push((have, W - P - 4.0 - tw(have, Font::Small), P + 40.0, Font::Small, quiet()));

        // The card in the middle.
        let top = u(CARD_Y).round();
        let height = u(CARD_Y + CARD_H).round() - top;
        fill_rrect(&mut pm, u(P).round(), top, ((W - 2.0 * P) * s).round(), height, 10.0 * s, layer(), la(13));
        stroke_rrect(&mut pm, u(P).round(), top, ((W - 2.0 * P) * s).round(), height, 10.0 * s, 1.0, layer(), la(20));
        let mid = W / 2.0;
        match v.page {
            Page::Offer => {
                // What is on offer, and what taking it does.
                draw_icon(&mut pm, Icon::Install, u(P + 26.0), u(CARD_Y + 34.0), 18.0 * s, ACCENT);
                labels.push((found.as_str(), P + 52.0, CARD_Y + 17.0, Font::Strong, ink()));
                labels.push((yours, P + 52.0, CARD_Y + 36.0, Font::Small, muted()));
                fill_rect(&mut pm, u(P + 12.0), u(CARD_Y + 68.0).round(), (W - 2.0 * P - 24.0) * s, 1.0, layer(), la(16));
                draw_icon(&mut pm, Icon::Info, u(P + 26.0), u(CARD_Y + 102.0), 18.0 * s, muted());
                labels.push(("Downloaded from GitHub, then Skyshot restarts", P + 52.0, CARD_Y + 85.0, Font::Body, soft()));
                labels.push(("Your settings and files stay as they are", P + 52.0, CARD_Y + 104.0, Font::Small, muted()));
            }
            Page::Working => {
                labels.push((loading.as_str(), mid - tw(&loading, Font::Strong) / 2.0, CARD_Y + 34.0, Font::Strong, ink()));
                let t = "Skyshot restarts when it is ready";
                labels.push((t, mid - tw(t, Font::Small) / 2.0, CARD_Y + 58.0, Font::Small, muted()));
                // A bar with a part that travels: how long the download takes is not known.
                let (bx, bw, by) = (P + 48.0, W - 2.0 * P - 96.0, CARD_Y + 94.0);
                fill_rrect(&mut pm, u(bx), u(by), bw * s, 4.0 * s, 2.0 * s, layer(), la(30));
                let part = bw * 0.3;
                let at = bx + (bw - part) * crate::ui::anim::to_and_fro(v.phase);
                fill_rrect(&mut pm, u(at), u(by), part * s, 4.0 * s, 2.0 * s, ACCENT, 255);
            }
            Page::Failed => {
                // (what went wrong: the one colour and icon of every failure)
                draw_icon(&mut pm, Icon::Warn, u(mid), u(CARD_Y + 38.0), 38.0 * s, warn());
                fading = labels.len();
                let t = "Skyshot could not be updated";
                labels.push((t, mid - tw(t, Font::Strong) / 2.0, CARD_Y + 68.0, Font::Strong, ink()));
                let t = "The download failed, or was not Skyshot's own";
                labels.push((t, mid - tw(t, Font::Small) / 2.0, CARD_Y + 94.0, Font::Small, muted()));
            }
        }

        // What is new: its line, and its points in a box like the card (the lines that fit,
        // from the first one shown; a bar at the right when there are more).
        if let Some((lines, first)) = news {
            let head = CARD_Y + CARD_H + NEWS_GAP;
            labels.push((whats_new.as_str(), P + 2.0, head, Font::Strong, ink()));
            let top = head + NEWS_HEAD;
            let (bx, bw) = (u(P).round(), ((W - 2.0 * P) * s).round());
            let (by, bh) = (u(top).round(), u(top + NEWS_BOX).round() - u(top).round());
            fill_rrect(&mut pm, bx, by, bw, bh, 10.0 * s, layer(), la(13));
            stroke_rrect(&mut pm, bx, by, bw, bh, 10.0 * s, 1.0, layer(), la(20));
            let max = scroll_max(lines);
            let first = first.min(max);
            let y0 = lines[first].y;
            let room = NEWS_BOX - 2.0 * NEWS_PAD;
            let dy = (NEWS_LINE - th(Font::Body)) / 2.0;
            for l in lines.iter().skip(first).take_while(|l| l.y - y0 + NEWS_LINE <= room + 0.5) {
                let ly = top + NEWS_PAD + l.y - y0;
                if l.first {
                    fill_circle(&mut pm, u(P + NEWS_TEXT_X - 11.0), u(ly + NEWS_LINE / 2.0), 2.2 * s, ACCENT, 255);
                }
                for (t, bold, x) in &l.runs {
                    if l.head {
                        // (the version the points under it came in, from the box's edge)
                        news_labels.push((t.clone(), P + 12.0 + x, ly + dy, Font::Strong, tool_ink()));
                        continue;
                    }
                    news_labels.push((t.clone(), P + NEWS_TEXT_X + x, ly + dy, if *bold { Font::Strong } else { Font::Body }, if *bold { ink() } else { soft() }));
                }
            }
            if max > 0 {
                let (tx, ty, tl) = (W - P - 9.0, top + 10.0, NEWS_BOX - 20.0);
                fill_rrect(&mut pm, u(tx), u(ty), 3.0 * s, tl * s, 1.5 * s, layer(), la(20));
                let shown = (lines.len() - max) as f32 / lines.len() as f32;
                let part = (tl * shown).max(18.0);
                let at = ty + (tl - part) * first as f32 / max as f32;
                fill_rrect(&mut pm, u(tx), u(at), 3.0 * s, part * s, 1.5 * s, muted(), 200);
            }
        }

        // The footer: the buttons. ("Skip this version": it is not offered again by itself;
        // "Check for updates" in the panel still offers it.)
        for (item, [x, y, w, h]) in items_in(v, news.is_some()) {
            let hot = v.hover == Some(item);
            match item {
                Item::Primary => {
                    let t = if v.page == Page::Failed { "Try again" } else { "Update" };
                    if hot {
                        hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, false, true, s);
                    }
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, ACCENT_FILL, 255);
                    if hot {
                        fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 0xffffff, FILL_LIT);
                    }
                    labels.push((t, x + (w - tw(t, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, 0xffffff));
                }
                Item::Secondary => {
                    let t = if v.page == Page::Failed { "Close" } else { "Skip this version" };
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, layer(), la(18));
                    stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, layer(), la(20));
                    if hot {
                        hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, false, true, s);
                    }
                    labels.push((t, x + (w - tw(t, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, ink()));
                }
            }
        }
    }
    let o = M * s;
    let fade_a = (crate::ui::anim::progress(age, crate::ui::anim::HOVER_IN) * 255.0).round() as u8;
    for (i, (t, x, y, font, rgb)) in labels.into_iter().enumerate() {
        let a = if (fading..fading.saturating_add(2)).contains(&i) { fade_a } else { 255 };
        text::draw(buf, lw, lh, (o + x * s).round() as i32, (o + y * s).round() as i32, t, font, rgb, a, s);
    }
    for (t, x, y, font, rgb) in &news_labels {
        text::draw(buf, lw, lh, (o + x * s).round() as i32, (o + y * s).round() as i32, t, *font, *rgb, 255, s);
    }
    // (the title is larger than any of the interface's fonts)
    text::draw_px(buf, lw, lh, (o + (P + 70.0) * s).round() as i32, (o + (P + 8.0) * s).round() as i32, "Update Skyshot", 22.0 * s, ink());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The failure's words fade in over 90 ms when the page turns to it (D13), Try again works
    /// from the first frame; a window that opens on it shows them whole; less motion too.
    #[test]
    fn the_failure_fades_in_and_try_again_is_there_at_once() {
        use crate::ui::anim::{test_clock, test_reduced};
        test_clock(Some(60_000_000));
        closed();
        let s = 1.0;
        let (lw, lh) = (((W + 2.0 * M) * s) as i32, ((H + 2.0 * M) * s) as i32);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        let mut v = View { page: Page::Working, hover: None, phase: 0.0 };
        draw(&mut buf, lw, lh, s, &v, None, "9.9.9");
        assert!(!animating());
        v.page = Page::Failed;
        draw(&mut buf, lw, lh, s, &v, None, "9.9.9");
        assert!(animating(), "frames while the words fade in");
        assert!(items(&v).iter().any(|(i, _)| *i == Item::Primary), "Try again is there at once");
        test_clock(Some(60_100_000));
        draw(&mut buf, lw, lh, s, &v, None, "9.9.9");
        assert!(!animating());
        // (opened on it: nothing plays)
        closed();
        draw(&mut buf, lw, lh, s, &v, None, "9.9.9");
        assert!(!animating());
        test_reduced(Some(true));
        closed();
        v.page = Page::Working;
        draw(&mut buf, lw, lh, s, &v, None, "9.9.9");
        v.page = Page::Failed;
        draw(&mut buf, lw, lh, s, &v, None, "9.9.9");
        assert!(!animating());
        test_reduced(None);
        test_clock(None);
        closed();
    }

    fn points(n: usize) -> Vec<(String, Vec<Vec<(String, bool)>>)> {
        vec![("9.9.9".to_string(), (0..n).map(|i| vec![(format!("Point {i}."), true), (" A longer sentence that tells what it does, long enough to need a second line in the box and perhaps a third one.".to_string(), false)]).collect())]
    }

    #[test]
    fn what_is_new_is_broken_into_lines_that_fit_and_scrolls_when_it_is_long() {
        let s = 1.0;
        let lines = lay_out(&points(2), s);
        // every point begins a line with its dot, and is broken into more than one
        assert_eq!(lines.iter().filter(|l| l.first).count(), 2);
        assert!(lines.len() >= 4, "{}", lines.len());
        // the bold title leads its point, the rest follows it on the same line
        assert_eq!(lines[0].runs[0], ("Point".to_string() + " 0.", true, 0.0));
        assert!(!lines[0].runs[1].1 && lines[0].runs[1].0.starts_with(' '));
        // no line is wider than the box allows, and the lines go down in order
        for l in &lines {
            let (t, bold, x) = l.runs.last().unwrap();
            let w = text::measure(t, if *bold { Font::Strong } else { Font::Body }, s).0 as f32;
            assert!(x + w <= NEWS_TEXT_W + 0.5, "{l:?}");
        }
        assert!(lines.windows(2).all(|p| p[1].y > p[0].y));
        // (all the words are there, once)
        let all: String = lines.iter().flat_map(|l| l.runs.iter().map(|r| r.0.trim().to_string())).collect::<Vec<_>>().join(" ");
        assert_eq!(all.matches("third one.").count(), 2);
        // two points fit; twelve do not, and can be scrolled to their last line
        assert_eq!(scroll_max(&lines), 0);
        let long = lay_out(&points(12), s);
        let max = scroll_max(&long);
        assert!(max > 0 && max < long.len());
        assert!(long.last().unwrap().y + NEWS_LINE - long[max].y <= NEWS_BOX - 2.0 * NEWS_PAD + 0.5);
        assert!(long.last().unwrap().y + NEWS_LINE - long[max - 1].y > NEWS_BOX - 2.0 * NEWS_PAD + 0.5);
        assert_eq!(scroll_max(&[]), 0);
        // one version: no line names it; more: each begins with one, newest first as given
        assert!(!lines.iter().any(|l| l.head));
        let mut two = points(2);
        two.push(("9.9.8".to_string(), points(1).remove(0).1));
        let lines = lay_out(&two, s);
        let heads: Vec<&str> = lines.iter().filter(|l| l.head).map(|l| l.runs[0].0.as_str()).collect();
        assert_eq!(heads, ["Skyshot 9.9.9", "Skyshot 9.9.8"]);
        assert!(lines[0].head && !lines[0].first && lines[1].first);
        assert_eq!(lines.iter().filter(|l| l.first).count(), 3);
        assert!(lines.windows(2).all(|p| p[1].y > p[0].y));
    }

    #[test]
    fn the_window_is_taller_with_what_is_new_and_its_buttons_go_down_with_it() {
        assert_eq!(height(false), H);
        assert!(height(true) > H);
        let v = View { page: Page::Offer, hover: None, phase: 0.0 };
        let (a, b) = (items_in(&v, false), items_in(&v, true));
        assert_eq!(items(&v), a);
        assert_eq!(a[0].1[1] + height(true) - H, b[0].1[1]);
        // the box of what is new is under the card and above the buttons
        assert!(CARD_Y + CARD_H + NEWS_GAP + NEWS_HEAD + NEWS_BOX < b[0].1[1]);
        // drawn whole with and without it, scrolled anywhere, at two scales
        for s in [1.0, 1.5] {
            let lines = lay_out(&points(9), s);
            for news in [false, true] {
                let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((height(news) + 2.0 * M) * s).round() as i32);
                let mut buf = vec![0u8; (lw * lh * 4) as usize];
                for first in [0, 3, 99] {
                    draw_with(&mut buf, lw, lh, s, &v, None, "9.9.9", news.then_some((&lines[..], first)));
                    assert!(buf.chunks_exact(4).any(|p| p[3] > 0));
                }
            }
        }
    }
}
