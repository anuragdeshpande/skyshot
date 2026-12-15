//! Skyshot's print window on a Mac (how it is drawn and driven: ui/print.rs). One at a time,
//! in the middle of the screen the pointer is on; it moves by its title. The printers are the
//! ones macOS knows (NSPrinter), the default one first; the chosen one's paper comes from an
//! NSPrintInfo of its own, and "Printer settings…" is macOS's page setup for it (paper and its
//! size). The picture is printed by an NSPrintOperation without the system's panel: a view the
//! size of the sheet with the picture where the window shows it.

use super::capture;
use super::surface::{Ev, Kind, Surface, LEVEL_FLOAT};
use crate::output::Image;
use crate::ui::print::{self as ui, Act, Item, Paper, State, View, H, M, W};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;
use std::path::PathBuf;
use tiny_skia::Pixmap;

#[link(name = "AppKit", kind = "framework")]
extern "C" {
    static NSPrintCopies: &'static NSString;
    static NSPrintSaveJob: &'static NSString;
    static NSPrintJobSavingURL: &'static NSString;
}

/// The paper in the units of `ui::print::Paper`: a tenth of a point (720 to the inch), so that
/// a sheet keeps its exact size.
const DOTS: f64 = 10.0;

struct Print {
    surface: Surface,
    bd: Option<Pixmap>,
    s: f32,
    /// The window's top left corner (points, without the shadow's room).
    x: f64,
    y: f64,
    view: View,
    img: Image,
    /// The picture for the preview, in colour and in greys.
    pic: Option<(Pixmap, Pixmap)>,
    /// The chosen printer's print settings, once it has answered.
    info: Option<Retained<AnyObject>>,
    /// The title strip is held: where the pointer and the window were when it was taken.
    moving: Option<(f64, f64, f64, f64)>,
    ticking: bool,
}

thread_local! {
    static PRINT: RefCell<Option<Print>> = const { RefCell::new(None) };
}

/// The printers macOS knows, the default one first.
fn printers() -> Vec<String> {
    unsafe {
        let names: Retained<NSArray<NSString>> = msg_send![class!(NSPrinter), printerNames];
        let mut list: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        let default: Option<Retained<AnyObject>> = msg_send![class!(NSPrintInfo), defaultPrinter];
        if let Some(d) = default {
            let name: Retained<NSString> = msg_send![&*d, name];
            let name = name.to_string();
            if let Some(i) = list.iter().position(|n| *n == name) {
                let d = list.remove(i);
                list.insert(0, d);
            }
        }
        list
    }
}

/// Print settings of the printer of that name, as macOS has them for it.
fn info_for(name: &str) -> Option<Retained<AnyObject>> {
    unsafe {
        let printer: Option<Retained<AnyObject>> = msg_send![class!(NSPrinter), printerWithName: &*NSString::from_str(name)];
        let printer = printer?;
        let shared: Retained<AnyObject> = msg_send![class!(NSPrintInfo), sharedPrintInfo];
        let info: Retained<AnyObject> = msg_send![&*shared, copy];
        let _: () = msg_send![&*info, setPrinter: &*printer];
        Some(info)
    }
}

/// What the settings print on, upright and on its side, and the paper's name.
fn papers(info: &AnyObject) -> Option<([Paper; 2], String)> {
    unsafe {
        let was: isize = msg_send![info, orientation];
        let mut out = [Paper::a4(false); 2];
        for (i, turn) in [0isize, 1].into_iter().enumerate() {
            let _: () = msg_send![info, setOrientation: turn];
            let size: NSSize = msg_send![info, paperSize];
            let b: NSRect = msg_send![info, imageablePageBounds];
            if size.width < 1.0 || size.height < 1.0 {
                return None;
            }
            // (the printable part from the sheet's top left corner; macOS counts from the bottom)
            let top = size.height - (b.origin.y + b.size.height);
            let d = |v: f64| (v * DOTS).round() as i32;
            out[i] = Paper { size: (d(size.width), d(size.height)), printable: (d(b.origin.x), d(top), d(b.size.width), d(b.size.height)), dpi: (720, 720) };
        }
        let _: () = msg_send![info, setOrientation: was];
        let name: Option<Retained<NSString>> = msg_send![info, localizedPaperName];
        Some((out, name.map(|n| n.to_string()).unwrap_or_default()))
    }
}

/// The picture in greys (as it is printed in black and white).
fn grayed(img: &Image) -> Image {
    let mut px = img.px.clone();
    for p in px.chunks_exact_mut(4) {
        let y = ((p[2] as u32 * 299 + p[1] as u32 * 587 + p[0] as u32 * 114) / 1000) as u8;
        p[0] = y;
        p[1] = y;
        p[2] = y;
    }
    Image { w: img.w, h: img.h, px }
}

/// Prints `part` of the picture at `dst` (dots from the printable part's corner) on the sheet
/// of `info`, turned as asked, `copies` times. With `to` the job is written into that PDF file
/// instead (for the tests: never a real printer). False when macOS did not take it.
fn print_with(info: &AnyObject, landscape: bool, copies: u32, part: &Image, paper: &Paper, dst: (i32, i32, i32, i32), to: Option<&std::path::Path>) -> bool {
    let Some(png) = crate::output::encode_png(part) else { return false };
    unsafe {
        let info: Retained<AnyObject> = msg_send![info, copy];
        let _: () = msg_send![&*info, setOrientation: landscape as isize];
        let _: () = msg_send![&*info, setLeftMargin: 0.0f64];
        let _: () = msg_send![&*info, setRightMargin: 0.0f64];
        let _: () = msg_send![&*info, setTopMargin: 0.0f64];
        let _: () = msg_send![&*info, setBottomMargin: 0.0f64];
        let _: () = msg_send![&*info, setHorizontallyCentered: false];
        let _: () = msg_send![&*info, setVerticallyCentered: false];
        // (clipped to the sheet, never made smaller nor spread over pages)
        let _: () = msg_send![&*info, setHorizontalPagination: 2isize];
        let _: () = msg_send![&*info, setVerticalPagination: 2isize];
        let _: () = msg_send![&*info, setScalingFactor: 1.0f64];
        let dict: Retained<AnyObject> = msg_send![&*info, dictionary];
        let n: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithInt: copies.clamp(1, ui::COPIES_MAX) as i32];
        let _: () = msg_send![&*dict, setObject: &*n, forKey: NSPrintCopies];
        if let Some(to) = to {
            let url: Retained<AnyObject> = msg_send![class!(NSURL), fileURLWithPath: &*NSString::from_str(&to.to_string_lossy())];
            let _: () = msg_send![&*info, setJobDisposition: NSPrintSaveJob];
            let _: () = msg_send![&*dict, setObject: &*url, forKey: NSPrintJobSavingURL];
        }
        // A view the size of the part of the sheet the printer prints on (macOS puts the
        // view's corner at that part's corner), the picture where the window shows it.
        let (pw, ph) = (paper.printable.2 as f64 / DOTS, paper.printable.3 as f64 / DOTS);
        let page: objc2::rc::Allocated<AnyObject> = msg_send![class!(NSView), alloc];
        let page: Retained<AnyObject> = msg_send![page, initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(pw, ph))];
        let (x, top) = (dst.0 as f64 / DOTS, dst.1 as f64 / DOTS);
        let (w, h) = (dst.2 as f64 / DOTS, dst.3 as f64 / DOTS);
        let frame = NSRect::new(NSPoint::new(x, ph - top - h), NSSize::new(w, h));
        let data: Retained<AnyObject> = msg_send![class!(NSData), dataWithBytes: png.as_ptr() as *const std::ffi::c_void, length: png.len()];
        let image: objc2::rc::Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
        let image: Option<Retained<AnyObject>> = msg_send![image, initWithData: &*data];
        let Some(image) = image else { return false };
        let iv: objc2::rc::Allocated<AnyObject> = msg_send![class!(NSImageView), alloc];
        let iv: Retained<AnyObject> = msg_send![iv, initWithFrame: frame];
        // (stretched to the frame, which already has the picture's shape)
        let _: () = msg_send![&*iv, setImageScaling: 1isize];
        let _: () = msg_send![&*iv, setImage: &*image];
        let _: () = msg_send![&*page, addSubview: &*iv];
        let op: Retained<AnyObject> = msg_send![class!(NSPrintOperation), printOperationWithView: &*page, printInfo: &*info];
        let _: () = msg_send![&*op, setShowsPrintPanel: false];
        let _: () = msg_send![&*op, setShowsProgressPanel: false];
        let _: () = msg_send![&*op, setJobTitle: &*NSString::from_str("Skyshot screenshot")];
        msg_send![&*op, runOperation]
    }
}

impl Print {
    fn render(&mut self) {
        let (lw, lh) = (self.surface.w, self.surface.h);
        let pic = self.pic.as_ref().map(|(c, g)| if self.view.in_color() { c } else { g });
        ui::draw(&mut self.surface.buf, lw, lh, self.s, &self.view, self.bd.as_ref(), pic);
        self.surface.invalidate(None);
        // (while it arrives it fades in and rises a little: this alone moves it in, as on
        // Windows; the window is shown plainly)
        let t = self.view.arrived();
        self.surface.set_alpha((t * 255.0).round() as u8);
        let m = M as f64;
        let rise = ((1.0 - t) * crate::ui::anim::RISE) as f64;
        self.surface.resize(self.x - m, self.y - m + rise, W as f64 + 2.0 * m, H as f64 + 2.0 * m);
        // (frames for as long as something glides, and none after)
        if self.view.animating() && !self.ticking {
            super::start_timer(super::Timer::Print, 1.0 / 60.0);
            self.ticking = true;
        } else if !self.view.animating() && self.ticking {
            super::stop_timer(super::Timer::Print);
            self.ticking = false;
        }
    }

    fn units(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.s - M, y as f32 / self.s - M)
    }

    /// Asks the chosen printer what it prints on (the settings of its page setup, when they
    /// were just changed there).
    fn ask(&mut self, info: Option<Retained<AnyObject>>) {
        let Some(name) = self.view.printer().map(|s| s.to_string()) else { return };
        let info = info.or_else(|| info_for(&name));
        match info.as_ref().and_then(|i| papers(i)) {
            Some((p, form)) => {
                // (macOS does not say whether a printer prints colour: black and white is
                // made here, in the picture)
                self.view.set_paper(p, &form, true);
                self.info = info;
            }
            None => {
                super::log(&format!("print: {name} said nothing of its paper"));
                self.info = None;
            }
        }
    }
}

pub fn is_open() -> bool {
    PRINT.with(|t| t.try_borrow().map(|g| g.is_some()).unwrap_or(true))
}

pub fn close() {
    if let Some(p) = PRINT.with(|t| t.try_borrow_mut().ok().and_then(|mut g| g.take())) {
        super::stop_timer(super::Timer::Print);
        // (its short way out: fade.rs)
        super::fade::fade_out(p.surface);
    }
}

/// Opens the window for a picture. False when no window could be made.
pub fn open(img: Image) -> bool {
    close();
    super::pick::close();
    let (mx, my) = capture::mouse();
    let Some(screen) = capture::screen_at(mx, my) else { return false };
    let s = screen.scale as f32;
    let mut view = View::new((img.w, img.h));
    view.animate = !crate::ui::anim::reduced();
    let (w, h) = (W as f64, H as f64);
    let (vx, vy, vw, vh) = screen.visible;
    let (x, y) = (vx + (vw - w) / 2.0, (vy + (vh - h) / 2.0).max(vy));
    let bd = capture::allowed()
        .then(|| capture::capture_points(x, y, w, h))
        .flatten()
        .and_then(|(bw, bh, px)| crate::glass::backdrop(&px, bw as usize, bh as usize, 0, 0, (w as f32 * s) as i32, (h as f32 * s) as i32));
    let m = M as f64;
    let Some(surface) = Surface::new(Kind::Print, x - m, y - m, w + 2.0 * m, h + 2.0 * m, screen.scale, LEVEL_FLOAT, true, false) else { return false };
    let pic = ui::preview(&img, s).map(|c| {
        let g = ui::gray(&c);
        (c, g)
    });
    let mut p = Print { surface, bd, s, x, y, view, img, pic, info: None, moving: None, ticking: false };
    p.render();
    PRINT.with(|c| *c.borrow_mut() = Some(p));
    PRINT.with(|c| {
        if let Some(p) = c.borrow().as_ref() {
            p.surface.show(true);
        }
    });
    // The printers are asked once the window shows (a printer on the network can take a
    // moment to answer).
    super::later(0.05, || {
        let list = printers();
        PRINT.with(|c| {
            if let Some(p) = c.borrow_mut().as_mut() {
                super::log(&format!("print: {} printers", list.len()));
                p.view.set_printers(list);
                p.ask(None);
                p.render();
            }
        });
    });
    true
}

/// What a click or a key asks of the system; done after the window's state is let go.
fn perform(act: Act) {
    match act {
        Act::Close => close(),
        Act::PickPrinter => {
            let Some((names, chosen)) = PRINT.with(|c| c.borrow().as_ref().and_then(|p| p.view.printers.clone().map(|l| (l, p.view.chosen)))) else { return };
            let marks: Vec<bool> = (0..names.len()).map(|i| i == chosen).collect();
            super::pick::open("Printer", &names, &marks, move |i| {
                PRINT.with(|c| {
                    let mut g = c.borrow_mut();
                    let Some(p) = g.as_mut() else { return };
                    if i != p.view.chosen {
                        p.view.choose(i);
                        p.ask(None);
                        p.render();
                    }
                    p.surface.show(true);
                });
            });
        }
        Act::Settings => {
            // macOS's page setup for this printer (its paper and its size); it waits until it
            // is closed.
            let Some(info) = PRINT.with(|c| c.borrow().as_ref().and_then(|p| p.info.clone())) else { return };
            let ok: isize = unsafe {
                let layout: Retained<AnyObject> = msg_send![class!(NSPageLayout), pageLayout];
                msg_send![&*layout, runModalWithPrintInfo: &*info]
            };
            PRINT.with(|c| {
                if let Some(p) = c.borrow_mut().as_mut() {
                    if ok == 1 {
                        p.ask(Some(info));
                    }
                    p.render();
                    p.surface.show(true);
                }
            });
        }
        Act::Print => {
            let job = PRINT.with(|c| {
                let mut g = c.borrow_mut();
                let p = g.as_mut()?;
                let (info, pl) = (p.info.clone()?, p.view.placed()?);
                p.view.state = State::Printing;
                p.view.hover = None;
                p.render();
                // (the part of the picture that is printed, cut out here)
                let (sx, sy, sw, sh) = (pl.src.0 as usize, pl.src.1 as usize, pl.src.2 as usize, pl.src.3 as usize);
                let w = p.img.w as usize;
                let mut px = Vec::with_capacity(sw * sh * 4);
                for y in sy..sy + sh {
                    px.extend_from_slice(&p.img.px[(y * w + sx) * 4..(y * w + sx + sw) * 4]);
                }
                let part = Image { w: sw as u32, h: sh as u32, px };
                let part = if p.view.in_color() { part } else { grayed(&part) };
                Some((info, p.view.is_landscape(), p.view.copies, part, p.view.paper(), pl.dst, p.view.printer().unwrap_or_default().to_string()))
            });
            let Some((info, landscape, copies, part, paper, dst, name)) = job else { return };
            // (a moment for the window to say so, then the job; macOS spools it at once)
            super::later(0.05, move || {
                let to = super::test_env("SKYSHOT_PRINT_TO").map(PathBuf::from);
                // (a test never sends anything to a real printer: only into its PDF file)
                if super::test_mode() && to.is_none() {
                    super::log("print: a test without SKYSHOT_PRINT_TO prints nothing");
                    close();
                    return;
                }
                let ok = print_with(&info, landscape, copies, &part, &paper, dst, to.as_deref());
                super::log(&format!("print: sent to {name}: {ok}"));
                if ok {
                    close();
                    crate::notify("Sent to the printer", &name);
                } else {
                    PRINT.with(|c| {
                        if let Some(p) = c.borrow_mut().as_mut() {
                            p.view.state = State::Failed;
                            p.render();
                        }
                    });
                }
            });
        }
    }
}

/// The frames while something glides.
pub fn tick() {
    PRINT.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(p) = g.as_mut() {
                p.render();
            }
        }
    });
}

pub fn event(ev: Ev) {
    let act = PRINT.with(|c| {
        let Ok(mut g) = c.try_borrow_mut() else { return None };
        let p = g.as_mut()?;
        match ev {
            Ev::Draw(dirty) => {
                p.surface.blit(dirty);
                None
            }
            Ev::MouseDown(x, y) => {
                let (ux, uy) = p.units(x, y);
                if p.view.on_title(ux, uy) {
                    let (mx, my) = capture::mouse();
                    p.moving = Some((mx, my, p.x, p.y));
                } else if let Some(i) = p.view.item_at(ux, uy).filter(|i| p.view.enabled(*i)) {
                    // (held down: its tile is firmer at once, until it is let go)
                    p.view.lit.press(Some(i));
                    p.render();
                }
                None
            }
            Ev::MouseMove(x, y) => {
                if let Some((mx0, my0, x0, y0)) = p.moving {
                    let (mx, my) = capture::mouse();
                    (p.x, p.y) = (x0 + mx - mx0, y0 + my - my0);
                    let m = M as f64;
                    p.surface.resize(p.x - m, p.y - m, W as f64 + 2.0 * m, H as f64 + 2.0 * m);
                    return None;
                }
                let (ux, uy) = p.units(x, y);
                let h = p.view.item_at(ux, uy);
                if h != p.view.hover {
                    p.view.hover = h;
                    p.render();
                }
                None
            }
            Ev::Exited => {
                // (a press the pointer took away is given up)
                let held = p.view.lit.down_any();
                p.view.lit.release();
                if p.view.hover.take().is_some() || held {
                    p.render();
                }
                None
            }
            Ev::MouseUp(x, y) => {
                if p.moving.take().is_some() {
                    return None;
                }
                let (ux, uy) = p.units(x, y);
                p.view.lit.release();
                let Some(item) = p.view.item_at(ux, uy) else {
                    p.render();
                    return None;
                };
                let act = p.view.click(item);
                p.render();
                act
            }
            Ev::Key(k) => {
                let item = match (k.code, k.plain.as_str()) {
                    // Escape
                    (53, _) => Item::Cancel,
                    // Return, Enter
                    (36 | 76, _) => Item::Print,
                    // Up, +
                    (126, _) | (_, "+" | "=") => Item::More,
                    // Down, -
                    (125, _) | (_, "-") => Item::Fewer,
                    _ => return None,
                };
                let act = p.view.click(item);
                p.render();
                act
            }
            Ev::ResignKey => {
                p.moving = None;
                None
            }
            _ => None,
        }
    });
    if let Some(a) = act {
        perform(a);
    }
}

/// For the tests: the window's state (printers, the chosen one, the paper's name, what the
/// foot says, the state).
pub fn test_state() -> Option<(Option<Vec<String>>, Option<String>, String, String, State)> {
    PRINT.with(|c| c.borrow().as_ref().map(|p| (p.view.printers.clone(), p.view.printer().map(|s| s.to_string()), p.view.form.clone(), p.view.says(), p.view.state.clone())))
}

/// For the tests: a part of the window clicked, as the mouse would.
pub fn test_click(item: Item) {
    let act = PRINT.with(|c| {
        let mut g = c.borrow_mut();
        let p = g.as_mut()?;
        let act = p.view.click(item);
        p.render();
        act
    });
    if let Some(a) = act {
        perform(a);
    }
}

/// For the tests: the printer of that name chosen (as the list would), when there is one.
pub fn test_choose(name: &str) -> bool {
    PRINT.with(|c| {
        let mut g = c.borrow_mut();
        let Some(p) = g.as_mut() else { return false };
        let Some(i) = p.view.printers.as_ref().and_then(|l| l.iter().position(|n| n == name)) else { return false };
        p.view.choose(i);
        p.ask(None);
        p.render();
        true
    })
}

/// For the tests: the window as drawn, as a PNG at `path`.
pub fn test_save(path: &std::path::Path) {
    PRINT.with(|c| {
        if let Some(p) = c.borrow().as_ref() {
            let mut px = p.surface.buf.clone();
            for q in px.chunks_exact_mut(4) {
                let a = q[3] as u32;
                for ch in &mut q[..3] {
                    *ch = (*ch as u32 + (255 - a)).min(255) as u8;
                }
                q[3] = 255;
            }
            let img = Image { w: p.surface.w as u32, h: p.surface.h as u32, px };
            let _ = std::fs::write(path, crate::output::encode_png(&img).unwrap_or_default());
        }
    });
}
