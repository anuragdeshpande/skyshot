//! Skyshot's own print window (instead of the system's generic one): the sheet as it will
//! print on the left, and on the right the printer, how large the picture is on the paper, which
//! way the sheet is turned, how many copies and whether in colour. What changes glides to its
//! new place, as elsewhere. Here is where the picture falls on the paper, and how the window
//! is measured, driven and drawn; the printers and the window itself are each system's own.

use crate::draw::*;
use crate::glass;
use crate::text::{self, Font};
use crate::ui::anim::{self, Glide};
use tiny_skia::{FillRule, FilterQuality, Paint, Pattern, Pixmap, PixmapMut, PixmapPaint, SpreadMode, Transform};

/// Whether this system prints (it has the window of this file and a way to the printers).
/// Where it does not yet, there is no Print button, the menu's Print is greyed out, and
/// Ctrl+P (Cmd+P) saves a PDF as it did before.
pub const PRINTS: bool = true;

/// The window, in design units.
pub const W: f32 = 720.0;
pub const H: f32 = 446.0;
/// Room around it for its shadow.
pub const M: f32 = 34.0;
const HEAD: f32 = 48.0;
const FOOT: f32 = 60.0;
/// The part with the sheet.
const PREV_W: f32 = 312.0;
const P: f32 = 20.0;
/// The labels' column.
const LW: f32 = 92.0;
const ROW: f32 = 32.0;
/// How long a change takes to settle, in seconds.
const GLIDE: f32 = 0.22;
/// The most copies in one go.
pub const COPIES_MAX: u32 = 99;

/// How large the picture is on the paper.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Size {
    /// The whole picture, as large as fits the printable area.
    Fit,
    /// The printable area filled; what does not fit is cut off evenly at both sides.
    Fill,
    /// A pixel of the picture a ninety-sixth of an inch, as on a screen at 100 %.
    Actual,
}

/// Which way the sheet is turned.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Turn {
    /// As the picture is: on its side for a picture wider than it is high.
    Auto,
    Portrait,
    Landscape,
}

/// A sheet of paper in the printer's own dots: the whole sheet, the part it can print on (x, y,
/// w, h from the sheet's corner) and how many dots it puts in an inch.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Paper {
    pub size: (i32, i32),
    pub printable: (i32, i32, i32, i32),
    pub dpi: (i32, i32),
}

impl Paper {
    /// An A4 sheet at 300 dots an inch with a small margin: what the preview shows until the
    /// printer has said what it prints on.
    pub fn a4(landscape: bool) -> Paper {
        let (w, h) = if landscape { (3508, 2480) } else { (2480, 3508) };
        Paper { size: (w, h), printable: (60, 60, w - 120, h - 120), dpi: (300, 300) }
    }
}

/// Where the picture falls: `dst` on the paper, in dots from the corner of the printable area;
/// `src` the part of the picture that is printed, in its own pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Placed {
    pub dst: (i32, i32, i32, i32),
    pub src: (u32, u32, u32, u32),
}

/// Whether the sheet lies on its side for this picture.
pub fn landscape(turn: Turn, pic: (u32, u32)) -> bool {
    match turn {
        Turn::Auto => pic.0 > pic.1,
        Turn::Portrait => false,
        Turn::Landscape => true,
    }
}

/// Where a picture of `pic` pixels falls on `paper`. None for a picture or a paper of no size.
pub fn place(pic: (u32, u32), paper: &Paper, size: Size) -> Option<Placed> {
    let (iw, ih) = (pic.0 as f64, pic.1 as f64);
    let (pw, ph) = (paper.printable.2 as f64, paper.printable.3 as f64);
    if iw < 1.0 || ih < 1.0 || pw < 1.0 || ph < 1.0 || paper.dpi.0 < 1 || paper.dpi.1 < 1 {
        return None;
    }
    let whole = (0u32, 0u32, pic.0, pic.1);
    // (a part of the picture, in its middle, at least a pixel each way)
    let middle = |w: f64, h: f64| {
        let (w, h) = ((w.round() as u32).clamp(1, pic.0), (h.round() as u32).clamp(1, pic.1));
        ((pic.0 - w) / 2, (pic.1 - h) / 2, w, h)
    };
    let centred = |w: f64, h: f64| {
        let (w, h) = ((w.round() as i32).clamp(1, pw as i32), (h.round() as i32).clamp(1, ph as i32));
        ((pw as i32 - w) / 2, (ph as i32 - h) / 2, w, h)
    };
    Some(match size {
        Size::Fit => {
            let k = (pw / iw).min(ph / ih);
            Placed { dst: centred(iw * k, ih * k), src: whole }
        }
        Size::Fill => {
            let k = (pw / iw).max(ph / ih);
            Placed { dst: (0, 0, pw as i32, ph as i32), src: middle(pw / k, ph / k) }
        }
        Size::Actual => {
            let (kx, ky) = (paper.dpi.0 as f64 / 96.0, paper.dpi.1 as f64 / 96.0);
            // (larger than the sheet: its middle is printed, at that size)
            Placed { dst: centred((iw * kx).min(pw), (ih * ky).min(ph)), src: middle((pw / kx).min(iw), (ph / ky).min(ih)) }
        }
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    Close,
    /// The printer's name: opens the list of printers.
    Printer,
    /// Opens the printer's own settings (paper, quality, both sides).
    Settings,
    Size(Size),
    Turn(Turn),
    Fewer,
    More,
    /// In colour (true) or in black and white.
    Color(bool),
    Cancel,
    Print,
}

/// What a click asks of the system (everything else the window does by itself).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Close,
    PickPrinter,
    Settings,
    Print,
}

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Ready,
    /// The picture is on its way to the printer.
    Printing,
    /// The printer did not take it.
    Failed,
}

pub struct View {
    /// The picture's size, in pixels.
    pub pic: (u32, u32),
    /// The printers installed, the default one first; None while they are looked for.
    pub printers: Option<Vec<String>>,
    pub chosen: usize,
    /// The chosen printer's sheet standing upright and on its side; None until it has said.
    pub papers: Option<[Paper; 2]>,
    /// The paper's name as the printer calls it ("A4").
    pub form: String,
    /// The chosen printer prints colour.
    pub color_device: bool,
    pub size: Size,
    pub turn: Turn,
    pub copies: u32,
    pub color: bool,
    pub hover: Option<Item>,
    /// How lit each control is: its hover fades in and out, a press shows firmer (W15). A
    /// host tells it when a button goes down (`lit.press`) and up (`lit.release`).
    pub lit: crate::ui::lit::Lit<Item>,
    pub state: State,
    /// The window gives frames while something glides; without, everything is at its place at
    /// once. Each system's window sets this.
    pub animate: bool,
    opened: std::time::Instant,
    /// The sheet's size in the preview, in design units, and where the picture lies on it, as
    /// parts of the sheet (x, y, w, h).
    sheet: [Glide; 2],
    shot: [Glide; 4],
    /// Where the lit part of each choice of several stands (size, turn, colour), as a place
    /// among its parts.
    pills: [Glide; 3],
}

impl View {
    pub fn new(pic: (u32, u32)) -> View {
        let mut v = View {
            pic,
            printers: None,
            chosen: 0,
            papers: None,
            form: String::new(),
            color_device: true,
            size: Size::Fit,
            turn: Turn::Auto,
            copies: 1,
            color: true,
            hover: None,
            lit: crate::ui::lit::Lit::new(),
            state: State::Ready,
            animate: false,
            opened: crate::ui::anim::now(),
            sheet: [Glide::at(0.0); 2],
            shot: [Glide::at(0.0); 4],
            pills: [Glide::at(0.0); 3],
        };
        v.settle(false);
        v
    }

    /// The printers that were found (an empty list: none is installed).
    pub fn set_printers(&mut self, list: Vec<String>) {
        self.printers = Some(list);
        self.chosen = 0;
        self.papers = None;
    }

    /// Another printer was picked: what it prints on is not known until `set_paper`.
    pub fn choose(&mut self, i: usize) {
        if self.printers.as_ref().map(|l| i < l.len()).unwrap_or(false) && i != self.chosen {
            self.chosen = i;
            self.papers = None;
            self.form.clear();
            self.state = State::Ready;
        }
    }

    /// What the chosen printer prints on (upright, on its side), what it calls that paper, and
    /// whether it prints colour.
    pub fn set_paper(&mut self, papers: [Paper; 2], form: &str, color_device: bool) {
        self.papers = Some(papers);
        self.form = form.chars().take(40).collect();
        self.color_device = color_device;
        self.settle(self.animate);
    }

    pub fn printer(&self) -> Option<&str> {
        self.printers.as_ref().and_then(|l| l.get(self.chosen)).map(|s| s.as_str())
    }

    pub fn is_landscape(&self) -> bool {
        landscape(self.turn, self.pic)
    }

    /// The sheet as it is turned now (an A4 sheet until the printer has said).
    pub fn paper(&self) -> Paper {
        let l = self.is_landscape();
        self.papers.map(|p| p[l as usize]).unwrap_or_else(|| Paper::a4(l))
    }

    pub fn placed(&self) -> Option<Placed> {
        place(self.pic, &self.paper(), self.size)
    }

    /// Whether the picture is printed in colour (a printer that prints none prints none).
    pub fn in_color(&self) -> bool {
        self.color && self.color_device
    }

    pub fn can_print(&self) -> bool {
        self.printer().is_some() && self.papers.is_some() && self.state != State::Printing && self.placed().is_some()
    }

    /// The room the sheet has in the preview, as [x, y, w, h] in design units.
    fn room() -> [f32; 4] {
        [30.0, HEAD + 26.0, PREV_W - 60.0, H - HEAD - 26.0 - 58.0]
    }

    /// How large the sheet is shown: as large as its room lets it be, in its own shape.
    fn sheet_size(paper: &Paper) -> (f32, f32) {
        let [_, _, rw, rh] = View::room();
        let (w, h) = (paper.size.0.max(1) as f32, paper.size.1.max(1) as f32);
        let k = (rw / w).min(rh / h);
        ((w * k).max(8.0), (h * k).max(8.0))
    }

    /// The sheet in the preview at this moment, as [x, y, w, h] in design units.
    pub fn sheet(&self) -> [f32; 4] {
        let [rx, ry, rw, rh] = View::room();
        let (w, h) = (self.sheet[0].val(), self.sheet[1].val());
        [rx + (rw - w) / 2.0, ry + (rh - h) / 2.0, w, h]
    }

    /// Sends everything that glides to where it now belongs.
    fn settle(&mut self, animate: bool) {
        let paper = self.paper();
        let (sw, sh) = View::sheet_size(&paper);
        self.sheet[0].go(sw, GLIDE, animate);
        self.sheet[1].go(sh, GLIDE, animate);
        if let Some(pl) = self.placed() {
            let (w, h) = (paper.size.0.max(1) as f32, paper.size.1.max(1) as f32);
            let parts = [(paper.printable.0 + pl.dst.0) as f32 / w, (paper.printable.1 + pl.dst.1) as f32 / h, pl.dst.2 as f32 / w, pl.dst.3 as f32 / h];
            for (g, v) in self.shot.iter_mut().zip(parts) {
                g.go(v, GLIDE, animate);
            }
        }
        let at = [
            match self.size {
                Size::Fit => 0.0,
                Size::Fill => 1.0,
                Size::Actual => 2.0,
            },
            match self.turn {
                Turn::Auto => 0.0,
                Turn::Portrait => 1.0,
                Turn::Landscape => 2.0,
            },
            if self.in_color() { 0.0 } else { 1.0 },
        ];
        for (g, v) in self.pills.iter_mut().zip(at) {
            g.go(v, GLIDE, animate);
        }
    }

    /// How far the window has arrived since it opened, 0 to 1 (it rises a little and fades in).
    pub fn arrived(&self) -> f32 {
        if !self.animate {
            return 1.0;
        }
        anim::ease_out(anim::progress(crate::ui::anim::since(self.opened).as_secs_f32(), anim::ARRIVE_S))
    }

    /// Whether anything is still on its way (the window asks for frames meanwhile).
    pub fn animating(&self) -> bool {
        self.animate && (self.arrived() < 1.0 || self.lit.busy(true) || self.sheet.iter().chain(&self.shot).chain(&self.pills).any(|g| g.busy()))
    }

    fn seg(y: f32, n: usize) -> impl Iterator<Item = [f32; 4]> {
        let (x, w) = (PREV_W + P + LW, W - PREV_W - 2.0 * P - LW);
        (0..n).map(move |i| [x + w * i as f32 / n as f32, y, w / n as f32, ROW])
    }

    fn rows() -> [f32; 6] {
        let printer = HEAD + 14.0;
        let link = printer + ROW + 6.0;
        let size = link + 22.0 + 12.0;
        let turn = size + ROW + 26.0;
        let copies = turn + ROW + 12.0;
        [printer, link, size, turn, copies, copies + ROW + 12.0]
    }

    /// Every part the mouse can take, as (item, [x, y, w, h]) in design units.
    pub fn items(&self) -> Vec<(Item, [f32; 4])> {
        let [printer, link, size, turn, copies, color] = View::rows();
        let (x, w) = (PREV_W + P + LW, W - PREV_W - 2.0 * P - LW);
        let by = H - FOOT + (FOOT - 34.0) / 2.0;
        let mut v = vec![
            (Item::Close, [W - P - 22.0, (HEAD - 28.0) / 2.0, 28.0, 28.0]),
            (Item::Printer, [x, printer, w, ROW]),
            (Item::Settings, [x - 4.0, link, 132.0, 22.0]),
            (Item::Fewer, [x, copies, ROW, ROW]),
            (Item::More, [x + ROW + 44.0, copies, ROW, ROW]),
            (Item::Print, [W - P - 104.0, by, 104.0, 34.0]),
            (Item::Cancel, [W - P - 104.0 - 8.0 - 88.0, by, 88.0, 34.0]),
        ];
        v.extend(View::seg(size, 3).zip([Size::Fit, Size::Fill, Size::Actual]).map(|(r, s)| (Item::Size(s), r)));
        v.extend(View::seg(turn, 3).zip([Turn::Auto, Turn::Portrait, Turn::Landscape]).map(|(r, t)| (Item::Turn(t), r)));
        v.extend(View::seg(color, 2).zip([true, false]).map(|(r, c)| (Item::Color(c), r)));
        v
    }

    pub fn item_at(&self, x: f32, y: f32) -> Option<Item> {
        self.items().into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }

    /// Whether (x, y) is on the title strip, where the window is moved by.
    pub fn on_title(&self, x: f32, y: f32) -> bool {
        (0.0..W).contains(&x) && (0.0..HEAD).contains(&y) && self.item_at(x, y).is_none()
    }

    /// Whether a part can be used now.
    pub fn enabled(&self, item: Item) -> bool {
        let busy = self.state == State::Printing;
        match item {
            Item::Close | Item::Cancel => !busy,
            Item::Print => self.can_print(),
            Item::Printer => !busy && self.printers.as_ref().map(|l| !l.is_empty()).unwrap_or(false),
            Item::Settings => !busy && self.papers.is_some(),
            Item::Fewer => !busy && self.copies > 1,
            Item::More => !busy && self.copies < COPIES_MAX,
            Item::Color(true) => !busy && self.color_device,
            _ => !busy,
        }
    }

    /// A click on a part: the window changes what it can by itself, and says what the system
    /// is to do for the rest.
    pub fn click(&mut self, item: Item) -> Option<Act> {
        if !self.enabled(item) {
            return None;
        }
        match item {
            Item::Close | Item::Cancel => return Some(Act::Close),
            Item::Printer => return Some(Act::PickPrinter),
            Item::Settings => return Some(Act::Settings),
            Item::Print => return Some(Act::Print),
            Item::Size(s) => self.size = s,
            Item::Turn(t) => self.turn = t,
            Item::Fewer => self.copies -= 1,
            Item::More => self.copies += 1,
            Item::Color(c) => self.color = c,
        }
        if self.state == State::Failed {
            self.state = State::Ready;
        }
        self.settle(self.animate);
        None
    }

    /// The line under the size: what that choice does with this picture on this sheet.
    pub fn hint(&self) -> &'static str {
        match self.size {
            Size::Fit => "The whole picture, as large as fits the sheet.",
            Size::Fill => "Fills the sheet; what does not fit is cut off.",
            Size::Actual => match self.placed() {
                Some(p) if p.src.2 < self.pic.0 || p.src.3 < self.pic.1 => "Larger than the sheet: its middle is printed.",
                _ => "The size it has on a screen at 100 %.",
            },
        }
    }

    /// The line at the window's foot.
    pub fn says(&self) -> String {
        match (&self.state, &self.printers) {
            (State::Printing, _) => "Sending to the printer…".to_string(),
            // (the button beside it says what to do next: "Try again")
            (State::Failed, _) => "The printer did not take it".to_string(),
            (_, None) => "Looking for printers…".to_string(),
            (_, Some(l)) if l.is_empty() => "No printer installed".to_string(),
            _ if self.papers.is_none() => "Asking the printer about its paper…".to_string(),
            _ => {
                let turned = if self.is_landscape() { "Landscape" } else { "Portrait" };
                let copies = if self.copies == 1 { "1 copy".to_string() } else { format!("{} copies", self.copies) };
                if self.form.is_empty() {
                    format!("{turned} · {copies}")
                } else {
                    format!("{} · {turned} · {copies}", self.form)
                }
            }
        }
    }
}

/// How strong the hairline around a field and around the preview is (a shade more on the
/// black theme, as every layer: `la`).
fn edge() -> u8 {
    la(22)
}

/// The picture made small for the preview: at most 640 pixels at scale 1 on its longer side.
pub fn preview(img: &crate::output::Image, s: f32) -> Option<Pixmap> {
    let full = crate::ui::pin::prepare(img)?;
    let most = 640.0 * s;
    let k = (most / img.w.max(1) as f32).min(most / img.h.max(1) as f32).min(1.0);
    let (w, h) = (((img.w as f32 * k).round() as u32).max(1), ((img.h as f32 * k).round() as u32).max(1));
    let mut out = Pixmap::new(w, h)?;
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
    out.draw_pixmap(0, 0, full.as_ref(), &paint, Transform::from_scale(w as f32 / img.w.max(1) as f32, h as f32 / img.h.max(1) as f32), None);
    Some(out)
}

/// The same picture in greys, as a printer prints it in black and white.
pub fn gray(pm: &Pixmap) -> Pixmap {
    let mut out = pm.clone();
    for p in out.data_mut().chunks_exact_mut(4) {
        // (the buffer is BGRA)
        let y = ((p[2] as u32 * 299 + p[1] as u32 * 587 + p[0] as u32 * 114) / 1000) as u8;
        p[0] = y;
        p[1] = y;
        p[2] = y;
    }
    out
}

/// Draws the window into a premultiplied BGRA buffer of lw x lh pixels (the window and the
/// room for its shadow). `bd` is the blurred screen behind it; `pic` the picture from
/// `preview`, in colour or in greys as `View::in_color` says.
pub fn draw(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, bd: Option<&Pixmap>, pic: Option<&Pixmap>) {
    buf.fill(0);
    let o = (M * s).round();
    let u = |x: f32| o + x * s;
    let mut labels: Vec<(String, f32, f32, Font, u32)> = Vec::new();
    let th = |f: Font| text::measure("Ag", f, s).1 as f32 / s;
    let tw = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
    let [printer, _, size, turn, copies, color] = View::rows();
    let lx = PREV_W + P;
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        glass::panel(&mut pm, bd, o, o, W * s, (H * s).round(), 14.0 * s, s, 132);

        // The title.
        labels.push(("Print".to_string(), P, (HEAD - th(Font::Strong)) / 2.0, Font::Strong, ink()));
        fill_rect(&mut pm, u(0.0) + 1.0, u(HEAD).round(), W * s - 2.0, 1.0, layer(), la(18));

        // The preview: a sunken ground, and on it the sheet with the picture where it prints.
        fill_rrect(&mut pm, u(14.0), u(HEAD + 12.0), (PREV_W - 28.0) * s, (H - HEAD - 24.0) * s, 10.0 * s, 0x000000, if theme() == 1 { 16 } else { 70 });
        stroke_rrect(&mut pm, u(14.0), u(HEAD + 12.0), (PREV_W - 28.0) * s, (H - HEAD - 24.0) * s, 10.0 * s, 1.0, layer(), edge());
        let [sx, sy, sw, sh] = v.sheet();
        let (px, py, pw, ph) = (u(sx).round(), u(sy).round(), (sw * s).round().max(2.0), (sh * s).round().max(2.0));
        for i in (1..=6).rev() {
            let g = i as f32 * 1.5 * s;
            fill_rrect(&mut pm, px - g, py - g + 3.0 * s, pw + 2.0 * g, ph + 2.0 * g, 2.0 * s + g, 0x000000, 9);
        }
        fill_rect(&mut pm, px, py, pw, ph, 0xffffff, 255);
        if let (Some(pic), Some(pl)) = (pic, v.placed()) {
            let [fx, fy, fw, fh] = [v.shot[0].val(), v.shot[1].val(), v.shot[2].val(), v.shot[3].val()];
            // (never beyond the sheet, also while it glides)
            let (l, t) = ((px + fx * pw).max(px), (py + fy * ph).max(py));
            let (r, b) = ((px + (fx + fw) * pw).min(px + pw), (py + (fy + fh) * ph).min(py + ph));
            if r - l >= 1.0 && b - t >= 1.0 {
                // The part of the picture that is printed, stretched over where it falls.
                let (kx, ky) = (pic.width() as f32 / v.pic.0.max(1) as f32, pic.height() as f32 / v.pic.1.max(1) as f32);
                let (cx, cy, cw, ch) = (pl.src.0 as f32 * kx, pl.src.1 as f32 * ky, (pl.src.2 as f32 * kx).max(1.0), (pl.src.3 as f32 * ky).max(1.0));
                let (zx, zy) = ((r - l) / cw, (b - t) / ch);
                if let Some(rect) = tiny_skia::Rect::from_ltrb(l, t, r, b) {
                    let mut p = Paint::default();
                    p.shader = Pattern::new(pic.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, 1.0, Transform::from_scale(zx, zy).post_translate(l - cx * zx, t - cy * zy));
                    pm.fill_path(&tiny_skia::PathBuilder::from_rect(rect), &p, FillRule::Winding, Transform::identity(), None);
                }
            }
        }
        stroke_rrect(&mut pm, px - 0.5, py - 0.5, pw + 1.0, ph + 1.0, 1.0, 1.0, 0x000000, 46);
        // (what the sheet is, under it)
        let paper = v.paper();
        let mm = |d: i32, dpi: i32| (d as f32 / dpi.max(1) as f32 * 25.4).round() as i32;
        let cap = if v.form.is_empty() { format!("{} × {} mm", mm(paper.size.0, paper.dpi.0), mm(paper.size.1, paper.dpi.1)) } else { format!("{} · {} × {} mm", v.form, mm(paper.size.0, paper.dpi.0), mm(paper.size.1, paper.dpi.1)) };
        let cap = crate::ui::panel::fit_end(&cap, PREV_W - 60.0, Font::Small, s);
        labels.push((cap.clone(), (PREV_W - tw(&cap, Font::Small)) / 2.0, H - 44.0, Font::Small, muted()));

        // The labels' column.
        for (t, y) in [("Printer", printer), ("Size", size), ("Orientation", turn), ("Copies", copies), ("Print in", color)] {
            labels.push((t.to_string(), lx, y + (ROW - th(Font::Small)) / 2.0, Font::Small, muted()));
        }
        labels.push((v.hint().to_string(), lx + LW, size + ROW + 5.0, Font::Small, muted()));

        // The choices of several: a lit part that glides under the one chosen.
        let chosen = [3usize, 3, 2];
        for (k, (y, n)) in [(size, 3usize), (turn, 3), (color, 2)].into_iter().enumerate() {
            let (x, w) = (lx + LW, W - PREV_W - 2.0 * P - LW);
            fill_rrect(&mut pm, u(x), u(y), w * s, ROW * s, 8.0 * s, layer(), la(16));
            stroke_rrect(&mut pm, u(x), u(y), w * s, ROW * s, 8.0 * s, 1.0, layer(), edge());
            let cell = w / n as f32;
            let at = v.pills[k].val().clamp(0.0, (chosen[k] - 1) as f32);
            fill_rrect(&mut pm, u(x + cell * at + 3.0), u(y + 3.0), (cell - 6.0) * s, (ROW - 6.0) * s, 6.0 * s, ACCENT_FILL, 255);
        }
        v.lit.see(v.hover.filter(|i| v.enabled(*i)), v.animate);
        for (item, [x, y, w, h]) in v.items() {
            let hot = v.hover == Some(item) && v.enabled(item);
            let on = v.enabled(item);
            // (how lit its tile is: the hover as far as it has faded, firmer while pressed)
            let lit = if on { v.lit.tile(item, v.animate) } else { 0.0 };
            match item {
                Item::Close => {
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, lit, true, true, s);
                    draw_icon(&mut pm, Icon::Close, u(x + w / 2.0), u(y + h / 2.0), crate::draw::CLOSE_GLYPH * s, crate::draw::close_ink(hot));
                }
                Item::Printer => {
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, layer(), la(16));
                    stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, 1.0, layer(), edge());
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, lit, false, true, s);
                    draw_icon(&mut pm, Icon::Print, u(x + 16.0), u(y + h / 2.0), 15.0 * s, soft());
                    // (a small arrow down at its right end: it opens a list)
                    let (ax, ay) = (u(x + w - 16.0), u(y + h / 2.0));
                    let mut pb = tiny_skia::PathBuilder::new();
                    pb.move_to(ax - 4.0 * s, ay - 2.0 * s);
                    pb.line_to(ax, ay + 2.0 * s);
                    pb.line_to(ax + 4.0 * s, ay - 2.0 * s);
                    if let Some(path) = pb.finish() {
                        let stroke = tiny_skia::Stroke { width: 1.5 * s, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
                        pm.stroke_path(&path, &paint(muted(), 255), &stroke, Transform::identity(), None);
                    }
                    let name = match (&v.printers, v.printer()) {
                        (None, _) => "Looking for printers…".to_string(),
                        (_, Some(n)) => n.to_string(),
                        _ => "No printer".to_string(),
                    };
                    let name = crate::ui::panel::fit_end(&name, w - 32.0 - 28.0, Font::Body, s);
                    labels.push((name, x + 32.0, y + (h - th(Font::Body)) / 2.0, Font::Body, if v.printer().is_some() { ink() } else { muted() }));
                }
                Item::Settings => {
                    let t = "Printer settings…";
                    hover_tile(&mut pm, u(x), u(y), (tw(t, Font::Small) + 8.0) * s, h * s, 6.0 * s, lit, false, false, s);
                    labels.push((t.to_string(), x + 4.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if on { tool_ink() } else { faint() }));
                }
                Item::Size(_) | Item::Turn(_) | Item::Color(_) => {
                    let (t, chosen) = match item {
                        Item::Size(Size::Fit) => ("Fit to page", v.size == Size::Fit),
                        Item::Size(Size::Fill) => ("Fill page", v.size == Size::Fill),
                        Item::Size(Size::Actual) => ("Actual size", v.size == Size::Actual),
                        Item::Turn(Turn::Auto) => ("Auto", v.turn == Turn::Auto),
                        Item::Turn(Turn::Portrait) => ("Portrait", v.turn == Turn::Portrait),
                        Item::Turn(Turn::Landscape) => ("Landscape", v.turn == Turn::Landscape),
                        Item::Color(true) => ("Color", v.in_color()),
                        _ => ("Black and white", !v.in_color()),
                    };
                    if !chosen {
                        hover_tile(&mut pm, u(x + 3.0), u(y + 3.0), (w - 6.0) * s, (h - 6.0) * s, 6.0 * s, lit, false, true, s);
                    }
                    let rgb = if chosen { 0xffffff } else if on { soft() } else { faint() };
                    labels.push((t.to_string(), x + (w - tw(t, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, rgb));
                }
                Item::Fewer | Item::More => {
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, layer(), la(16));
                    stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, 1.0, layer(), edge());
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, lit, false, true, s);
                    let rgb = if on { ink() } else { faint() };
                    let (cx, cy) = (u(x + w / 2.0).round(), u(y + h / 2.0).round());
                    fill_rect(&mut pm, cx - 5.0 * s, cy - 0.75 * s, 10.0 * s, 1.5 * s, rgb, 255);
                    if item == Item::More {
                        fill_rect(&mut pm, cx - 0.75 * s, cy - 5.0 * s, 1.5 * s, 10.0 * s, rgb, 255);
                    }
                }
                Item::Print => {
                    let t = if v.state == State::Failed { "Try again" } else { "Print" };
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, lit, false, true, s);
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, ACCENT_FILL, if on { 255 } else { 96 });
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, 0xffffff, (FILL_LIT as f32 * lit.min(1.0)) as u8);
                    labels.push((t.to_string(), x + (w - tw(t, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, 0xffffff));
                }
                Item::Cancel => {
                    fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, layer(), la(18));
                    stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, 1.0, layer(), edge());
                    hover_tile(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, lit, false, true, s);
                    labels.push(("Cancel".to_string(), x + (w - tw("Cancel", Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if on { ink() } else { faint() }));
                }
            }
        }
        // (how many copies, between its two buttons)
        let n = v.copies.to_string();
        labels.push((n.clone(), lx + LW + ROW + (44.0 - tw(&n, Font::Body)) / 2.0, copies + (ROW - th(Font::Body)) / 2.0, Font::Body, ink()));

        // The foot: what will happen, left of the buttons.
        fill_rect(&mut pm, u(PREV_W), u(H - FOOT).round(), (W - PREV_W) * s - 1.0, 1.0, layer(), la(18));
        // (said in full: what does not fit beside the buttons takes a second line; what went
        // wrong in the one colour and with the one icon of every failure)
        let failed = v.state == State::Failed;
        let lead = if failed { 20.0 } else { 0.0 };
        let lines = crate::ui::panel::wrap(&v.says(), W - PREV_W - 2.0 * P - 104.0 - 8.0 - 88.0 - 12.0 - lead, Font::Small, s, 2);
        let step = th(Font::Small) + 1.0;
        let top = H - FOOT + (FOOT - step * lines.len() as f32 + 1.0) / 2.0;
        if failed {
            draw_icon(&mut pm, Icon::Warn, u(lx + 7.0), u(H - FOOT / 2.0), 14.0 * s, warn());
        }
        for (i, l) in lines.into_iter().enumerate() {
            labels.push((l, lx + lead, top + i as f32 * step, Font::Small, if failed { warn() } else { soft() }));
        }
    }
    for (t, x, y, font, rgb) in labels {
        text::draw(buf, lw, lh, (o + x * s).round() as i32, (o + y * s).round() as i32, &t, font, rgb, 255, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a4() -> Paper {
        // (600 dots an inch, 5 mm that cannot be printed on at each edge)
        Paper { size: (4961, 7016), printable: (118, 118, 4725, 6780), dpi: (600, 600) }
    }

    fn a4_wide() -> Paper {
        Paper { size: (7016, 4961), printable: (118, 118, 6780, 4725), dpi: (600, 600) }
    }

    fn ready(pic: (u32, u32)) -> View {
        let mut v = View::new(pic);
        v.set_printers(vec!["Office printer".to_string(), "Print to PDF".to_string()]);
        v.set_paper([a4(), a4_wide()], "A4", true);
        v
    }

    #[test]
    fn the_whole_picture_fits_the_printable_area_and_keeps_its_shape() {
        for pic in [(1600u32, 1000u32), (1000, 1600), (300, 300), (5000, 40), (40, 5000)] {
            for paper in [a4(), a4_wide()] {
                let p = place(pic, &paper, Size::Fit).unwrap();
                let (x, y, w, h) = p.dst;
                assert!(x >= 0 && y >= 0 && x + w <= paper.printable.2 && y + h <= paper.printable.3, "{pic:?}: {p:?}");
                assert_eq!(p.src, (0, 0, pic.0, pic.1));
                // (it touches two opposite edges, and is centred)
                assert!(w == paper.printable.2 || h == paper.printable.3);
                assert!((x * 2 + w - paper.printable.2).abs() <= 1 && (y * 2 + h - paper.printable.3).abs() <= 1);
                let (a, b) = (pic.0 as f64 / pic.1 as f64, w as f64 / h as f64);
                assert!(w <= 3 || h <= 3 || (a / b - 1.0).abs() < 0.02, "{pic:?}: {w} x {h}");
            }
        }
    }

    #[test]
    fn a_filled_sheet_is_covered_whole_and_the_picture_is_cut_evenly() {
        let paper = a4();
        let p = place((1600, 1000), &paper, Size::Fill).unwrap();
        assert_eq!(p.dst, (0, 0, paper.printable.2, paper.printable.3));
        // (a wide picture on an upright sheet: its whole height, the middle of its width)
        assert_eq!((p.src.1, p.src.3), (0, 1000));
        assert!(p.src.2 < 1600 && (p.src.0 * 2 + p.src.2).abs_diff(1600) <= 1);
        let (a, b) = (p.src.2 as f64 / p.src.3 as f64, paper.printable.2 as f64 / paper.printable.3 as f64);
        assert!((a / b - 1.0).abs() < 0.01, "the part cut out has not the sheet's shape: {p:?}");
        // (a picture of the sheet's own shape is not cut at all)
        let p = place((4725, 6780), &paper, Size::Fill).unwrap();
        assert_eq!(p.src, (0, 0, 4725, 6780));
    }

    #[test]
    fn at_its_actual_size_a_pixel_is_a_ninety_sixth_of_an_inch() {
        let paper = a4();
        let p = place((480, 96), &paper, Size::Actual).unwrap();
        // (five inches by one, at 600 dots an inch)
        assert_eq!((p.dst.2, p.dst.3), (3000, 600));
        assert_eq!(p.src, (0, 0, 480, 96));
        assert!((p.dst.0 * 2 + 3000 - paper.printable.2).abs() <= 1);
        // (larger than the sheet: the sheet is filled with the picture's middle, at that size)
        let p = place((4000, 3000), &paper, Size::Actual).unwrap();
        assert_eq!(p.dst, (0, 0, paper.printable.2, paper.printable.3));
        assert_eq!((p.src.2, p.src.3), (756, 1085));
        assert!((p.src.0 * 2 + p.src.2).abs_diff(4000) <= 1 && (p.src.1 * 2 + p.src.3).abs_diff(3000) <= 1);
    }

    #[test]
    fn nothing_is_placed_without_a_picture_or_a_sheet() {
        assert!(place((0, 10), &a4(), Size::Fit).is_none());
        assert!(place((10, 10), &Paper { size: (0, 0), printable: (0, 0, 0, 0), dpi: (600, 600) }, Size::Fill).is_none());
        assert!(place((10, 10), &Paper { dpi: (0, 0), ..a4() }, Size::Actual).is_none());
        // (a picture of one pixel is placed all the same)
        for size in [Size::Fit, Size::Fill, Size::Actual] {
            let p = place((1, 1), &a4(), size).unwrap();
            assert!(p.dst.2 >= 1 && p.dst.3 >= 1 && p.src.2 == 1 && p.src.3 == 1);
        }
    }

    #[test]
    fn the_sheet_turns_with_the_picture_unless_told_otherwise() {
        assert!(landscape(Turn::Auto, (1600, 1000)) && !landscape(Turn::Auto, (1000, 1600)) && !landscape(Turn::Auto, (500, 500)));
        assert!(!landscape(Turn::Portrait, (1600, 1000)) && landscape(Turn::Landscape, (1000, 1600)));
        let mut v = ready((1600, 1000));
        assert!(v.is_landscape() && v.paper() == a4_wide());
        v.click(Item::Turn(Turn::Portrait));
        assert!(!v.is_landscape() && v.paper() == a4());
    }

    #[test]
    fn the_sheet_never_leaves_its_room_in_the_preview() {
        let [rx, ry, rw, rh] = View::room();
        assert!(rx >= 14.0 && rx + rw <= PREV_W - 14.0 && ry >= HEAD + 12.0 && ry + rh <= H - 12.0);
        // (every shape of paper, upright and on its side, also far from A4)
        for (w, h) in [(4961, 7016), (7016, 4961), (2400, 2400), (9000, 600), (600, 9000), (1, 1)] {
            let paper = Paper { size: (w, h), printable: (0, 0, w, h), dpi: (600, 600) };
            let mut v = View::new((1600, 1000));
            v.set_printers(vec!["P".to_string()]);
            v.set_paper([paper, paper], "", true);
            let [x, y, sw, sh] = v.sheet();
            assert!(x >= rx - 0.01 && y >= ry - 0.01 && x + sw <= rx + rw + 0.01 && y + sh <= ry + rh + 0.01, "{w} x {h}: {:?}", v.sheet());
        }
        // (and the picture never lies beyond the sheet, whatever is chosen)
        let mut v = ready((1600, 1000));
        for turn in [Turn::Auto, Turn::Portrait, Turn::Landscape] {
            for size in [Size::Fit, Size::Fill, Size::Actual] {
                v.click(Item::Turn(turn));
                v.click(Item::Size(size));
                let [fx, fy, fw, fh] = [v.shot[0].val(), v.shot[1].val(), v.shot[2].val(), v.shot[3].val()];
                assert!(fx >= 0.0 && fy >= 0.0 && fx + fw <= 1.0001 && fy + fh <= 1.0001, "{turn:?} {size:?}: {fx} {fy} {fw} {fh}");
            }
        }
    }

    #[test]
    fn every_part_is_hit_where_it_is_drawn_and_none_overlaps_another() {
        let v = ready((1600, 1000));
        let its = v.items();
        for (item, r) in &its {
            assert!(r[0] >= PREV_W - 4.0 && r[0] + r[2] <= W && r[1] >= 0.0 && r[1] + r[3] <= H, "{item:?} {r:?}");
            assert_eq!(v.item_at(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), Some(*item));
        }
        for (a, (ia, ra)) in its.iter().enumerate() {
            for (ib, rb) in its.iter().skip(a + 1) {
                let apart = ra[0] + ra[2] <= rb[0] + 0.01 || rb[0] + rb[2] <= ra[0] + 0.01 || ra[1] + ra[3] <= rb[1] + 0.01 || rb[1] + rb[3] <= ra[1] + 0.01;
                assert!(apart, "{ia:?} {ra:?} lies on {ib:?} {rb:?}");
            }
        }
        assert!(v.on_title(100.0, 10.0) && !v.on_title(100.0, HEAD + 4.0));
    }

    #[test]
    fn clicks_change_what_the_window_can_and_ask_the_system_for_the_rest() {
        let mut v = ready((1600, 1000));
        assert_eq!(v.click(Item::Size(Size::Fill)), None);
        assert_eq!(v.size, Size::Fill);
        assert_eq!(v.click(Item::Color(false)), None);
        assert!(!v.in_color());
        assert_eq!(v.click(Item::Printer), Some(Act::PickPrinter));
        assert_eq!(v.click(Item::Settings), Some(Act::Settings));
        assert_eq!(v.click(Item::Print), Some(Act::Print));
        assert_eq!(v.click(Item::Cancel), Some(Act::Close));
        // (copies stay between one and the most)
        assert_eq!(v.click(Item::Fewer), None);
        assert_eq!(v.copies, 1);
        for _ in 0..200 {
            v.click(Item::More);
        }
        assert_eq!(v.copies, COPIES_MAX);
        assert!(!v.enabled(Item::More) && v.enabled(Item::Fewer));
        // (while it prints nothing can be changed, and it cannot be sent twice)
        v.state = State::Printing;
        assert_eq!(v.click(Item::Print), None);
        assert_eq!(v.click(Item::Cancel), None);
        assert_eq!(v.click(Item::Size(Size::Fit)), None);
        assert_eq!(v.size, Size::Fill);
        // (after a failure, a change makes it ready again)
        v.state = State::Failed;
        v.click(Item::Size(Size::Fit));
        assert_eq!(v.state, State::Ready);
    }

    #[test]
    fn nothing_prints_until_there_is_a_printer_that_has_said_what_it_prints_on() {
        let mut v = View::new((800, 600));
        assert!(!v.can_print() && v.says().starts_with("Looking"));
        assert_eq!(v.click(Item::Print), None);
        assert_eq!(v.click(Item::Printer), None);
        v.set_printers(Vec::new());
        assert!(!v.can_print() && v.says().starts_with("No printer"));
        v.set_printers(vec!["A".to_string(), "B".to_string()]);
        assert!(!v.can_print() && v.says().starts_with("Asking"));
        v.set_paper([a4(), a4_wide()], "A4", false);
        assert!(v.can_print());
        assert_eq!(v.says(), "A4 · Landscape · 1 copy");
        // (a printer without colour prints in black and white whatever was chosen)
        assert!(!v.in_color() && !v.enabled(Item::Color(true)));
        // (another printer: asked again)
        v.choose(1);
        assert!(v.printer() == Some("B") && !v.can_print());
        v.choose(7);
        assert_eq!(v.chosen, 1);
        v.set_paper([a4(), a4_wide()], "", true);
        v.click(Item::More);
        assert_eq!(v.says(), "Landscape · 2 copies");
    }

    #[test]
    fn the_hint_says_what_the_size_does() {
        let mut v = ready((480, 96));
        assert!(v.hint().starts_with("The whole picture"));
        v.click(Item::Size(Size::Fill));
        assert!(v.hint().starts_with("Fills"));
        v.click(Item::Size(Size::Actual));
        assert!(v.hint().contains("100 %"));
        let mut v = ready((6000, 4000));
        v.click(Item::Size(Size::Actual));
        assert!(v.hint().starts_with("Larger than the sheet"));
    }

    #[test]
    fn with_frames_a_change_glides_and_then_stands_still() {
        let mut v = ready((1600, 1000));
        v.animate = true;
        std::thread::sleep(std::time::Duration::from_millis(220));
        assert!(!v.animating(), "it never stood still after opening");
        let before = v.sheet();
        v.click(Item::Turn(Turn::Portrait));
        assert!(v.animating());
        // (it starts from where it was)
        let now = v.sheet();
        assert!((now[2] - before[2]).abs() < 12.0, "the sheet jumped: {before:?} to {now:?}");
        std::thread::sleep(std::time::Duration::from_millis(260));
        assert!(!v.animating());
        let after = v.sheet();
        assert!(after[3] > after[2] && before[2] > before[3]);
        // (without frames it is there at once)
        let mut still = ready((1600, 1000));
        still.click(Item::Turn(Turn::Portrait));
        assert!(!still.animating() && still.sheet()[3] > still.sheet()[2]);
    }

    #[test]
    fn the_window_is_drawn_whole_in_every_theme_and_state() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let img = crate::output::Image { w: 320, h: 200, px: [200u8, 90, 40, 255].repeat(320 * 200) };
        let before = theme();
        for t in 0..3u8 {
            set_theme(t);
            for s in [1.0f32, 1.5] {
                let pic = preview(&img, s).unwrap();
                let grey = gray(&pic);
                let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
                let mut buf = vec![0u8; (lw * lh * 4) as usize];
                let mut v = ready((320, 200));
                for (state, color) in [(State::Ready, true), (State::Ready, false), (State::Printing, true), (State::Failed, true)] {
                    v.state = state;
                    v.color = color;
                    v.settle(false);
                    draw(&mut buf, lw, lh, s, &v, None, Some(if v.in_color() { &pic } else { &grey }));
                    let at = |x: f32, y: f32| (((M + y) * s) as i32 * lw + ((M + x) * s) as i32) as usize * 4;
                    assert!(buf[at(W / 2.0, H / 2.0) + 3] > 200);
                    assert_eq!(buf[3], 0);
                    // (the picture is on the sheet, in its colour or in grey)
                    let [sx, sy, sw, sh] = v.sheet();
                    let i = at(sx + sw / 2.0, sy + sh / 2.0);
                    if v.in_color() {
                        assert!(buf[i] > 150 && buf[i + 2] < 90, "theme {t}: {:?}", &buf[i..i + 4]);
                    } else {
                        assert!(buf[i] == buf[i + 1] && buf[i + 1] == buf[i + 2], "theme {t}: not grey: {:?}", &buf[i..i + 4]);
                    }
                    // (and the sheet's own white shows beside it, inside the sheet)
                    let j = at(sx + sw / 2.0, sy + 3.0);
                    assert_eq!(&buf[j..j + 3], &[255, 255, 255], "theme {t}: the sheet is not white");
                }
            }
        }
        set_theme(before);
    }

    #[test]
    fn on_the_black_theme_the_frames_are_a_shade_lighter() {
        let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = theme();
        set_theme(0);
        let dark = edge();
        set_theme(2);
        let oled = edge();
        set_theme(1);
        let light = edge();
        set_theme(before);
        assert!(oled > dark && (oled as u32) <= dark as u32 * 3 / 2, "{dark} then {oled}");
        assert!(light < dark);
    }

    #[test]
    fn the_preview_picture_is_small_and_keeps_its_shape() {
        let img = crate::output::Image { w: 3840, h: 2160, px: vec![255u8; 3840 * 2160 * 4] };
        let p = preview(&img, 1.0).unwrap();
        assert_eq!((p.width(), p.height()), (640, 360));
        let small = crate::output::Image { w: 30, h: 20, px: vec![255u8; 30 * 20 * 4] };
        let p = preview(&small, 2.0).unwrap();
        assert_eq!((p.width(), p.height()), (30, 20));
        let g = gray(&p);
        assert!(g.data().chunks_exact(4).all(|c| c[0] == c[1] && c[1] == c[2]));
    }
}
