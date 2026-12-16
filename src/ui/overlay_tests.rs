//! Tests of the capture overlay, driven as the mouse and the keyboard drive it: selecting,
//! every tool and every variant, moving and reshaping marks, the toolbar and its row at
//! every edge of the screen and every scaling, the menu, the keys, and that the picture
//! copied is the picture shown.

use super::*;
use crate::config;
use crate::output;

const SW: i32 = 1600;
const SH: i32 = 1000;
const SCREEN: R = R { l: 0, t: 0, r: SW, b: SH };
/// The selection most tests work in: room for the toolbar under it and for the label above.
const SEL: R = R { l: 200, t: 150, r: 1200, b: 650 };

/// A screen with something different in every pixel.
fn shot() -> Shot {
    Shot { x: 0, y: 0, w: SW, h: SH, px: (0..SW * SH).flat_map(|i| [(i % 251) as u8, (i / SW % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() }
}

fn overlay_at(scale: f32) -> Overlay {
    Overlay::new(shot(), scale, false, None, Vec::new(), vec![SCREEN], COLORS[0], 5.0)
}

fn select(o: &mut Overlay, s: R) {
    o.lbutton_down(s.l, s.t);
    o.mouse_move((s.l + s.r) / 2, (s.t + s.b) / 2);
    o.mouse_move(s.r, s.b);
    o.lbutton_up(s.r, s.b);
}

/// An overlay with `SEL` selected.
fn ov() -> Overlay {
    let mut o = overlay_at(1.0);
    select(&mut o, SEL);
    o
}

fn click(o: &mut Overlay, x: i32, y: i32) -> Action {
    o.mouse_move(x, y);
    o.lbutton_down(x, y);
    o.lbutton_up(x, y)
}

fn drag(o: &mut Overlay, a: (i32, i32), b: (i32, i32)) -> Action {
    o.mouse_move(a.0, a.1);
    o.lbutton_down(a.0, a.1);
    o.mouse_move((a.0 + b.0) / 2, (a.1 + b.1) / 2);
    o.mouse_move(b.0, b.1);
    o.lbutton_up(b.0, b.1)
}

/// The middle of a button, on the toolbar or on its row.
fn spot(o: &Overlay, b: Btn) -> (i32, i32) {
    let r = o
        .row_layout()
        .and_then(|row| row.items.iter().find(|(x, _)| *x == b).map(|(_, r)| *r))
        .or_else(|| o.layout().and_then(|bar| bar.items.iter().find(|(x, _)| *x == b).map(|(_, r)| *r)))
        .expect("the button is neither on the toolbar nor on its row");
    ((r.l + r.r) / 2, (r.t + r.b) / 2)
}

fn press(o: &mut Overlay, b: Btn) -> Action {
    let (x, y) = spot(o, b);
    click(o, x, y)
}

/// Takes a tool and one of its variants, as a user does: the tool's button, then the variant
/// in its row.
fn take(o: &mut Overlay, tool: Tool, var: u8) {
    if o.tool != tool {
        press(o, Btn::Tool(tool));
        // (with frames the row slides out first: nobody clicks in it before it is there)
        if o.animate {
            std::thread::sleep(std::time::Duration::from_millis(280));
            o.tick();
        }
    }
    if tool.count() > 1 {
        press(o, Btn::Var(var));
    }
}

fn type_text(o: &mut Overlay, text: &str) {
    for c in text.chars() {
        o.type_char(c as u32);
    }
}

/// Draws with the tool in use from `a` to `b` (a step is placed at `a`, text typed there).
fn draw_at(o: &mut Overlay, a: (i32, i32), b: (i32, i32)) {
    match o.tool {
        Tool::Step => {
            click(o, a.0, a.1);
        }
        Tool::Text => {
            click(o, a.0, a.1);
            type_text(o, "Hi");
            o.key_down(Key::Enter, false, false);
        }
        _ => {
            drag(o, a, b);
        }
    }
}

fn make(o: &mut Overlay, tool: Tool, var: u8) {
    take(o, tool, var);
    draw_at(o, (450, 300), (700, 450));
}

fn ctrl(o: &mut Overlay, c: u8) -> Action {
    o.key_down(Key::Letter(c), true, false)
}

/// A point of mark `i` that a drag takes hold of (not one of its handles).
fn grip(o: &Overlay, i: usize) -> (i32, i32) {
    let (l, t, r, b) = o.marks[i].bbox();
    for y in ((t as i32 - 2)..=(b as i32 + 2)).step_by(2) {
        for x in ((l as i32 - 2)..=(r as i32 + 2)).step_by(2) {
            if o.mark_at(x, y) == Some(i) && o.handle_at(x, y).is_none() {
                return (x, y);
            }
        }
    }
    panic!("there is nowhere to take hold of the mark");
}

fn inside(r: R, of: R) -> bool {
    r.l >= of.l && r.t >= of.t && r.r <= of.r && r.b <= of.b
}

fn apart(a: R, b: R) -> bool {
    a.r <= b.l || b.r <= a.l || a.b <= b.t || b.b <= a.t
}

fn frame(o: &Overlay) -> Vec<u8> {
    let mut f = vec![0u8; (SW * SH * 4) as usize];
    o.compose(&mut f, SCREEN);
    f
}

fn boxes_close(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.6 && (a.1 - b.1).abs() < 0.6 && (a.2 - b.2).abs() < 0.6 && (a.3 - b.3).abs() < 0.6
}

// ---------------------------------------------------------------- every tool, every variant

macro_rules! tool_tests {
    ($($name:ident: $tool:expr, $var:expr => $is:pat,)*) => {
        $(mod $name {
            use super::*;

            fn made() -> Overlay {
                let mut o = ov();
                make(&mut o, $tool, $var);
                o
            }

            #[test]
            fn it_makes_its_mark() {
                let o = made();
                assert_eq!(o.marks.len(), 1);
                assert!(matches!(&o.marks[0], $is));
            }

            #[test]
            fn its_row_is_open_while_it_is_in_use() {
                let o = made();
                assert_eq!(o.tool, $tool);
                let row = o.row_layout().expect("a row beside the toolbar");
                let vars = row.items.iter().filter(|(b, _)| matches!(b, Btn::Var(_))).count();
                assert_eq!(vars, if $tool.count() > 1 { $tool.count() as usize } else { 0 });
                assert_eq!(row.items.iter().any(|(b, _)| matches!(b, Btn::Color(_))), $tool.style() & 1 != 0);
                assert_eq!(row.items.iter().any(|(b, _)| *b == Btn::Slider), $tool.style() & 2 != 0);
            }

            #[test]
            fn it_is_remembered() {
                let o = made();
                assert_eq!(o.vars[$tool.idx()], $var);
                if $tool.count() > 1 {
                    assert_eq!(config::get().vars[$tool.idx()], $var);
                }
            }

            #[test]
            fn ctrl_z_takes_it_away() {
                let mut o = made();
                ctrl(&mut o, b'Z');
                assert!(o.marks.is_empty() && o.selected.is_none());
            }

            #[test]
            fn the_undo_button_takes_it_away() {
                let mut o = made();
                press(&mut o, Btn::Undo);
                assert!(o.marks.is_empty() && o.selected.is_none());
            }

            #[test]
            fn delete_takes_it_away_when_it_is_selected() {
                let mut o = made();
                o.selected = Some(0);
                o.key_down(Key::Delete, false, false);
                assert!(o.marks.is_empty() && o.selected.is_none());
            }

            #[test]
            fn it_lies_inside_the_selection() {
                let o = made();
                let (l, t, r, b) = o.marks[0].bbox();
                assert!(l >= SEL.l as f32 - 1.0 && t >= SEL.t as f32 - 1.0 && r <= SEL.r as f32 + 1.0 && b <= SEL.b as f32 + 1.0, "{l} {t} {r} {b}");
            }

            #[test]
            fn it_is_in_the_copied_picture() {
                let o = made();
                let with = output::crop(&o.shot, SEL.l, SEL.t, SEL.r, SEL.b, &o.marks).unwrap();
                let without = output::crop(&o.shot, SEL.l, SEL.t, SEL.r, SEL.b, &[]).unwrap();
                assert!(with.px != without.px);
            }

            #[test]
            fn the_copied_picture_is_what_the_overlay_shows() {
                let mut o = made();
                // (nothing but the picture: no handles, no tooltip)
                o.selected = None;
                o.mouse = (-1, -1);
                let shown = frame(&o);
                let copied = output::crop(&o.shot, SEL.l, SEL.t, SEL.r, SEL.b, &o.marks).unwrap();
                let (w, h) = (SEL.w(), SEL.h());
                let mut off = 0;
                let mut bad = (i32::MAX, i32::MAX, 0, 0);
                // (but for a band along the edge, where the frame's line and handles lie and
                // the soft shadows of the toolbar and of the size label fall)
                for y in 45..h - 45 {
                    for x in 45..w - 45 {
                        let a = (((SEL.t + y) * SW + SEL.l + x) * 4) as usize;
                        let c = ((y * w + x) * 4) as usize;
                        // (the very same pixels: both are drawn at the screen's coordinates)
                        if (0..3).any(|k| shown[a + k] != copied.px[c + k]) {
                            off += 1;
                            bad = (bad.0.min(x), bad.1.min(y), bad.2.max(x), bad.3.max(y));
                        }
                    }
                }
                assert!(off == 0, "{off} pixels of the copied picture differ from what the overlay shows, within {:?} of the selection; the mark is at {:?}", bad, o.marks[0].bbox());
                let _ = (w, h);
            }

            #[test]
            fn a_drag_moves_it() {
                let mut o = made();
                let before = o.marks[0].bbox();
                let g = grip(&o, 0);
                drag(&mut o, g, (g.0 + 40, g.1 + 30));
                assert_eq!(o.marks.len(), 1);
                assert!(boxes_close(o.marks[0].bbox(), (before.0 + 40.0, before.1 + 30.0, before.2 + 40.0, before.3 + 30.0)), "{:?} then {:?}", before, o.marks[0].bbox());
                assert_eq!(o.selected, Some(0));
            }

            #[test]
            fn a_drag_cannot_take_it_out_of_the_selection() {
                let mut o = made();
                let g = grip(&o, 0);
                drag(&mut o, g, (g.0 + 3000, g.1 + 3000));
                let (_, _, r, b) = o.marks[0].bbox();
                assert!(r <= SEL.r as f32 + 1.0 && b <= SEL.b as f32 + 1.0);
            }

            #[test]
            fn the_arrow_keys_nudge_it_when_it_is_selected() {
                let mut o = made();
                o.selected = Some(0);
                let before = o.marks[0].bbox();
                o.key_down(Key::Right, false, false);
                o.key_down(Key::Down, false, true);
                assert!(boxes_close(o.marks[0].bbox(), (before.0 + 1.0, before.1 + 10.0, before.2 + 1.0, before.3 + 10.0)));
                assert_eq!(o.sel, Some(SEL));
            }

            #[test]
            fn drawing_again_makes_a_second_one() {
                let mut o = made();
                draw_at(&mut o, (240, 520), (400, 620));
                assert_eq!(o.marks.len(), 2);
                assert!(matches!(&o.marks[1], $is) || matches!(&o.marks[1], Mark::Step { n: 2, .. }));
            }

            #[test]
            fn it_travels_with_the_frame() {
                let mut o = made();
                let before = o.marks[0].bbox();
                o.nudge(15, 10);
                assert!(boxes_close(o.marks[0].bbox(), (before.0 + 15.0, before.1 + 10.0, before.2 + 15.0, before.3 + 10.0)));
                assert_eq!(o.sel, Some(R { l: SEL.l + 15, t: SEL.t + 10, r: SEL.r + 15, b: SEL.b + 10 }));
            }

            #[test]
            fn clearing_the_selection_takes_it_away() {
                let mut o = made();
                o.menu_pick(Mi::Clear);
                assert!(o.marks.is_empty() && o.sel.is_none() && o.selected.is_none());
            }

            #[test]
            fn the_overlay_draws_with_it_selected_and_with_the_menu_open() {
                let mut o = made();
                o.selected = Some(0);
                frame(&o);
                o.rbutton_up(600, 400);
                o.mouse_move(640, 460);
                frame(&o);
            }

            #[test]
            fn nothing_moves_when_the_window_gives_no_frames() {
                let o = made();
                assert!(!o.animating());
            }

            #[test]
            fn it_settles_and_then_stands_still() {
                let mut o = ov();
                o.animate = true;
                make(&mut o, $tool, $var);
                frame(&o);
                std::thread::sleep(std::time::Duration::from_millis(520));
                o.tick();
                assert!(!o.animating());
                assert!(o.born.is_none());
            }
        })*
    };
}

tool_tests! {
    the_arrow: Tool::Arrow, 0 => Mark::Arrow(Arrow { heads: 1, .. }),
    the_double_arrow: Tool::Arrow, 1 => Mark::Arrow(Arrow { heads: 2, .. }),
    the_line: Tool::Arrow, 2 => Mark::Arrow(Arrow { heads: 0, .. }),
    the_rectangle: Tool::Shape, 0 => Mark::Rect { .. },
    the_ellipse: Tool::Shape, 1 => Mark::Shape { kind: ShapeKind::Ellipse, .. },
    the_filled_box: Tool::Shape, 2 => Mark::Shape { kind: ShapeKind::Filled, .. },
    the_triangle: Tool::Shape, 3 => Mark::Shape { kind: ShapeKind::Triangle, .. },
    the_star: Tool::Shape, 4 => Mark::Shape { kind: ShapeKind::Star, .. },
    the_check_mark: Tool::Shape, 5 => Mark::Shape { kind: ShapeKind::Check, .. },
    the_pen: Tool::Pen, 0 => Mark::Pen { marker: false, .. },
    the_highlighter: Tool::Pen, 1 => Mark::Pen { marker: true, .. },
    the_text: Tool::Text, 0 => Mark::Text { .. },
    the_callout: Tool::Text, 1 => Mark::Callout { .. },
    the_text_on_a_plate: Tool::Text, 2 => Mark::Label { .. },
    the_step: Tool::Step, 0 => Mark::Step { n: 1, .. },
    the_blur: Tool::Hide, 0 => Mark::Blur { .. },
    the_pixels: Tool::Hide, 1 => Mark::Pixel { .. },
    the_spotlight: Tool::Focus, 0 => Mark::Spot { .. },
    the_magnifier: Tool::Focus, 1 => Mark::Lens { .. },
}

// ---------------------------------------------------------------- every place, every scaling

macro_rules! place_tests {
    ($($name:ident: $sel:expr, $scale:expr;)*) => {
        $(mod $name {
            use super::*;

            fn o() -> Overlay {
                let mut o = overlay_at($scale);
                select(&mut o, $sel);
                o
            }

            #[test]
            fn the_selection_is_made() {
                assert_eq!(o().sel, Some($sel));
            }

            #[test]
            fn the_toolbar_is_on_the_screen() {
                let bar = o().layout().expect("a toolbar");
                assert!(inside(bar.rect, SCREEN), "{} {} {} {}", bar.rect.l, bar.rect.t, bar.rect.r, bar.rect.b);
                assert!(bar.items.iter().all(|(_, r)| inside(*r, bar.rect)));
            }

            #[test]
            fn the_toolbars_buttons_do_not_overlap() {
                let bar = o().layout().unwrap();
                for (i, (_, a)) in bar.items.iter().enumerate() {
                    for (_, b) in &bar.items[i + 1..] {
                        assert!(apart(*a, *b));
                    }
                }
            }

            #[test]
            fn every_tools_row_is_on_the_screen_and_clear_of_the_toolbar() {
                for tool in Tool::ALL {
                    let mut o = o();
                    press(&mut o, Btn::Tool(tool));
                    let bar = o.layout().unwrap();
                    let row = o.row_layout().expect("a row for the tool");
                    assert!(inside(row.rect, SCREEN), "{:?}: {} {} {} {}", tool, row.rect.l, row.rect.t, row.rect.r, row.rect.b);
                    assert!(apart(row.rect, bar.rect), "{:?}: the row lies over the toolbar", tool);
                    assert!(row.items.iter().all(|(_, r)| inside(*r, row.rect)));
                    for (i, (_, a)) in row.items.iter().enumerate() {
                        for (_, b) in &row.items[i + 1..] {
                            assert!(apart(*a, *b));
                        }
                    }
                }
            }

            #[test]
            fn every_button_is_hit_where_it_is_drawn() {
                let mut o = o();
                press(&mut o, Btn::Tool(Tool::Arrow));
                let mut all = o.layout().unwrap().items;
                all.extend(o.row_layout().unwrap().items);
                for (b, r) in all {
                    assert!(o.bar_hit((r.l + r.r) / 2, (r.t + r.b) / 2).0 == Some(b));
                }
            }

            #[test]
            fn the_palette_is_on_the_screen_and_clear_of_the_toolbar() {
                let mut o = o();
                press(&mut o, Btn::Tool(Tool::Arrow));
                press(&mut o, Btn::Palette);
                let (r, swatches) = o.palette_layout().expect("the palette");
                assert!(inside(r, SCREEN), "{} {} {} {}", r.l, r.t, r.r, r.b);
                assert_eq!(swatches.len(), 12);
                assert!(swatches.iter().all(|(_, s)| inside(*s, r)));
                assert!(apart(r, o.layout().unwrap().rect) && apart(r, o.row_layout().unwrap().rect));
                // (and with the ring of hues, which is taller)
                o.palette_custom(true);
                let p = o.palette_parts().expect("the palette");
                let wh = p.wheel.as_ref().expect("the ring of hues");
                assert!(inside(p.rect, SCREEN), "{:?}", p.rect);
                assert!(inside(wh.sat, p.rect) && inside(p.pick, p.rect) && inside(p.custom, p.rect));
                assert!(apart(p.rect, o.layout().unwrap().rect) && apart(p.rect, o.row_layout().unwrap().rect));
            }

            #[test]
            fn the_menu_is_on_the_screen_wherever_it_is_opened() {
                for (x, y) in [(0, 0), (SW - 1, 0), (0, SH - 1), (SW - 1, SH - 1), (SW / 2, SH / 2), (($sel.l + $sel.r) / 2, ($sel.t + $sel.b) / 2)] {
                    let mut o = o();
                    o.rbutton_up(x, y);
                    let (r, items) = o.menu_layout().expect("the menu");
                    assert!(inside(r, SCREEN));
                    // (every item but the edge of a freeform area)
                    assert_eq!(items.len(), MENU.len() - 1);
                    assert!(items.iter().all(|(_, i)| inside(*i, r)));
                }
            }

            #[test]
            fn the_size_label_is_on_the_screen() {
                let o = o();
                let (r, text) = o.label_rect($sel);
                assert!(inside(r, SCREEN), "{} {} {} {}", r.l, r.t, r.r, r.b);
                assert_eq!(text, format!("{} × {}", $sel.w(), $sel.h()));
            }

            #[test]
            fn the_overlay_draws_with_every_tool_in_use() {
                for tool in Tool::ALL {
                    let mut o = o();
                    press(&mut o, Btn::Tool(tool));
                    let (x, y) = spot(&o, Btn::Tool(tool));
                    o.mouse_move(x, y);
                    frame(&o);
                }
            }

            #[test]
            fn a_mark_can_be_drawn_and_is_copied() {
                let mut o = o();
                let s: R = $sel;
                take(&mut o, Tool::Arrow, 0);
                drag(&mut o, (s.l + s.w() / 4, s.t + s.h() / 4), (s.l + s.w() * 3 / 4, s.t + s.h() * 3 / 4));
                assert_eq!(o.marks.len(), 1);
                let img = output::crop(&o.shot, s.l, s.t, s.r, s.b, &o.marks).unwrap();
                assert_eq!((img.w as i32, img.h as i32), (s.w(), s.h()));
            }
        })*
    };
}

macro_rules! places {
    ($($scale_name:ident: $scale:expr;)*) => {
        $(mod $scale_name {
            use super::*;
            place_tests! {
                at_the_top_left: R { l: 0, t: 0, r: 500, b: 300 }, $scale;
                at_the_top: R { l: 550, t: 0, r: 1050, b: 300 }, $scale;
                at_the_top_right: R { l: 1100, t: 0, r: 1600, b: 300 }, $scale;
                at_the_left: R { l: 0, t: 350, r: 500, b: 650 }, $scale;
                in_the_middle: R { l: 550, t: 350, r: 1050, b: 650 }, $scale;
                at_the_right: R { l: 1100, t: 350, r: 1600, b: 650 }, $scale;
                at_the_bottom_left: R { l: 0, t: 700, r: 500, b: 1000 }, $scale;
                at_the_bottom: R { l: 550, t: 700, r: 1050, b: 1000 }, $scale;
                at_the_bottom_right: R { l: 1100, t: 700, r: 1600, b: 1000 }, $scale;
                the_whole_screen: R { l: 0, t: 0, r: 1600, b: 1000 }, $scale;
                a_small_one: R { l: 770, t: 470, r: 850, b: 530 }, $scale;
                a_wide_one: R { l: 100, t: 450, r: 1500, b: 530 }, $scale;
                a_tall_one: R { l: 760, t: 50, r: 850, b: 950 }, $scale;
                a_narrow_one_at_the_right_edge: R { l: 1540, t: 400, r: 1600, b: 600 }, $scale;
            }
        })*
    };
}

places! {
    at_100_percent: 1.0;
    at_125_percent: 1.25;
    at_150_percent: 1.5;
    at_200_percent: 2.0;
}

// ---------------------------------------------------------------- a standing toolbar

fn standing(side: Side) -> Overlay {
    let mut o = overlay_at(1.0);
    o.bar_side = Some(side);
    select(&mut o, R { l: 500, t: 100, r: 1100, b: 900 });
    o
}

#[test]
fn put_at_the_right_or_the_left_the_toolbar_stands_upright() {
    for side in [Side::Right, Side::Left] {
        let bar = standing(side).layout().unwrap();
        assert!(bar.vertical && bar.rect.h() > bar.rect.w());
        assert!(inside(bar.rect, SCREEN));
    }
}

#[test]
fn beside_a_standing_toolbar_the_row_is_a_column_centred_on_it() {
    for side in [Side::Right, Side::Left] {
        for tool in Tool::ALL {
            let mut o = standing(side);
            press(&mut o, Btn::Tool(tool));
            let (bar, row) = (o.layout().unwrap(), o.row_layout().unwrap());
            assert!(row.vertical && row.rect.h() >= row.rect.w());
            assert!(inside(row.rect, SCREEN) && apart(row.rect, bar.rect));
            assert!(((row.rect.t + row.rect.b) / 2 - (bar.rect.t + bar.rect.b) / 2).abs() <= 1, "{:?}: the row is not centred on the toolbar", tool);
        }
    }
}

#[test]
fn beside_a_standing_toolbar_the_row_is_on_the_side_away_from_the_selection() {
    let mut o = standing(Side::Right);
    press(&mut o, Btn::Tool(Tool::Arrow));
    assert!(o.row_layout().unwrap().rect.l >= o.layout().unwrap().rect.r);
    let mut o = standing(Side::Left);
    press(&mut o, Btn::Tool(Tool::Arrow));
    assert!(o.row_layout().unwrap().rect.r <= o.layout().unwrap().rect.l);
}

#[test]
fn under_a_lying_toolbar_the_row_is_centred_on_it() {
    let mut o = ov();
    for tool in Tool::ALL {
        if o.tool != tool {
            press(&mut o, Btn::Tool(tool));
        }
        let (bar, row) = (o.layout().unwrap(), o.row_layout().unwrap());
        assert!(!row.vertical && row.rect.t >= bar.rect.b);
        assert!(((row.rect.l + row.rect.r) / 2 - (bar.rect.l + bar.rect.r) / 2).abs() <= 1);
    }
}

#[test]
fn above_the_selection_the_row_is_above_the_toolbar() {
    let mut o = overlay_at(1.0);
    o.bar_side = Some(Side::Above);
    select(&mut o, R { l: 300, t: 400, r: 1300, b: 800 });
    press(&mut o, Btn::Tool(Tool::Shape));
    let (bar, row) = (o.layout().unwrap(), o.row_layout().unwrap());
    assert!(bar.rect.b <= 400 && row.rect.b <= bar.rect.t);
}

#[test]
fn the_palette_opens_beside_a_standing_toolbar_too() {
    for side in [Side::Right, Side::Left] {
        let mut o = standing(side);
        press(&mut o, Btn::Tool(Tool::Pen));
        press(&mut o, Btn::Palette);
        let (r, _) = o.palette_layout().unwrap();
        assert!(inside(r, SCREEN) && apart(r, o.layout().unwrap().rect) && apart(r, o.row_layout().unwrap().rect));
    }
}

#[test]
fn the_slider_works_on_a_standing_row() {
    let mut o = standing(Side::Right);
    press(&mut o, Btn::Tool(Tool::Arrow));
    let r = o.row_layout().unwrap().items.into_iter().find(|(b, _)| *b == Btn::Slider).unwrap().1;
    assert!(r.h() > r.w());
    drag(&mut o, ((r.l + r.r) / 2, r.t + 12), ((r.l + r.r) / 2, r.b - 2));
    assert_eq!(o.width, SIZE_MAX);
}

// ---------------------------------------------------------------- selecting

#[test]
fn a_drag_selects_an_area() {
    assert_eq!(ov().sel, Some(SEL));
}

#[test]
fn a_drag_the_other_way_selects_the_same_area() {
    let mut o = overlay_at(1.0);
    drag(&mut o, (SEL.r, SEL.b), (SEL.l, SEL.t));
    assert_eq!(o.sel, Some(SEL));
}

#[test]
fn a_plain_click_on_nothing_selects_nothing() {
    let mut o = overlay_at(1.0);
    click(&mut o, 500, 500);
    assert!(o.sel.is_none() && o.layout().is_none());
}

#[test]
fn a_plain_click_on_a_window_selects_that_window() {
    let win = R { l: 300, t: 200, r: 900, b: 700 };
    let mut o = Overlay::new(shot(), 1.0, false, None, vec![win], vec![SCREEN], COLORS[0], 5.0);
    assert_eq!(o.hover_win(), None);
    o.mouse_move(500, 400);
    assert_eq!(o.hover_win(), Some(win));
    click(&mut o, 500, 400);
    assert_eq!(o.sel, Some(win));
}

#[test]
fn the_window_in_front_is_the_one_taken() {
    let (front, back) = (R { l: 300, t: 200, r: 900, b: 700 }, R { l: 100, t: 100, r: 1500, b: 900 });
    let mut o = Overlay::new(shot(), 1.0, false, None, vec![front, back], vec![SCREEN], COLORS[0], 5.0);
    click(&mut o, 500, 400);
    assert_eq!(o.sel, Some(front));
    let mut o = Overlay::new(shot(), 1.0, false, None, vec![front, back], vec![SCREEN], COLORS[0], 5.0);
    click(&mut o, 1200, 400);
    assert_eq!(o.sel, Some(back));
}

#[test]
fn a_drag_past_the_edge_of_the_screen_stops_at_the_edge() {
    let mut o = overlay_at(1.0);
    drag(&mut o, (1000, 600), (5000, 5000));
    assert_eq!(o.sel, Some(R { l: 1000, t: 600, r: SW, b: SH }));
    let mut o = overlay_at(1.0);
    drag(&mut o, (1000, 600), (-500, -500));
    assert_eq!(o.sel, Some(R { l: 0, t: 0, r: 1000, b: 600 }));
}

#[test]
fn there_is_no_toolbar_while_the_area_is_being_dragged() {
    let mut o = overlay_at(1.0);
    o.lbutton_down(300, 300);
    o.mouse_move(800, 600);
    assert!(o.layout().is_none());
    o.lbutton_up(800, 600);
    assert!(o.layout().is_some());
}

#[test]
fn ctrl_a_selects_the_whole_screen() {
    let mut o = overlay_at(1.0);
    o.mouse_move(400, 400);
    assert!(ctrl(&mut o, b'A') == Action::None);
    assert_eq!(o.sel, Some(SCREEN));
}

#[test]
fn the_arrow_keys_move_the_frame_by_one_and_with_shift_by_ten() {
    let mut o = ov();
    o.key_down(Key::Left, false, false);
    o.key_down(Key::Up, false, true);
    assert_eq!(o.sel, Some(R { l: SEL.l - 1, t: SEL.t - 10, r: SEL.r - 1, b: SEL.b - 10 }));
}

#[test]
fn the_frame_cannot_be_nudged_off_the_screen() {
    let mut o = overlay_at(1.0);
    select(&mut o, R { l: 0, t: 0, r: 300, b: 200 });
    o.key_down(Key::Left, false, true);
    o.key_down(Key::Up, false, true);
    assert_eq!(o.sel, Some(R { l: 0, t: 0, r: 300, b: 200 }));
}

#[test]
fn a_drag_inside_with_no_tool_moves_the_frame() {
    let mut o = ov();
    drag(&mut o, (600, 400), (650, 430));
    assert_eq!(o.sel, Some(R { l: SEL.l + 50, t: SEL.t + 30, r: SEL.r + 50, b: SEL.b + 30 }));
}

#[test]
fn a_drag_on_the_size_label_moves_the_frame() {
    let mut o = ov();
    let r = o.label_rect(SEL).0;
    drag(&mut o, ((r.l + r.r) / 2, (r.t + r.b) / 2), ((r.l + r.r) / 2 + 20, (r.t + r.b) / 2 + 40));
    assert_eq!(o.sel, Some(R { l: SEL.l + 20, t: SEL.t + 40, r: SEL.r + 20, b: SEL.b + 40 }));
}

#[test]
fn a_drag_on_an_edge_resizes_the_frame() {
    let mut o = ov();
    drag(&mut o, (SEL.r, 400), (SEL.r + 60, 400));
    assert_eq!(o.sel, Some(R { r: SEL.r + 60, ..SEL }));
    drag(&mut o, (700, SEL.t), (700, SEL.t - 40));
    assert_eq!(o.sel, Some(R { t: SEL.t - 40, r: SEL.r + 60, ..SEL }));
}

#[test]
fn a_drag_on_a_corner_resizes_both_ways() {
    let mut o = ov();
    drag(&mut o, (SEL.l, SEL.t), (SEL.l - 30, SEL.t - 20));
    assert_eq!(o.sel, Some(R { l: SEL.l - 30, t: SEL.t - 20, ..SEL }));
}

#[test]
fn a_second_click_on_the_icons_spot_closes_the_overlay() {
    let mut o = overlay_at(1.0);
    o.opened_at = Some((1500, 980));
    assert!(click(&mut o, 1502, 978) == Action::Close);
    let mut o = overlay_at(1.0);
    o.opened_at = Some((1500, 980));
    assert!(click(&mut o, 900, 500) != Action::Close);
}

#[test]
fn opened_to_record_the_recording_starts_when_the_area_is_chosen() {
    let mut o = Overlay::new(shot(), 1.0, true, None, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
    assert!(drag(&mut o, (300, 300), (900, 700)) == Action::Record);
    assert!(o.key_down(Key::Enter, false, false) == Action::Record);
}

#[test]
fn a_jump_list_task_does_its_one_thing_when_the_area_is_chosen() {
    use crate::ui::overlay::{AFTER_GIF, AFTER_PAGE};
    // (set on the overlay itself: AFTER_NEXT is shared by tests that run side by side)
    for (video, after, want) in [(true, AFTER_GIF, Action::Gif), (false, AFTER_PAGE, Action::Scroll)] {
        let mut o = Overlay::new(shot(), 1.0, video, None, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
        o.after = after;
        assert!(drag(&mut o, (300, 300), (900, 700)) == want);
        assert!(o.key_down(Key::Enter, false, false) == want);
    }
    // (an ordinary capture still copies on Enter)
    let mut o = Overlay::new(shot(), 1.0, false, None, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
    assert!(drag(&mut o, (300, 300), (900, 700)) != Action::Scroll);
    assert!(o.key_down(Key::Enter, false, false) == Action::Copy);
}

// ---------------------------------------------------------------- the keys

#[test]
fn every_shortcut_asks_for_its_action() {
    for (c, want) in [(b'C', Action::Copy), (b'S', Action::Save), (b'P', if crate::ui::print::PRINTS { Action::Print } else { Action::SavePdf }), (b'T', Action::Ocr), (b'F', Action::Pin), (b'R', Action::Record), (b'L', Action::Scroll), (b'G', Action::Gif)] {
        assert!(ctrl(&mut ov(), c) == want);
    }
}

#[test]
fn enter_copies_and_esc_closes() {
    assert!(ov().key_down(Key::Enter, false, false) == Action::Copy);
    assert!(ov().key_down(Key::Esc, false, false) == Action::Close);
}

#[test]
fn a_letter_without_ctrl_does_nothing() {
    for c in [b'S', b'P', b'T', b'F', b'R', b'L', b'G', b'Z', b'A'] {
        assert!(ov().key_down(Key::Letter(c), false, false) == Action::None);
    }
}

#[test]
fn recording_and_scrolling_warn_once_when_marks_would_be_lost() {
    for (c, b) in [(b'R', Btn::Record), (b'L', Btn::Scroll), (b'G', Btn::Gif)] {
        let mut o = ov();
        make(&mut o, Tool::Arrow, 0);
        assert!(ctrl(&mut o, c) == Action::None);
        assert!(o.warned == Some(b));
        assert!(ctrl(&mut o, c) != Action::None);
        assert!(o.warned.is_none());
    }
}

#[test]
fn copying_and_saving_never_warn() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    assert!(ctrl(&mut o, b'C') == Action::Copy && ctrl(&mut o, b'S') == Action::Save && o.warned.is_none());
}

#[test]
fn every_button_of_the_toolbar_asks_for_its_action() {
    for (b, want) in [(Btn::Copy, Action::Copy), (Btn::Save, Action::Save), (Btn::Pdf, Action::SavePdf), (Btn::Ocr, Action::Ocr), (Btn::Pin, Action::Pin), (Btn::Record, Action::Record), (Btn::Gif, Action::Gif), (Btn::Scroll, Action::Scroll), (Btn::Close, Action::Close)] {
        assert!(press(&mut ov(), b) == want);
    }
}

#[test]
fn undo_and_delete_with_nothing_to_take_do_nothing() {
    let mut o = ov();
    assert!(ctrl(&mut o, b'Z') == Action::None);
    assert!(o.key_down(Key::Delete, false, false) == Action::None);
    press(&mut o, Btn::Undo);
    assert!(o.marks.is_empty());
}

#[test]
fn the_colour_under_the_pointer_is_copied_with_c_before_anything_is_selected() {
    let mut o = overlay_at(1.0);
    o.mouse_move(123, 45);
    if o.guides() {
        assert!(o.key_down(Key::Letter(b'C'), false, false) == Action::CopyColor);
        assert_eq!(o.picked, format!("#{:06X}", o.color_at(123, 45).unwrap()));
    }
}

#[test]
fn the_colour_of_a_point_off_the_screen_is_none() {
    let o = overlay_at(1.0);
    assert!(o.color_at(-1, 5).is_none() && o.color_at(5, SH).is_none() && o.color_at(SW, 0).is_none());
    assert!(o.color_at(0, 0).is_some() && o.color_at(SW - 1, SH - 1).is_some());
}

// ---------------------------------------------------------------- the toolbar and its row

#[test]
fn the_toolbar_has_seven_tools_undo_the_actions_and_close() {
    let bar = ov().layout().unwrap();
    let tools: Vec<Tool> = bar.items.iter().filter_map(|(b, _)| if let Btn::Tool(t) = b { Some(*t) } else { None }).collect();
    assert_eq!(tools, Tool::ALL.to_vec());
    assert_eq!(bar.items.len(), 7 + 1 + crate::ui::private::FINDS as usize + 8 + DELAYS as usize + BACKDROPS as usize + crate::ui::print::PRINTS as usize + 1);
    assert_eq!(bar.seps.len(), 3);
    assert!(bar.items.last().unwrap().0 == Btn::Close);
}

#[test]
fn no_tool_is_on_at_the_start_and_there_is_no_row() {
    let o = ov();
    assert_eq!(o.tool, Tool::None);
    assert!(o.row_layout().is_none());
}

#[test]
fn a_second_click_on_a_tool_switches_it_off() {
    for tool in Tool::ALL {
        let mut o = ov();
        press(&mut o, Btn::Tool(tool));
        assert_eq!(o.tool, tool);
        press(&mut o, Btn::Tool(tool));
        assert_eq!(o.tool, Tool::None);
        assert!(o.row_layout().is_none());
    }
}

#[test]
fn taking_another_tool_changes_the_row() {
    let mut o = ov();
    press(&mut o, Btn::Tool(Tool::Arrow));
    let a = o.row_layout().unwrap().items.len();
    press(&mut o, Btn::Tool(Tool::Shape));
    assert_eq!(o.tool, Tool::Shape);
    assert_eq!(o.row_layout().unwrap().items.len(), a + 3);
}

#[test]
fn every_tool_has_a_tip_and_an_icon_for_each_variant() {
    let o = ov();
    for tool in Tool::ALL {
        assert!(tool.count() >= 1 && !tool.name().is_empty());
        let mut tips = std::collections::HashSet::new();
        for v in 0..tool.count() {
            assert!(tips.insert(tool.var(v).1), "{:?} has the same tip twice", tool);
        }
        assert!(!o.tip(Btn::Tool(tool)).is_empty());
    }
}

#[test]
fn every_button_has_a_tip() {
    let mut o = ov();
    press(&mut o, Btn::Tool(Tool::Shape));
    let mut all = o.layout().unwrap().items;
    all.extend(o.row_layout().unwrap().items);
    for (b, _) in all {
        assert!(!o.tip(b).is_empty());
    }
}

#[test]
fn the_slider_of_the_hide_tool_is_called_strength() {
    let mut o = ov();
    press(&mut o, Btn::Tool(Tool::Hide));
    assert!(o.tip(Btn::Slider).starts_with("Strength"));
    press(&mut o, Btn::Tool(Tool::Arrow));
    assert!(o.tip(Btn::Slider).starts_with("Size"));
}

#[test]
fn a_click_on_the_row_beside_its_buttons_does_nothing() {
    let mut o = ov();
    press(&mut o, Btn::Tool(Tool::Arrow));
    let r = o.row_layout().unwrap().rect;
    assert!(click(&mut o, r.l + 1, r.t + 1) == Action::None);
    assert_eq!((o.tool, o.sel), (Tool::Arrow, Some(SEL)));
    assert!(o.marks.is_empty());
}

#[test]
fn a_colour_button_sets_the_colour() {
    for i in 0..COLORS.len() {
        let mut o = ov();
        press(&mut o, Btn::Tool(Tool::Arrow));
        press(&mut o, Btn::Color(i));
        assert_eq!(o.color, COLORS[i]);
        drag(&mut o, (450, 300), (700, 450));
        assert!(matches!(o.marks[0], Mark::Arrow(a) if a.color == COLORS[i]));
    }
}

#[test]
fn a_colour_from_the_palette_is_set_and_the_palette_closes() {
    let mut o = ov();
    press(&mut o, Btn::Tool(Tool::Arrow));
    press(&mut o, Btn::Palette);
    let (c, r) = o.palette_layout().unwrap().1[9];
    click(&mut o, (r.l + r.r) / 2, (r.t + r.b) / 2);
    assert_eq!(o.color, c);
    assert_eq!(c, colors::PALETTE[9]);
    assert!(!o.palette && o.palette_layout().is_none());
    // (one of the palette's own twelve is not a custom colour: "Recent" stays as it was)
    assert!(o.recent.is_empty());
    assert_eq!(o.tool, Tool::Arrow);
}

#[test]
fn a_click_beside_the_palette_closes_it() {
    let mut o = ov();
    press(&mut o, Btn::Tool(Tool::Arrow));
    press(&mut o, Btn::Palette);
    click(&mut o, 30, 30);
    assert!(!o.palette);
    assert_eq!(o.sel, Some(SEL), "the click beside the palette threw the selection away");
    press(&mut o, Btn::Palette);
    o.key_down(Key::Esc, false, false);
    assert!(!o.palette && o.sel == Some(SEL));
}

#[test]
fn the_palette_has_twelve_colours_and_the_rows_five_are_among_them() {
    let c = colors::PALETTE;
    assert_eq!(c.iter().collect::<std::collections::HashSet<_>>().len(), 12);
    assert!(c.iter().all(|v| *v <= 0xffffff));
    assert!(COLORS.iter().all(|q| c.contains(q)), "a colour of the row is not the palette's");
    // white, grey and near-black first; then the hues in the order of the rainbow, brown last
    assert_eq!(c[0], 0xffffff);
    let hues: Vec<f32> = c[3..11].iter().map(|v| to_hsl(*v).0).collect();
    assert!(hues.windows(2).all(|w| w[0] < w[1]), "{hues:?}");
}

/// The palette open on the toolbar's row, at a scaling.
fn palette_at(scale: f32) -> Overlay {
    let mut o = overlay_at(scale);
    select(&mut o, SEL);
    press(&mut o, Btn::Tool(Tool::Arrow));
    press(&mut o, Btn::Palette);
    assert!(o.palette, "the palette did not open");
    o
}

fn mid(r: R) -> (i32, i32) {
    ((r.l + r.r) / 2, (r.t + r.b) / 2)
}

/// The colour of the frame's pixel at (x, y).
fn pixel(f: &[u8], x: i32, y: i32) -> u32 {
    let i = ((y * SW + x) * 4) as usize;
    (f[i + 2] as u32) << 16 | (f[i + 1] as u32) << 8 | f[i] as u32
}

/// The colour of the made-up screen's pixel at (x, y) (see `shot`).
fn screen_pixel(x: i32, y: i32) -> u32 {
    let i = y * SW + x;
    (((i * 7) % 239) as u32) << 16 | ((i / SW % 241) as u32) << 8 | (i % 251) as u32
}

#[test]
fn the_palette_is_two_rows_of_six_dots_a_recent_row_and_two_pills_at_every_scaling() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let mut o = palette_at(scale);
        o.recent = vec![0x7a5cff, 0x2f6f4f];
        let p = o.palette_parts().unwrap();
        assert_eq!((p.dots.len(), p.empty.len()), (14, 4), "twelve colours, two recent, four places free");
        assert!(p.wheel.is_none());
        // the twelve: two rows of six, each row level and evenly spaced
        for row in 0..2 {
            let cells: Vec<R> = p.dots[row * 6..row * 6 + 6].iter().map(|d| d.1).collect();
            assert!(cells.iter().all(|c| c.t == cells[0].t && c.b == cells[0].b && c.w() == cells[0].w()));
            assert!(cells.windows(2).all(|w| w[0].r == w[1].l));
        }
        assert_eq!(p.dots[6].1.t, p.dots[0].1.b);
        // the recent row lies under them with its word between, in the same columns
        assert!(p.label.1 >= p.dots[6].1.b && p.dots[12].1.t > p.label.1);
        assert_eq!((p.dots[12].1.l, p.dots[13].1.l, p.empty[0].l), (p.dots[0].1.l, p.dots[1].1.l, p.dots[2].1.l));
        // the pills side by side under everything, all inside the panel, nothing over anything
        assert!(p.pick.t >= p.dots[12].1.b && p.pick.t == p.custom.t && p.pick.r < p.custom.l);
        let mut all: Vec<R> = p.dots.iter().map(|d| d.1).chain(p.empty.iter().copied()).collect();
        all.extend([p.pick, p.custom]);
        assert!(all.iter().all(|r| inside(*r, p.rect)), "scale {scale}");
        for (i, a) in all.iter().enumerate() {
            assert!(all[i + 1..].iter().all(|b| apart(*a, *b)), "scale {scale}");
        }
        // every part is hit over the whole of its box and nowhere else
        for (i, (_, r)) in p.dots.iter().enumerate() {
            for (x, y) in [(r.l, r.t), (r.r - 1, r.b - 1), mid(*r)] {
                assert_eq!(p.hit(x, y), Some(PalHit::Dot(i)));
            }
            // (the glowing tile keeps inside the dot's cell)
            assert!(inside(p.tile(PalHit::Dot(i), scale).unwrap().0, *r));
        }
        assert_eq!(p.hit(p.pick.l, p.pick.t), Some(PalHit::Pick));
        assert_eq!(p.hit(p.custom.r - 1, p.custom.b - 1), Some(PalHit::Custom));
        assert_eq!(p.hit(p.pick.r, p.pick.t), None, "between the pills");
        assert_eq!(p.hit(p.label.0, p.label.1), None, "the word is no button");
        assert_eq!(p.hit(mid(p.empty[0]).0, mid(p.empty[0]).1), None, "a free place is no button");
        assert_eq!(p.hit(p.rect.l - 1, p.rect.t), None);
        // what is drawn is where the mouse finds it: each dot's colour in the middle of its cell
        let f = frame(&o);
        for (c, r) in &p.dots {
            let (x, y) = mid(*r);
            assert_eq!(pixel(&f, x, y), *c, "scale {scale}");
        }
        // a click on the panel between its parts changes nothing and leaves it open
        let before = o.color;
        click(&mut o, p.label.0, p.label.1);
        assert!(o.palette && o.color == before);
    }
}

#[test]
fn the_eyedropper_takes_the_captured_pixel_under_the_pointer_at_a_scaling_of_two() {
    let mut o = palette_at(2.0);
    let p = o.palette_parts().unwrap();
    let (x, y) = mid(p.pick);
    assert_eq!(click(&mut o, x, y), Action::None);
    assert!(o.dropper && !o.palette, "Pick from screen did not put the eyedropper out");
    // over the picture the pointer is the eyedropper, over the toolbar the toolbar's hand
    let at = (SEL.l + 333, SEL.t + 77);
    o.mouse_move(at.0, at.1);
    assert!(o.cursor() == Cursor::Dropper);
    let bar = mid(o.layout().unwrap().items[1].1);
    o.mouse_move(bar.0, bar.1);
    assert!(o.cursor() == Cursor::Hand && o.loupe().is_none());
    o.mouse_move(at.0, at.1);
    // the loupe: on the screen, clear of the pointer, its middle cell the pixel under the pointer
    let l = o.loupe().expect("the loupe");
    assert!(inside(l.whole, SCREEN) && !l.whole.has(at.0, at.1));
    assert_eq!(l.cell, 16, "a pixel shows eight units large");
    assert_eq!(o.loupe_pixel(&l, l.cx, l.cy), at);
    assert_eq!(o.loupe_pixel(&l, l.cx - 1, l.cy - 1), at);
    assert_eq!(o.loupe_pixel(&l, l.cx + l.cell / 2, l.cy), (at.0 + 1, at.1));
    assert_eq!(o.loupe_pixel(&l, l.cx - l.cell / 2 - 1, l.cy - l.cell / 2 - 1), (at.0 - 1, at.1 - 1));
    // and it is drawn so: the captured pixels, not the dimmed or marked picture
    let f = frame(&o);
    assert_eq!(pixel(&f, l.cx + 3, l.cy - 3), screen_pixel(at.0, at.1));
    assert_eq!(pixel(&f, l.cx + l.cell, l.cy + 2 * l.cell), screen_pixel(at.0 + 1, at.1 + 2));
    // a click takes that pixel's colour: it is the colour now and the first under "Recent";
    // the tool stays in use and the click itself drew nothing
    assert_eq!(click(&mut o, at.0, at.1), Action::None);
    assert_eq!(o.color, screen_pixel(at.0, at.1));
    assert_eq!(o.recent, vec![screen_pixel(at.0, at.1)]);
    assert!(!o.dropper && o.tool == Tool::Arrow && o.marks.is_empty() && o.sel == Some(SEL));
    assert!(o.cursor() != Cursor::Dropper && o.loupe().is_none());
    drag(&mut o, (450, 300), (700, 450));
    assert!(matches!(o.marks[0], Mark::Arrow(a) if a.color == screen_pixel(at.0, at.1)));
    // outside the selection too: the whole captured screen can be picked from
    press(&mut o, Btn::Palette);
    let p = o.palette_parts().unwrap();
    click(&mut o, mid(p.pick).0, mid(p.pick).1);
    click(&mut o, 31, 17);
    assert_eq!(o.color, screen_pixel(31, 17));
    assert_eq!(o.sel, Some(SEL), "picking a colour beside the selection threw it away");
    assert_eq!(o.recent, vec![screen_pixel(31, 17), screen_pixel(at.0, at.1)]);
}

#[test]
fn esc_and_the_right_button_put_the_eyedropper_away() {
    for esc in [true, false] {
        let mut o = palette_at(1.0);
        let before = o.color;
        let p = o.palette_parts().unwrap();
        click(&mut o, mid(p.pick).0, mid(p.pick).1);
        o.mouse_move(SEL.l + 50, SEL.t + 50);
        assert!(o.dropper);
        if esc {
            assert_eq!(o.key_down(Key::Esc, false, false), Action::None, "Esc closed the capture");
        } else {
            o.rbutton_up(SEL.l + 50, SEL.t + 50);
            assert!(o.menu.is_none(), "the right button opened the menu");
        }
        assert!(!o.dropper && o.color == before && o.recent.is_empty() && o.tool == Tool::Arrow);
        // (Esc once more closes as always)
        assert_eq!(o.key_down(Key::Esc, false, false), Action::Close);
    }
}

#[test]
fn recent_colours_are_kept_once_each_the_newest_first_and_saved() {
    let mut o = palette_at(1.0);
    for c in [0x123456, 0x234567, 0x123456, colors::PALETTE[4], 0x345678] {
        o.remember_color(c);
    }
    assert_eq!(o.recent, vec![0x345678, 0x123456, 0x234567], "twice the same, or one of the palette's own");
    for c in 0..7 {
        o.remember_color(0x500000 + c);
    }
    assert_eq!(o.recent.len(), 6);
    assert_eq!(o.recent[0], 0x500006);
    assert_eq!(config::get().recent_colors, o.recent, "not saved");
    // the next capture has them, and shows them as dots that pick
    let mut o = palette_at(1.0);
    assert_eq!(o.recent[0], 0x500006);
    let p = o.palette_parts().unwrap();
    assert_eq!((p.dots.len(), p.empty.len()), (18, 0));
    let (c, r) = p.dots[12 + 3];
    assert_eq!(c, 0x500003);
    click(&mut o, mid(r).0, mid(r).1);
    assert_eq!(o.color, 0x500003);
    // (used again, it comes first and is still there once)
    assert_eq!(o.recent, vec![0x500003, 0x500006, 0x500005, 0x500004, 0x500002, 0x500001]);
}

#[test]
fn the_ring_of_hues_follows_a_drag_and_a_tone_of_it_is_picked() {
    for scale in [1.0, 2.0] {
        let mut o = palette_at(scale);
        let p = o.palette_parts().unwrap();
        click(&mut o, mid(p.custom).0, mid(p.custom).1);
        let p = o.palette_parts().unwrap();
        let wh = p.wheel.clone().expect("Custom did not open the ring of hues");
        assert!(o.palette && p.dots.is_empty());
        assert!(inside(p.rect, SCREEN) && inside(wh.sat, p.rect) && wh.tones.iter().all(|t| inside(t.1, p.rect)));
        // the ring is hit between its radii and nowhere else; the tones lie inside its disc
        let on = |deg: f32, rad: f32| {
            let a = (deg - 90.0).to_radians();
            ((wh.cx as f32 + a.cos() * rad).floor() as i32, (wh.cy as f32 + a.sin() * rad).floor() as i32)
        };
        let rm = (wh.r0 + wh.r1) / 2.0;
        for deg in (0..360).step_by(15) {
            let (x, y) = on(deg as f32, rm);
            assert_eq!(p.hit(x, y), Some(PalHit::Hue));
            assert_ne!(p.hit(on(deg as f32, wh.r1 + 2.0).0, on(deg as f32, wh.r1 + 2.0).1), Some(PalHit::Hue));
            assert_ne!(p.hit(on(deg as f32, wh.r0 - 2.0).0, on(deg as f32, wh.r0 - 2.0).1), Some(PalHit::Hue));
        }
        assert!(wh.tones.iter().all(|(_, r)| [(r.l, r.t), (r.r, r.t), (r.l, r.b), (r.r, r.b)].iter().all(|(x, y)| ((*x - wh.cx) as f32).hypot((*y - wh.cy) as f32) < wh.disc)));
        // the ring as drawn has the hue the mouse would get there (away from the handle)
        o.pal_hue = 0.0;
        o.mouse_move(p.rect.l + 2, p.rect.t + 2);
        let f = frame(&o);
        for deg in (45..330).step_by(15) {
            let (x, y) = on(deg as f32, rm);
            let (h, s, _) = to_hsl(pixel(&f, x, y));
            assert!(s > 0.7 && (h - deg as f32).abs() < 4.0, "at {deg} degrees the ring shows hue {h}");
        }
        // pressed on the ring, the hue is the one there; dragged, it follows, also off the panel
        let (x, y) = on(120.0, rm);
        o.mouse_move(x, y);
        o.lbutton_down(x, y);
        assert!((o.pal_hue - 120.0).abs() < 2.0, "{}", o.pal_hue);
        let far = on(240.0, wh.r1 * 4.0);
        o.mouse_move(far.0, far.1);
        assert!((o.pal_hue - 240.0).abs() < 1.0, "{}", o.pal_hue);
        assert!(o.cursor() == Cursor::Hand);
        assert_eq!(o.lbutton_up(far.0, far.1), Action::None);
        assert!(o.palette && o.sel == Some(SEL) && o.marks.is_empty(), "the drag on the ring did something else too");
        // the saturation: its left end is grey
        let (x0, x1) = wh.sat_x;
        let ym = (wh.sat.t + wh.sat.b) / 2;
        drag(&mut o, (x1 as i32, ym), (x0 as i32 - 30, ym));
        assert_eq!(o.pal_sat, 0.0);
        assert!(o.palette_parts().unwrap().wheel.unwrap().tones.iter().all(|(c, _)| to_hsl(*c).1 < 0.01));
        click(&mut o, ((x0 + x1) / 2.0) as i32, ym);
        assert!((o.pal_sat - 0.5).abs() < 0.02, "{}", o.pal_sat);
        // five tones of that hue, lighter to darker; a click on one picks it
        let tones = o.palette_parts().unwrap().wheel.unwrap().tones;
        assert_eq!(tones.len(), 5);
        assert!(tones.windows(2).all(|w| to_hsl(w[0].0).2 > to_hsl(w[1].0).2));
        assert!(tones.iter().all(|(c, _)| (to_hsl(*c).0 - o.pal_hue).abs() < 3.0));
        let (c, r) = tones[1];
        assert_eq!(c, hsl(o.pal_hue, o.pal_sat, colors::TONES[1]));
        click(&mut o, mid(r).0, mid(r).1);
        assert_eq!(o.color, c);
        assert_eq!(o.recent.first(), Some(&c), "the custom colour is not under Recent");
        assert!(!o.palette && o.tool == Tool::Arrow);
        // opened again it starts with the dots, and Custom starts at the colour in use
        press(&mut o, Btn::Palette);
        let p = o.palette_parts().unwrap();
        assert!(p.wheel.is_none() && p.dots.len() == 13);
        click(&mut o, mid(p.custom).0, mid(p.custom).1);
        assert!((o.pal_hue - to_hsl(c).0).abs() < 1.0 && (o.pal_sat - to_hsl(c).1).abs() < 0.02);
        // (and Custom once more goes back to the dots)
        let p = o.palette_parts().unwrap();
        click(&mut o, mid(p.custom).0, mid(p.custom).1);
        assert!(o.palette && o.palette_parts().unwrap().wheel.is_none());
    }
}

#[test]
fn the_arrows_go_through_the_palette_enter_picks_and_esc_closes() {
    let mut o = palette_at(1.0);
    let sel = o.sel;
    // the first arrow starts at the colour in use (red, the fourth); then they go dot by dot
    assert_eq!(o.key_down(Key::Right, false, false), Action::None);
    assert_eq!(o.pal_focus, Some(PalHit::Dot(3)));
    o.key_down(Key::Right, false, false);
    o.key_down(Key::Down, false, false);
    assert_eq!(o.pal_focus, Some(PalHit::Dot(10)));
    o.key_down(Key::Up, false, false);
    o.key_down(Key::Up, false, false);
    assert_eq!(o.pal_focus, Some(PalHit::Dot(4)), "up from the top row stays there");
    for _ in 0..9 {
        o.key_down(Key::Right, false, false);
    }
    assert_eq!(o.pal_focus, Some(PalHit::Dot(5)), "right from the last of a row stays there");
    assert_eq!(o.sel, sel, "the arrows moved the selection behind the palette");
    // what the keys reached is lit as what the mouse points at
    let p = o.palette_parts().unwrap();
    let lit = frame(&o);
    let (r, _) = p.tile(PalHit::Dot(5), 1.0).unwrap();
    o.pal_focus = None;
    o.refresh();
    assert_ne!(pixel(&lit, r.l + 3, r.t + 3), pixel(&frame(&o), r.l + 3, r.t + 3), "no tile under the dot the keys reached");
    o.pal_focus = Some(PalHit::Dot(5));
    // Enter picks it
    assert_eq!(o.key_down(Key::Enter, false, false), Action::None);
    assert_eq!(o.color, colors::PALETTE[5]);
    assert!(!o.palette);
    // with nothing reached, Enter is the capture's own; Esc closes the palette, not the capture
    press(&mut o, Btn::Palette);
    assert_eq!(o.key_down(Key::Esc, false, false), Action::None);
    assert!(!o.palette && o.sel == sel);
    press(&mut o, Btn::Palette);
    assert_eq!(o.key_down(Key::Enter, false, false), Action::Copy);
    // down past the dots: the recent row when it has any, then the pills
    let mut o = palette_at(1.0);
    o.recent = vec![0x7a5cff];
    o.key_down(Key::Down, false, false);
    assert_eq!(o.pal_focus, Some(PalHit::Dot(3)));
    o.key_down(Key::Down, false, false);
    o.key_down(Key::Down, false, false);
    assert_eq!(o.pal_focus, Some(PalHit::Dot(12)), "the one recent colour");
    o.key_down(Key::Down, false, false);
    assert_eq!(o.pal_focus, Some(PalHit::Pick));
    o.key_down(Key::Right, false, false);
    assert_eq!(o.pal_focus, Some(PalHit::Custom));
    // Enter on Custom opens the ring; up from the pills: the saturation, the tones, the ring
    o.key_down(Key::Enter, false, false);
    assert!(o.palette && o.pal_custom && o.pal_focus == Some(PalHit::Custom));
    o.key_down(Key::Up, false, false);
    assert_eq!(o.pal_focus, Some(PalHit::Sat));
    (o.pal_hue, o.pal_sat) = (100.0, 0.5);
    o.key_down(Key::Left, false, false);
    assert!((o.pal_sat - 0.4).abs() < 0.001);
    o.key_down(Key::Up, false, false);
    assert_eq!(o.pal_focus, Some(PalHit::Tone(2)));
    o.key_down(Key::Right, false, false);
    assert_eq!(o.pal_focus, Some(PalHit::Tone(3)));
    o.key_down(Key::Up, false, false);
    assert_eq!(o.pal_focus, Some(PalHit::Hue));
    o.key_down(Key::Right, false, false);
    o.key_down(Key::Right, false, true);
    assert!((o.pal_hue - 107.0).abs() < 0.001, "six degrees a step, one with Shift: {}", o.pal_hue);
    // Enter on a tone picks it
    o.key_down(Key::Down, false, false);
    o.key_down(Key::Left, false, false);
    assert_eq!(o.pal_focus, Some(PalHit::Tone(1)));
    assert_eq!(o.key_down(Key::Enter, false, false), Action::None);
    assert_eq!(o.color, hsl(107.0, 0.4, colors::TONES[1]));
    assert_eq!(o.recent[0], o.color);
    assert!(!o.palette);
    // Enter on "Pick from screen" puts the eyedropper out
    press(&mut o, Btn::Palette);
    o.pal_focus = Some(PalHit::Pick);
    o.key_down(Key::Enter, false, false);
    assert!(o.dropper && !o.palette);
}

#[test]
fn the_round_menu_has_the_same_palette_and_a_colour_from_it_starts_the_tool() {
    for kind in [radial::Kind::One, radial::Kind::Two] {
        for scale in [1.0, 2.0] {
            let mut o = overlay_at(scale);
            o.ring_kind = Some(kind);
            select(&mut o, SEL);
            o.tool = Tool::Pen;
            o.selftest_palette();
            let p = o.palette_parts().expect("the palette beside the ring");
            assert!(inside(p.rect, SCREEN) && p.dots.len() >= 12 && inside(p.pick, p.rect) && inside(p.custom, p.rect));
            // the keys are the palette's while it is open, not the ring's
            o.key_down(Key::Right, false, false);
            assert_eq!(o.pal_focus, Some(PalHit::Dot(3)));
            // the ring of hues opens in it, and a drag on it that leaves the panel is still its own
            click(&mut o, mid(p.custom).0, mid(p.custom).1);
            let p = o.palette_parts().unwrap();
            let wh = p.wheel.clone().expect("the ring of hues");
            assert!(inside(p.rect, SCREEN) && o.ring_live());
            let top = (wh.cx, wh.cy - ((wh.r0 + wh.r1) / 2.0) as i32);
            o.mouse_move(top.0, top.1);
            o.lbutton_down(top.0, top.1);
            let ring_middle = o.ring.as_ref().map(|r| (r.cx, r.cy)).unwrap();
            o.mouse_move(ring_middle.0, ring_middle.1);
            o.lbutton_up(ring_middle.0, ring_middle.1);
            assert!(o.palette && o.pal_custom && o.ring_live(), "the drag on the ring of hues went to the round menu");
            // a tone picks: the colour is set and kept, the tool is in use, the menu goes
            let (c, r) = o.palette_parts().unwrap().wheel.unwrap().tones[3];
            click(&mut o, mid(r).0, mid(r).1);
            assert_eq!((o.color, o.recent.first().copied()), (c, Some(c)));
            assert!(!o.palette && !o.ring_live() && o.tool == Tool::Pen);
            // Pick from screen: the menu steps away, the click takes the captured pixel
            o.selftest_palette();
            let p = o.palette_parts().unwrap();
            click(&mut o, mid(p.pick).0, mid(p.pick).1);
            assert!(o.dropper && !o.palette && !o.ring_live());
            click(&mut o, SEL.l + 40, SEL.t + 60);
            assert_eq!(o.color, screen_pixel(SEL.l + 40, SEL.t + 60));
            assert!(o.tool == Tool::Pen && o.marks.is_empty() && !o.ring_live());
        }
    }
}

#[test]
fn the_palette_fades_away_when_it_closes_and_only_with_frames() {
    // (two frames are compared pixel for pixel: no other test may switch the theme meanwhile)
    let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut o = palette_at(1.0);
    let open = o.palette_parts().unwrap().rect;
    o.key_down(Key::Esc, false, false);
    assert!(!o.animating() || o.bar_dwell.is_some(), "without frames nothing is left to move");
    assert_eq!(frame(&o), {
        let mut again = ov();
        press(&mut again, Btn::Tool(Tool::Arrow));
        again.mouse_move(o.mouse.0, o.mouse.1);
        frame(&again)
    });
    // with frames: it is still drawn, fading, for a moment, and that part is painted again
    let mut o = palette_at(1.0);
    o.animate = true;
    o.refresh();
    o.key_down(Key::Esc, false, false);
    assert!(o.animating());
    let e = o.extent().unwrap();
    assert!(inside(open, e), "the fading panel is not painted again");
    std::thread::sleep(std::time::Duration::from_millis(160));
    o.tick();
    let gone = frame(&o);
    o.animate = false;
    assert_eq!(gone, frame(&o), "the panel did not go");
}

#[test]
fn the_eyedropper_pointer_has_its_point_inside_its_picture() {
    for scale in [1.0, 1.5, 2.0] {
        let (pix, hx, hy) = colors::dropper_pixmap(scale).expect("the pointer");
        assert!(pix.width() == pix.height() && hx < pix.width() && hy < pix.height());
        // (the point is at the lower left, where the dropper's tube ends)
        assert!(hx < pix.width() / 2 && hy > pix.height() / 2);
        let near = |x: u32, y: u32| pix.pixel(x, y).map(|p| p.alpha() > 0).unwrap_or(false);
        assert!((0..3).any(|d| near(hx + d, hy - d)), "nothing is drawn at the hot spot");
    }
}

#[test]
fn the_mouse_wheel_changes_the_size_between_one_and_thirty() {
    let mut o = ov();
    o.wheel(true);
    assert_eq!(o.width, 6.0);
    for _ in 0..50 {
        o.wheel(true);
    }
    assert_eq!(o.width, SIZE_MAX);
    for _ in 0..50 {
        o.wheel(false);
    }
    assert_eq!(o.width, 1.0);
}

#[test]
fn the_slider_sets_the_size_from_one_end_to_the_other() {
    let mut o = ov();
    press(&mut o, Btn::Tool(Tool::Arrow));
    let r = o.row_layout().unwrap().items.into_iter().find(|(b, _)| *b == Btn::Slider).unwrap().1;
    let y = (r.t + r.b) / 2;
    drag(&mut o, (r.l + 12, y), (r.r + 50, y));
    assert_eq!(o.width, SIZE_MAX);
    drag(&mut o, (r.r - 12, y), (r.l - 50, y));
    assert_eq!(o.width, 1.0);
}

#[test]
fn colour_and_size_change_the_selected_mark() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    assert_eq!(o.selected, Some(0));
    press(&mut o, Btn::Color(3));
    o.wheel(true);
    assert!(matches!(o.marks[0], Mark::Arrow(a) if a.color == COLORS[3] && a.width == 6.0));
}

#[test]
fn choosing_a_variant_does_not_change_the_arrow_already_drawn() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    press(&mut o, Btn::Var(1));
    assert!(matches!(o.marks[0], Mark::Arrow(a) if a.heads == 1));
    draw_at(&mut o, (850, 500), (1050, 600));
    assert!(matches!(o.marks[1], Mark::Arrow(a) if a.heads == 2));
}

#[test]
fn a_selected_mark_with_no_tool_shows_what_can_be_changed_on_it() {
    // (an arrow: colours and size; a blur: only its strength; a filled box: only colours;
    // a spotlight: nothing)
    for (tool, var, colours, slider) in [(Tool::Arrow, 0, true, true), (Tool::Hide, 0, false, true), (Tool::Shape, 2, true, false), (Tool::Text, 0, true, true)] {
        let mut o = ov();
        make(&mut o, tool, var);
        press(&mut o, Btn::Tool(tool));
        o.selected = Some(0);
        o.refresh();
        let row = o.row_layout().expect("a row for the selected mark");
        assert!(!row.items.iter().any(|(b, _)| matches!(b, Btn::Var(_))));
        assert_eq!(row.items.iter().any(|(b, _)| matches!(b, Btn::Color(_))), colours, "{:?}", tool);
        assert_eq!(row.items.iter().any(|(b, _)| *b == Btn::Slider), slider, "{:?}", tool);
    }
    let mut o = ov();
    make(&mut o, Tool::Focus, 0);
    press(&mut o, Btn::Tool(Tool::Focus));
    o.selected = Some(0);
    o.refresh();
    assert!(o.row_layout().is_none());
}

#[test]
fn the_strength_slider_changes_a_selected_blur() {
    let mut o = ov();
    make(&mut o, Tool::Hide, 0);
    assert!(matches!(o.marks[0], Mark::Blur { k, .. } if k == 1.0));
    for _ in 0..10 {
        o.wheel(true);
    }
    assert!(matches!(o.marks[0], Mark::Blur { k, .. } if k == 3.0));
}

#[test]
fn the_toolbar_dragged_away_stays_where_it_was_put() {
    let mut o = ov();
    let bar = o.layout().unwrap().rect;
    drag(&mut o, (bar.l + 6, bar.t + 6), (300, 60));
    let now = o.layout().unwrap();
    assert!(inside(now.rect, SCREEN));
    assert!(now.rect.t < 150 && !now.vertical);
}

// ---------------------------------------------------------------- drawing

#[test]
fn a_drag_too_short_makes_no_mark() {
    for (tool, var) in [(Tool::Arrow, 0), (Tool::Shape, 0), (Tool::Pen, 0), (Tool::Hide, 0), (Tool::Focus, 1)] {
        let mut o = ov();
        take(&mut o, tool, var);
        drag(&mut o, (500, 400), (502, 401));
        assert!(o.marks.is_empty(), "{:?}", tool);
    }
}

#[test]
fn a_mark_cannot_be_drawn_outside_the_selection() {
    let mut o = ov();
    take(&mut o, Tool::Arrow, 0);
    drag(&mut o, (1100, 600), (1500, 950));
    let Mark::Arrow(a) = o.marks[0] else { panic!() };
    assert_eq!((a.x2, a.y2), (SEL.r as f32, SEL.b as f32));
}

#[test]
fn a_box_dragged_any_way_is_the_same_box() {
    for (a, b) in [((450, 300), (700, 450)), ((700, 450), (450, 300)), ((700, 300), (450, 450)), ((450, 450), (700, 300))] {
        let mut o = ov();
        take(&mut o, Tool::Shape, 0);
        drag(&mut o, a, b);
        assert_eq!(o.marks[0].bbox(), (450.0, 300.0, 700.0, 450.0));
    }
}

#[test]
fn with_shift_an_arrow_keeps_to_every_45_degrees() {
    for (to, want) in [((700, 310), (700.0, 300.0)), ((460, 500), (450.0, 500.0)), ((640, 500), (645.0, 495.0))] {
        let mut o = ov();
        take(&mut o, Tool::Arrow, 0);
        o.shift = true;
        drag(&mut o, (450, 300), to);
        let Mark::Arrow(a) = o.marks[0] else { panic!() };
        assert!((a.x2 - want.0).abs() < 6.0 && (a.y2 - want.1).abs() < 6.0, "{} {}", a.x2, a.y2);
        let (dx, dy) = ((a.x2 - a.x1).abs(), (a.y2 - a.y1).abs());
        assert!(dx < 0.01 || dy < 0.01 || (dx - dy).abs() < 0.01);
    }
}

#[test]
fn with_shift_a_box_is_square() {
    for (tool, var) in [(Tool::Shape, 0), (Tool::Shape, 1), (Tool::Shape, 4), (Tool::Hide, 0), (Tool::Focus, 0)] {
        let mut o = ov();
        take(&mut o, tool, var);
        o.shift = true;
        drag(&mut o, (450, 300), (700, 400));
        let (l, t, r, b) = o.marks[0].bbox();
        assert_eq!(r - l, b - t, "{:?}", tool);
        assert_eq!((l, t), (450.0, 300.0));
    }
}

#[test]
fn with_shift_the_pen_draws_a_straight_line() {
    let mut o = ov();
    take(&mut o, Tool::Pen, 0);
    o.shift = true;
    o.mouse_move(450, 300);
    o.lbutton_down(450, 300);
    for (x, y) in [(500, 340), (560, 320), (640, 400)] {
        o.mouse_move(x, y);
    }
    o.lbutton_up(640, 400);
    let Mark::Pen { pts, .. } = &o.marks[0] else { panic!() };
    assert_eq!(pts, &vec![(450.0, 300.0), (640.0, 400.0)]);
}

#[test]
fn a_pen_line_follows_the_mouse_and_stays_inside() {
    let mut o = ov();
    take(&mut o, Tool::Pen, 0);
    o.mouse_move(450, 300);
    o.lbutton_down(450, 300);
    for i in 1..=40 {
        o.mouse_move(450 + i * 30, 300 + (i % 5) * 20);
    }
    o.lbutton_up(1650, 300);
    let Mark::Pen { pts, .. } = &o.marks[0] else { panic!() };
    assert!(pts.len() > 10);
    assert!(pts.iter().all(|(x, y)| *x >= SEL.l as f32 && *x <= SEL.r as f32 && *y >= SEL.t as f32 && *y <= SEL.b as f32));
    assert_eq!(pts[0], (450.0, 300.0));
}

#[test]
fn a_pen_line_is_not_selected_after_it_is_drawn() {
    let mut o = ov();
    make(&mut o, Tool::Pen, 0);
    assert!(o.selected.is_none());
    make(&mut o, Tool::Arrow, 0);
}

#[test]
fn the_drawn_mark_takes_the_colour_and_the_size_in_use() {
    let mut o = ov();
    take(&mut o, Tool::Shape, 0);
    press(&mut o, Btn::Color(2));
    for _ in 0..4 {
        o.wheel(true);
    }
    drag(&mut o, (450, 300), (700, 450));
    assert!(matches!(o.marks[0], Mark::Rect { color, width, .. } if color == COLORS[2] && width == 9.0));
}

#[test]
fn at_200_percent_a_mark_is_twice_as_thick() {
    let mut o = overlay_at(2.0);
    select(&mut o, SEL);
    take(&mut o, Tool::Arrow, 0);
    drag(&mut o, (450, 300), (700, 450));
    assert!(matches!(o.marks[0], Mark::Arrow(a) if a.width == 10.0));
}

#[test]
fn steps_count_up_and_close_ranks_when_one_is_deleted() {
    let mut o = ov();
    take(&mut o, Tool::Step, 0);
    for x in [400, 500, 600, 700] {
        click(&mut o, x, 400);
    }
    let numbers = |o: &Overlay| -> Vec<u32> { o.marks.iter().filter_map(|m| if let Mark::Step { n, .. } = m { Some(*n) } else { None }).collect() };
    assert_eq!(numbers(&o), vec![1, 2, 3, 4]);
    o.selected = Some(1);
    o.key_down(Key::Delete, false, false);
    assert_eq!(numbers(&o), vec![1, 2, 3]);
    click(&mut o, 900, 400);
    assert_eq!(numbers(&o), vec![1, 2, 3, 4]);
}

#[test]
fn undo_takes_the_marks_away_one_by_one_from_the_last() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    take(&mut o, Tool::Shape, 0);
    draw_at(&mut o, (850, 500), (1050, 600));
    ctrl(&mut o, b'Z');
    assert!(o.marks.len() == 1 && matches!(o.marks[0], Mark::Arrow(_)));
    ctrl(&mut o, b'Z');
    ctrl(&mut o, b'Z');
    assert!(o.marks.is_empty());
}

#[test]
fn a_click_on_an_earlier_mark_selects_it_whatever_tool_is_on() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    take(&mut o, Tool::Shape, 0);
    draw_at(&mut o, (850, 500), (1050, 600));
    assert_eq!(o.selected, Some(1));
    let g = grip(&o, 0);
    click(&mut o, g.0, g.1);
    assert_eq!(o.selected, Some(0));
    assert_eq!(o.marks.len(), 2);
}

#[test]
fn a_click_beside_every_mark_selects_none() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    press(&mut o, Btn::Tool(Tool::Arrow));
    o.selected = Some(0);
    o.lbutton_down(1100, 200);
    assert!(o.selected.is_none());
    o.lbutton_up(1100, 200);
}

#[test]
fn a_drawing_tool_draws_over_a_blur_and_does_not_move_it() {
    let mut o = ov();
    make(&mut o, Tool::Hide, 0);
    let before = o.marks[0].bbox();
    take(&mut o, Tool::Arrow, 0);
    drag(&mut o, (500, 350), (650, 420));
    assert_eq!(o.marks.len(), 2);
    assert_eq!(o.marks[0].bbox(), before);
}

#[test]
fn the_pointer_says_what_a_press_would_do() {
    let mut o = ov();
    make(&mut o, Tool::Shape, 0);
    let g = grip(&o, 0);
    o.mouse_move(g.0, g.1);
    assert!(o.cursor() == if cfg!(windows) { Cursor::Hand } else { Cursor::Move });
    o.mouse_move(450, 300);
    assert!(o.cursor() == Cursor::Hand);
    o.mouse_move(575, 375);
    assert!(o.cursor() == Cursor::Cross);
    let (x, y) = spot(&o, Btn::Copy);
    o.mouse_move(x, y);
    assert!(o.cursor() == Cursor::Hand);
    o.mouse_move(SEL.r, 400);
    assert!(o.cursor() == Cursor::SizeWE);
    o.mouse_move(30, 30);
    assert!(o.cursor() == Cursor::Arrow);
}

// ---------------------------------------------------------------- reshaping

#[test]
fn an_arrow_is_bent_by_its_middle_and_straightened_again() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    drag(&mut o, (575, 375), (600, 300));
    let Mark::Arrow(a) = o.marks[0] else { panic!() };
    assert!(a.bent());
    assert_eq!(a.mid(), (600.0, 300.0));
    assert_eq!(((a.x1, a.y1), (a.x2, a.y2)), ((450.0, 300.0), (700.0, 450.0)));
    drag(&mut o, (600, 300), (576, 376));
    assert!(matches!(o.marks[0], Mark::Arrow(a) if !a.bent()));
}

#[test]
fn an_arrows_end_is_turned_by_its_handle() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    drag(&mut o, (700, 450), (900, 250));
    assert!(matches!(o.marks[0], Mark::Arrow(a) if (a.x1, a.y1, a.x2, a.y2) == (450.0, 300.0, 900.0, 250.0)));
    drag(&mut o, (450, 300), (300, 600));
    assert!(matches!(o.marks[0], Mark::Arrow(a) if (a.x1, a.y1) == (300.0, 600.0)));
}

#[test]
fn a_box_is_resized_by_each_of_its_corners() {
    for (from, to, want) in [
        ((450, 300), (400, 250), (400.0, 250.0, 700.0, 450.0)),
        ((700, 300), (800, 250), (450.0, 250.0, 800.0, 450.0)),
        ((450, 450), (400, 550), (400.0, 300.0, 700.0, 550.0)),
        ((700, 450), (800, 550), (450.0, 300.0, 800.0, 550.0)),
    ] {
        for (tool, var) in [(Tool::Shape, 0), (Tool::Shape, 1), (Tool::Shape, 4), (Tool::Hide, 0), (Tool::Hide, 1), (Tool::Focus, 0)] {
            let mut o = ov();
            make(&mut o, tool, var);
            drag(&mut o, from, to);
            assert_eq!(o.marks[0].bbox(), want, "{:?} {}", tool, var);
        }
    }
}

#[test]
fn a_handle_cannot_be_dragged_out_of_the_selection() {
    let mut o = ov();
    make(&mut o, Tool::Shape, 0);
    drag(&mut o, (700, 450), (3000, 3000));
    assert_eq!(o.marks[0].bbox(), (450.0, 300.0, SEL.r as f32, SEL.b as f32));
}

#[test]
fn the_magnifier_stands_beside_the_detail_it_was_dragged_over() {
    let mut o = ov();
    make(&mut o, Tool::Focus, 1);
    let Mark::Lens { l, t, r, b, sx, sy } = o.marks[0] else { panic!() };
    assert_eq!((sx, sy), (575.0, 375.0));
    let (cx, cy, rad) = lens_circle(l, t, r, b);
    assert_eq!(rad, 150.0);
    assert!((cx - sx).hypot(cy - sy) > rad + 75.0, "the lens lies over its detail");
}

#[test]
fn the_magnifier_stays_inside_a_selection_with_little_room() {
    for sel in [R { l: 300, t: 300, r: 700, b: 520 }, R { l: 300, t: 300, r: 480, b: 900 }, R { l: 300, t: 300, r: 420, b: 420 }] {
        let mut o = overlay_at(1.0);
        select(&mut o, sel);
        take(&mut o, Tool::Focus, 1);
        drag(&mut o, (sel.l + 20, sel.t + 20), (sel.l + 80, sel.t + 80));
        assert_eq!(o.marks.len(), 1);
        frame(&o);
        output::crop(&o.shot, sel.l, sel.t, sel.r, sel.b, &o.marks).unwrap();
    }
}

#[test]
fn pulling_the_magnifier_aside_leaves_its_detail_where_it_is() {
    let mut o = ov();
    make(&mut o, Tool::Focus, 1);
    let g = grip(&o, 0);
    drag(&mut o, g, (g.0 + 60, g.1 + 80));
    assert!(matches!(o.marks[0], Mark::Lens { sx, sy, .. } if (sx, sy) == (575.0, 375.0)));
}

#[test]
fn the_plus_moves_the_detail_the_magnifier_shows() {
    let mut o = ov();
    make(&mut o, Tool::Focus, 1);
    let before = o.marks[0].bbox();
    drag(&mut o, (575, 375), (500, 500));
    assert!(matches!(o.marks[0], Mark::Lens { sx, sy, .. } if (sx, sy) == (500.0, 500.0)));
    assert_eq!(o.marks[0].bbox(), before);
}

#[test]
fn a_callouts_tail_is_put_anywhere_while_its_bubble_stays() {
    let mut o = ov();
    make(&mut o, Tool::Text, 1);
    let Mark::Callout { x, y, text, px, .. } = o.marks[0].clone() else { panic!() };
    assert_eq!((x, y), (450.0, 300.0));
    let (l, t, _, _, _) = callout_box(x, y, &text, px);
    press(&mut o, Btn::Tool(Tool::Text));
    o.selected = Some(0);
    drag(&mut o, (450, 300), (400, 420));
    let Mark::Callout { x, y, dx, dy, .. } = o.marks[0].clone() else { panic!() };
    assert_eq!((x, y), (400.0, 420.0));
    let (l2, t2, _, _, _) = callout_box(x, y, &text, px);
    assert_eq!((l2 + dx, t2 + dy), (l, t));
}

// ---------------------------------------------------------------- text

#[test]
fn typed_text_becomes_a_mark_with_enter() {
    let mut o = ov();
    take(&mut o, Tool::Text, 0);
    click(&mut o, 500, 400);
    assert!(o.typing.is_some());
    type_text(&mut o, "Fails after step 2");
    assert!(o.marks.is_empty());
    o.key_down(Key::Enter, false, false);
    assert!(o.typing.is_none());
    assert!(matches!(&o.marks[0], Mark::Text { text, color, .. } if text == "Fails after step 2" && *color == COLORS[0]));
    assert_eq!(o.selected, Some(0));
}

#[test]
fn esc_drops_the_text_being_typed_and_keeps_the_overlay_open() {
    let mut o = ov();
    take(&mut o, Tool::Text, 0);
    click(&mut o, 500, 400);
    type_text(&mut o, "no");
    assert!(o.key_down(Key::Esc, false, false) == Action::None);
    assert!(o.typing.is_none() && o.marks.is_empty() && o.sel == Some(SEL));
}

#[test]
fn text_with_nothing_or_only_spaces_makes_no_mark() {
    for text in ["", "   "] {
        for var in 0..3 {
            let mut o = ov();
            take(&mut o, Tool::Text, var);
            click(&mut o, 500, 400);
            type_text(&mut o, text);
            o.key_down(Key::Enter, false, false);
            assert!(o.marks.is_empty());
        }
    }
}

#[test]
fn backspace_takes_the_last_letter_and_is_harmless_on_nothing() {
    let mut o = ov();
    take(&mut o, Tool::Text, 0);
    click(&mut o, 500, 400);
    o.type_char(8);
    type_text(&mut o, "abc");
    o.type_char(8);
    assert_eq!(o.typing.as_ref().unwrap().2, "ab");
    for _ in 0..5 {
        o.type_char(8);
    }
    assert_eq!(o.typing.as_ref().unwrap().2, "");
}

#[test]
fn control_characters_are_not_typed_and_text_stops_at_200_letters() {
    let mut o = ov();
    take(&mut o, Tool::Text, 0);
    click(&mut o, 500, 400);
    for c in [0, 1, 9, 13, 27, 31] {
        o.type_char(c);
    }
    assert_eq!(o.typing.as_ref().unwrap().2, "");
    for _ in 0..300 {
        o.type_char('x' as u32);
    }
    assert_eq!(o.typing.as_ref().unwrap().2.chars().count(), 200);
    frame(&o);
}

#[test]
fn letters_of_other_languages_are_typed() {
    let mut o = ov();
    take(&mut o, Tool::Text, 0);
    click(&mut o, 500, 400);
    type_text(&mut o, "čćžšđ ü 日本 😀");
    o.key_down(Key::Enter, false, false);
    assert!(matches!(&o.marks[0], Mark::Text { text, .. } if text == "čćžšđ ü 日本 😀"));
    frame(&o);
}

#[test]
fn typing_does_not_trigger_shortcuts_but_a_shortcut_keeps_the_text_first() {
    let mut o = ov();
    take(&mut o, Tool::Text, 0);
    click(&mut o, 500, 400);
    type_text(&mut o, "note");
    assert!(o.key_down(Key::Letter(b'S'), false, false) == Action::None);
    assert!(o.typing.is_some());
    assert!(ctrl(&mut o, b'C') == Action::Copy);
    assert!(o.typing.is_none() && o.marks.len() == 1);
}

#[test]
fn a_click_elsewhere_keeps_the_text_that_was_typed() {
    let mut o = ov();
    take(&mut o, Tool::Text, 0);
    click(&mut o, 500, 400);
    type_text(&mut o, "one");
    click(&mut o, 800, 500);
    assert!(matches!(&o.marks[0], Mark::Text { text, .. } if text == "one"));
    assert!(o.typing.is_some());
}

#[test]
fn the_text_being_typed_is_drawn_for_every_kind() {
    for var in 0..3 {
        let mut o = ov();
        take(&mut o, Tool::Text, var);
        click(&mut o, 500, 400);
        let empty = frame(&o);
        type_text(&mut o, "Hello");
        assert!(frame(&o) != empty);
    }
}

#[test]
fn a_click_on_a_text_with_the_text_tool_opens_it_again() {
    for var in 0..3 {
        let mut o = ov();
        make(&mut o, Tool::Text, var);
        let g = grip(&o, 0);
        click(&mut o, g.0, g.1);
        assert!(o.marks.is_empty(), "the text is taken out while it is typed");
        assert_eq!(o.typing.as_ref().unwrap().2, "Hi");
        assert_eq!(o.text_kind, var);
        type_text(&mut o, "!");
        o.key_down(Key::Enter, false, false);
        let text = match &o.marks[0] {
            Mark::Text { text, .. } | Mark::Callout { text, .. } | Mark::Label { text, .. } => text.clone(),
            _ => panic!(),
        };
        assert_eq!(text, "Hi!");
        assert_eq!(o.marks.len(), 1);
    }
}

#[test]
fn giving_up_an_edit_leaves_the_text_as_it_was() {
    let mut o = ov();
    make(&mut o, Tool::Text, 0);
    let before = o.marks[0].bbox();
    let g = grip(&o, 0);
    click(&mut o, g.0, g.1);
    type_text(&mut o, " more");
    o.key_down(Key::Esc, false, false);
    assert!(matches!(&o.marks[0], Mark::Text { text, .. } if text == "Hi"));
    assert_eq!(o.marks[0].bbox(), before);
}

#[test]
fn an_edited_text_keeps_its_place_among_the_marks() {
    let mut o = ov();
    make(&mut o, Tool::Text, 0);
    take(&mut o, Tool::Arrow, 0);
    draw_at(&mut o, (850, 500), (1050, 600));
    take(&mut o, Tool::Text, 0);
    let g = grip(&o, 0);
    click(&mut o, g.0, g.1);
    type_text(&mut o, "!");
    o.key_down(Key::Enter, false, false);
    assert!(matches!(&o.marks[0], Mark::Text { text, .. } if text == "Hi!"));
    assert!(matches!(o.marks[1], Mark::Arrow(_)));
}

#[test]
fn an_edited_callout_keeps_its_bubble_where_it_was_put() {
    let mut o = ov();
    make(&mut o, Tool::Text, 1);
    o.marks[0] = match o.marks[0].clone() {
        Mark::Callout { x, y, text, color, px, .. } => Mark::Callout { x, y, text, color, px, dx: 70.0, dy: 55.0 },
        _ => panic!(),
    };
    let g = grip(&o, 0);
    click(&mut o, g.0, g.1);
    assert!(o.typing.is_some());
    frame(&o);
    o.key_down(Key::Enter, false, false);
    assert!(matches!(o.marks[0], Mark::Callout { dx, dy, .. } if (dx, dy) == (70.0, 55.0)));
}

#[test]
fn with_another_tool_a_click_on_text_selects_it_and_does_not_open_it() {
    let mut o = ov();
    make(&mut o, Tool::Text, 0);
    take(&mut o, Tool::Arrow, 0);
    let g = grip(&o, 0);
    click(&mut o, g.0, g.1);
    assert!(o.typing.is_none());
    assert_eq!(o.selected, Some(0));
}

#[test]
fn a_larger_size_makes_larger_text() {
    let mut o = ov();
    make(&mut o, Tool::Text, 0);
    let small = o.marks[0].bbox();
    for _ in 0..10 {
        o.wheel(true);
    }
    let large = o.marks[0].bbox();
    assert!(large.3 - large.1 > small.3 - small.1 && large.2 - large.0 > small.2 - small.0);
}

// ---------------------------------------------------------------- the right-click menu

#[test]
fn a_right_click_opens_the_menu_and_esc_closes_only_the_menu() {
    let mut o = ov();
    o.rbutton_up(600, 400);
    assert!(o.menu.is_some());
    assert!(o.key_down(Key::Esc, false, false) == Action::None);
    assert!(o.menu.is_none() && o.sel == Some(SEL));
    assert!(o.key_down(Key::Esc, false, false) == Action::Close);
}

#[test]
fn every_item_of_the_menu_asks_for_its_action() {
    for (mi, want) in [(Mi::Copy, Action::Copy), (Mi::Save, Action::Save), (Mi::Pdf, Action::SavePdf), (Mi::Ocr, Action::Ocr), (Mi::Pin, Action::Pin), (Mi::Record, Action::Record), (Mi::Gif, Action::Gif), (Mi::Scroll, Action::Scroll), (Mi::Cancel, Action::Close)] {
        let mut o = ov();
        o.rbutton_up(600, 400);
        let r = o.menu_layout().unwrap().1.into_iter().find(|(m, _)| *m == mi).unwrap().1;
        assert!(click(&mut o, (r.l + r.r) / 2, (r.t + r.b) / 2) == want);
        assert!(o.menu.is_none());
    }
}

#[test]
fn the_menu_selects_the_full_screen_and_clears_the_selection() {
    let mut o = ov();
    o.rbutton_up(600, 400);
    let r = o.menu_layout().unwrap().1.into_iter().find(|(m, _)| *m == Mi::Full).unwrap().1;
    click(&mut o, (r.l + r.r) / 2, (r.t + r.b) / 2);
    assert_eq!(o.sel, Some(SCREEN));
    o.rbutton_up(600, 400);
    let r = o.menu_layout().unwrap().1.into_iter().find(|(m, _)| *m == Mi::Clear).unwrap().1;
    click(&mut o, (r.l + r.r) / 2, (r.t + r.b) / 2);
    assert!(o.sel.is_none());
}

#[test]
fn a_click_beside_the_menu_closes_it_and_does_nothing_else() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    o.rbutton_up(900, 300);
    assert!(click(&mut o, 60, 60) == Action::None);
    assert!(o.menu.is_none() && o.sel == Some(SEL) && o.marks.len() == 1);
}

#[test]
fn without_a_selection_a_right_click_closes() {
    // (the quick way out, as Esc: before any area is chosen, away from every window)
    let mut o = overlay_at(1.0);
    assert_eq!(o.rbutton_up(600, 400), Action::Close);
    assert!(o.menu.is_none());
    let win = R { l: 300, t: 200, r: 900, b: 700 };
    let mut o = Overlay::new(shot(), 1.0, false, None, vec![win], vec![SCREEN], COLORS[0], 5.0);
    o.mouse_move(1000, 750);
    assert_eq!(o.rbutton_up(1000, 750), Action::Close);
    assert_eq!(o.sel, None);
}

#[test]
fn without_a_selection_a_right_click_on_a_lit_window_copies_it() {
    let win = R { l: 300, t: 200, r: 900, b: 700 };
    for ring in [false, true] {
        let mut o = Overlay::new(shot(), 1.0, false, None, vec![win], vec![SCREEN], COLORS[0], 5.0);
        if ring {
            o.ring_kind = Some(radial::Kind::One);
        }
        o.mouse_move(500, 400);
        assert_eq!(o.rbutton_up(500, 400), Action::Copy, "ring: {ring}");
        assert_eq!(o.sel, Some(win));
        assert!(o.menu.is_none());
    }
}

#[test]
fn with_a_selection_a_right_click_still_opens_the_menu() {
    let mut o = ov();
    assert_eq!(o.rbutton_up(600, 400), Action::None);
    assert!(o.menu.is_some());
}

#[test]
fn the_menus_rows_do_not_overlap_and_every_item_has_an_icon() {
    let mut o = ov();
    o.rbutton_up(600, 400);
    let items = o.menu_layout().unwrap().1;
    for w in items.windows(2) {
        assert!(w[0].1.b <= w[1].1.t);
    }
    for (mi, label, _) in MENU {
        assert!(!label.is_empty());
        mi_icon(mi);
    }
    let labels: std::collections::HashSet<&str> = MENU.iter().map(|m| m.1).collect();
    assert_eq!(labels.len(), MENU.len());
}

#[test]
fn the_menu_draws_with_the_mouse_on_each_of_its_rows() {
    let mut o = ov();
    o.rbutton_up(600, 400);
    for (_, r) in o.menu_layout().unwrap().1 {
        o.mouse_move((r.l + r.r) / 2, (r.t + r.b) / 2);
        frame(&o);
    }
}

// ---------------------------------------------------------------- the words read in it

fn words() -> Vec<crate::ui::words::Word> {
    ["Skyshot", "reads", "these", "words"].iter().enumerate().map(|(i, t)| crate::ui::words::Word { x: 40.0 + i as f32 * 120.0, y: 60.0, w: 100.0, h: 24.0, text: t.to_string() }).collect()
}

#[test]
fn no_words_leave_the_overlay_as_it_is() {
    let mut o = ov();
    assert!(!o.set_words(Vec::new()));
    assert!(o.words.is_none() && o.layout().unwrap().items.len() == 17 + DELAYS as usize + BACKDROPS as usize + crate::ui::print::PRINTS as usize + crate::ui::private::FINDS as usize);
}

#[test]
fn with_words_read_there_is_no_toolbar_nor_ring() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    assert!(o.set_words(words()));
    assert!(o.layout().is_none(), "no toolbar: a drag over the words copies them");
    assert!(o.row_layout().is_none() && o.tool == Tool::None);
    frame(&o);
    // (the label says what to do)
    assert_eq!(o.label_rect(SEL).1, "Drag over the text to copy it · Enter copies all");
    // (opened to copy text: no toolbar before the words, nor after them)
    let mut o = ov();
    o.text = true;
    assert!(o.layout().is_none());
    o.set_words(words());
    assert!(o.layout().is_none());
    // (with a ring: it goes once the words are read, and does not come back for a drag)
    for kind in [radial::Kind::One, radial::Kind::Two] {
        let mut o = ring_ov(kind);
        assert!(o.ring_live());
        o.set_words(words());
        assert!(!o.ring_live() && o.layout().is_none());
        assert!(drag(&mut o, (SEL.l + 170, SEL.t + 70), (SEL.l + 330, SEL.t + 72)) == Action::TextPicked);
        assert_eq!(o.picked, "reads these");
        assert!(!o.ring_live());
        frame(&o);
    }
}

#[test]
fn enter_copies_all_the_words_when_none_is_picked() {
    let mut o = ov();
    o.set_words(words());
    assert!(o.key_down(Key::Enter, false, false) == Action::TextPicked);
    assert_eq!(o.picked, "Skyshot reads these words");
}

#[test]
fn letting_go_of_a_drag_over_words_copies_only_those_at_once() {
    let mut o = ov();
    o.set_words(words());
    // (while the mouse is down they show as picked)
    o.mouse_move(SEL.l + 170, SEL.t + 70);
    o.lbutton_down(SEL.l + 170, SEL.t + 70);
    o.mouse_move(SEL.l + 330, SEL.t + 72);
    assert_eq!(o.pick, Some((1, 2)));
    frame(&o);
    assert!(o.lbutton_up(SEL.l + 330, SEL.t + 72) == Action::TextPicked);
    assert_eq!(o.picked, "reads these");
    // (from the margin before the first word to past the last: all of them)
    let mut o = ov();
    o.set_words(words());
    assert!(drag(&mut o, (SEL.l + 10, SEL.t + 64), (SEL.l + 600, SEL.t + 80)) == Action::TextPicked);
    assert_eq!(o.picked, "Skyshot reads these words");
}

#[test]
fn a_plain_click_or_a_drag_over_no_word_does_nothing() {
    let mut o = ov();
    o.set_words(words());
    // (a click on a word, and one beside every word)
    for at in [(SEL.l + 200, SEL.t + 70), (SEL.l + 300, SEL.t + 300)] {
        assert!(click(&mut o, at.0, at.1) == Action::None);
        assert!(o.pick.is_none() && o.words.is_some() && o.picked.is_empty());
    }
    // (a drag below the words, and one above them: inside the area, over no word)
    for (a, b) in [((SEL.l + 40, SEL.t + 200), (SEL.l + 500, SEL.t + 260)), ((SEL.l + 40, SEL.t + 10), (SEL.l + 500, SEL.t + 40))] {
        assert!(drag(&mut o, a, b) == Action::None);
        assert!(o.pick.is_none() && o.words.is_some() && o.picked.is_empty());
    }
    frame(&o);
}

#[test]
fn ctrl_a_picks_every_word_ctrl_c_copies_and_esc_gives_the_words_up() {
    let mut o = ov();
    o.set_words(words());
    assert!(ctrl(&mut o, b'A') == Action::None);
    assert_eq!(o.pick, Some((0, 3)));
    assert!(ctrl(&mut o, b'C') == Action::TextPicked);
    assert_eq!(o.picked, "Skyshot reads these words");
    let mut o = ov();
    o.set_words(words());
    ctrl(&mut o, b'A');
    assert!(o.key_down(Key::Esc, false, false) == Action::None);
    assert!(o.words.is_none() && o.sel == Some(SEL));
}

// ---------------------------------------------------------------- motion

/// What holds only for a moment (something is still on its way just after it was started) is
/// tried a few times over: on a busy computer a test may be kept waiting past that moment.
fn soon(mut f: impl FnMut() -> bool) {
    for _ in 0..8 {
        if f() {
            return;
        }
    }
    panic!("it did not hold, eight times over");
}

#[test]
fn with_frames_the_row_opens_gradually_and_arrives() {
    soon(|| {
        let mut o = ov();
        o.animate = true;
        press(&mut o, Btn::Tool(Tool::Arrow));
        o.animating() && o.row_open.val() < 1.0
    });
    let mut o = ov();
    o.animate = true;
    press(&mut o, Btn::Tool(Tool::Arrow));
    std::thread::sleep(std::time::Duration::from_millis(350));
    o.tick();
    assert_eq!(o.row_open.val(), 1.0);
    assert!(!o.animating());
    press(&mut o, Btn::Tool(Tool::Arrow));
    std::thread::sleep(std::time::Duration::from_millis(300));
    o.tick();
    assert!(o.row_layout().is_none() && !o.animating());
}

#[test]
fn a_removed_mark_fades_and_is_then_forgotten() {
    let mut o = ov();
    o.animate = true;
    make(&mut o, Tool::Arrow, 0);
    ctrl(&mut o, b'Z');
    assert!(!o.dying.is_empty());
    frame(&o);
    std::thread::sleep(std::time::Duration::from_millis(350));
    o.tick();
    assert!(o.dying.is_empty());
}

/// The audit's O05: a deleted drawing that Ctrl+Z brings back settles in as a new one does;
/// a blur (or words) comes back at once, as it was, and no mark fades away meanwhile.
#[test]
fn a_deleted_drawing_brought_back_settles_in_a_blur_is_back_at_once() {
    use crate::ui::anim::test_clock;
    test_clock(Some(30_000_000));
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    take(&mut o, Tool::Hide, 0);
    draw_at(&mut o, (850, 500), (1050, 600));
    o.animate = true;
    test_clock(Some(31_000_000));
    o.tick();
    o.selected = Some(0);
    o.key_down(Key::Delete, false, false);
    assert_eq!(o.dying.len(), 1, "the deleted arrow fades");
    ctrl(&mut o, b'Z');
    assert!(matches!(o.marks[0], Mark::Arrow(_)) && o.born.map(|b| b.0) == Some(0), "the arrow back settles in");
    assert!(o.dying.is_empty(), "and no longer fades away as it comes back");
    // (a blur: back at once)
    test_clock(Some(32_000_000));
    o.tick();
    o.selected = Some(1);
    o.key_down(Key::Delete, false, false);
    ctrl(&mut o, b'Z');
    assert!(matches!(o.marks[1], Mark::Blur { .. }) && o.born.is_none() && o.dying.is_empty());
    test_clock(None);
}

/// The audit's O06: marks deleted one right after the other each fade their whole way.
#[test]
fn marks_deleted_quickly_each_fade_their_whole_way() {
    use crate::ui::anim::test_clock;
    test_clock(Some(40_000_000));
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    take(&mut o, Tool::Shape, 0);
    draw_at(&mut o, (850, 500), (1050, 600));
    o.animate = true;
    test_clock(Some(41_000_000));
    o.tick();
    o.selected = Some(1);
    o.key_down(Key::Delete, false, false);
    test_clock(Some(41_060_000));
    o.selected = Some(0);
    o.key_down(Key::Delete, false, false);
    assert_eq!(o.dying.len(), 2, "the first goes on fading");
    test_clock(Some(41_170_000));
    o.tick();
    assert_eq!(o.dying.len(), 1, "the first is gone after its own 160 ms");
    assert!(o.animating());
    test_clock(Some(41_250_000));
    o.tick();
    assert!(o.dying.is_empty() && !o.animating());
    // (no more than a few fade at once)
    o.animate = false;
    for k in 0..6 {
        draw_at(&mut o, (250 + k * 150, 200), (330 + k * 150, 280));
    }
    assert_eq!(o.marks.len(), 6);
    o.animate = true;
    while !o.marks.is_empty() {
        o.selected = Some(o.marks.len() - 1);
        o.key_down(Key::Delete, false, false);
    }
    assert_eq!(o.dying.len(), 4);
    test_clock(None);
}

/// The audit's O04: a menu put away with nothing taken (Esc, a click beside it) fades as it
/// stood over 120 ms, taking no click or key meanwhile; with no frames it is gone at once.
#[test]
fn a_menu_put_away_fades_as_it_stood_and_takes_nothing_meanwhile() {
    use crate::ui::anim::test_clock;
    test_clock(Some(60_000_000));
    let mut o = ov();
    o.animate = true;
    o.rbutton_up(600, 400);
    let (r, _) = o.menu_layout().expect("the menu is open");
    test_clock(Some(61_000_000));
    o.tick();
    assert_eq!(o.key_down(Key::Esc, false, false), Action::None);
    assert!(o.menu.is_none() && o.menu_layout().is_none(), "it takes nothing more");
    assert!(o.animating() && o.menu_fading().is_some());
    let e = o.extent().unwrap();
    assert!(e.l <= r.l && e.t <= r.t && e.r >= r.r && e.b >= r.b, "its place is painted while it fades");
    test_clock(Some(61_060_000));
    let mid = frame(&o);
    test_clock(Some(61_130_000));
    o.tick();
    assert!(o.menu_gone.is_none() && o.menu_fading().is_none());
    let after = frame(&o);
    let px = |f: &[u8]| f[(((r.t + 10) * SW + r.l + 40) * 4) as usize..][..3].to_vec();
    assert_ne!(px(&mid), px(&after), "half way it still shows");
    // (the next Esc is the overlay's: the menu that fades took none)
    assert_eq!(o.key_down(Key::Esc, false, false), Action::Close);
    // a click beside it: the same
    let mut o = ov();
    o.animate = true;
    o.rbutton_up(600, 400);
    let (r, _) = o.menu_layout().unwrap();
    o.lbutton_down(r.r + 40, r.b + 40);
    assert!(o.menu.is_none() && o.menu_fading().is_some());
    // opened again, the old one is gone at once
    o.rbutton_up(600, 400);
    assert!(o.menu_gone.is_none());
    // without frames: at once
    let mut o = ov();
    o.rbutton_up(600, 400);
    o.key_down(Key::Esc, false, false);
    assert!(o.menu_gone.is_none() && !o.animating());
    test_clock(None);
}

/// The audit's O03: a capture cancelled with the menu or the palette open lets them fade as
/// they stood (120 ms) while the toolbar draws back, instead of dropping them in one frame.
#[test]
fn a_cancelled_capture_lets_its_open_menu_and_palette_fade() {
    use crate::ui::anim::test_clock;
    test_clock(Some(70_000_000));
    let mut o = ov();
    o.animate = true;
    o.rbutton_up(600, 400);
    test_clock(Some(71_000_000));
    o.tick();
    assert!(o.leave());
    assert!(o.menu.is_none() && o.menu_fading().is_some());
    let mut o = ov();
    press(&mut o, Btn::Tool(Tool::Arrow));
    press(&mut o, Btn::Palette);
    o.animate = true;
    assert!(o.palette);
    test_clock(Some(72_000_000));
    o.tick();
    assert!(o.leave());
    o.tick();
    assert!(!o.palette && o.pal_gone.is_some(), "the palette fades as it does when closed");
    test_clock(None);
}

#[test]
fn the_menu_arrives_and_then_stands_still() {
    let mut o = ov();
    o.animate = true;
    o.rbutton_up(600, 400);
    assert!(o.menu_since.is_some());
    frame(&o);
    std::thread::sleep(std::time::Duration::from_millis(520));
    o.tick();
    assert!(!o.animating());
}

#[test]
fn without_frames_everything_is_at_its_place_at_once() {
    let mut o = ov();
    press(&mut o, Btn::Tool(Tool::Shape));
    assert_eq!(o.row_open.val(), 1.0);
    assert_eq!(o.pill_on.val(), 1.0);
    make(&mut o, Tool::Shape, 0);
    ctrl(&mut o, b'Z');
    assert!(o.born.is_none() && o.dying.is_empty() && !o.animating());
    o.rbutton_up(600, 400);
    assert!(o.menu_since.is_none() && !o.animating());
}

#[test]
fn a_glide_arrives_where_it_is_sent() {
    use crate::ui::anim::Glide;
    let mut g = Glide::at(3.0);
    assert!(g.val() == 3.0 && !g.busy());
    g.go(9.0, 0.05, false);
    assert!(g.val() == 9.0 && !g.busy());
    // (a long way first, to see it on its way whatever keeps the test waiting; then a short one)
    g.go(1.0, 30.0, true);
    assert!(g.busy() && g.val() <= 9.0 && g.val() > 1.0);
    g.go(2.0, 0.02, true);
    std::thread::sleep(std::time::Duration::from_millis(120));
    assert!(g.val() == 2.0 && !g.busy());
    g.go(1.0, 0.0, true);
    assert!(g.val() == 1.0 && !g.busy());
    g.go(1.0, 5.0, true);
    assert!(!g.busy());
}

#[test]
fn the_curves_start_at_nothing_and_end_at_one() {
    use crate::ui::anim::*;
    for f in [ease_out as fn(f32) -> f32, ease_in_out, spring] {
        assert!(f(0.0).abs() < 0.001 && (f(1.0) - 1.0).abs() < 0.001);
        assert!((f(-3.0)).abs() < 0.001 && (f(7.0) - 1.0).abs() < 0.001);
    }
    let mut last = 0.0;
    for i in 0..=100 {
        let v = ease_out(i as f32 / 100.0);
        assert!(v >= last);
        last = v;
    }
    assert_eq!(mix(2.0, 6.0, 0.5), 4.0);
}

// ---------------------------------------------------------------- the picture that is copied

#[test]
fn without_marks_the_copied_picture_is_the_screen_as_it_was() {
    let o = ov();
    let img = output::crop(&o.shot, SEL.l, SEL.t, SEL.r, SEL.b, &[]).unwrap();
    assert_eq!((img.w as i32, img.h as i32), (SEL.w(), SEL.h()));
    for (x, y) in [(0, 0), (SEL.w() - 1, SEL.h() - 1), (333, 222)] {
        let a = (((SEL.t + y) * SW + SEL.l + x) * 4) as usize;
        let c = ((y * SEL.w() + x) * 4) as usize;
        assert_eq!(img.px[c..c + 4], o.shot.px[a..a + 4]);
    }
}

#[test]
fn an_area_past_the_edge_of_the_screen_is_cut_at_the_edge() {
    let o = ov();
    let img = output::crop(&o.shot, -50, -50, 100, 80, &[]).unwrap();
    assert_eq!((img.w, img.h), (100, 80));
    let img = output::crop(&o.shot, 1500, 900, 9000, 9000, &[]).unwrap();
    assert_eq!((img.w, img.h), (100, 100));
}

#[test]
fn an_empty_area_gives_no_picture() {
    let o = ov();
    assert!(output::crop(&o.shot, 100, 100, 100, 400, &[]).is_none());
    assert!(output::crop(&o.shot, 400, 100, 100, 400, &[]).is_none());
    assert!(output::crop(&o.shot, 2000, 2000, 2500, 2500, &[]).is_none());
}

#[test]
fn a_picture_with_every_kind_of_mark_is_saved_as_a_png_and_read_back() {
    let mut o = ov();
    let mut at = 0;
    for tool in Tool::ALL {
        for var in 0..tool.count() {
            take(&mut o, tool, var);
            let (x, y) = (230 + (at % 6) * 160, 180 + (at / 6) * 120);
            draw_at(&mut o, (x, y), (x + 110, y + 80));
            at += 1;
        }
    }
    assert_eq!(o.marks.len(), 20);
    let img = output::crop(&o.shot, SEL.l, SEL.t, SEL.r, SEL.b, &o.marks).unwrap();
    let png = output::encode_png(&img).unwrap();
    assert_eq!(output::png_size(&png), Some((SEL.w() as u32, SEL.h() as u32)));
    let back = output::decode_png(&png).unwrap();
    assert_eq!((back.w, back.h), (img.w, img.h));
    assert!(output::encode_pdf(&img).unwrap().starts_with(b"%PDF"));
    frame(&o);
}

#[test]
fn the_overlay_dims_the_screen_outside_the_selection_and_leaves_it_as_it_was_inside() {
    let o = ov();
    let f = frame(&o);
    let at = |x: i32, y: i32| ((y * SW + x) * 4) as usize;
    let inside = at(700, 400);
    assert_eq!(f[inside..inside + 3], o.shot.px[inside..inside + 3]);
    let outside = at(1450, 80);
    assert!(f[outside] <= o.shot.px[outside] && f[outside + 1] <= o.shot.px[outside + 1]);
    assert!(f[outside..outside + 3] != o.shot.px[outside..outside + 3]);
}

#[test]
fn only_the_part_that_changed_needs_painting() {
    let mut o = overlay_at(1.0);
    assert!(o.take_inval().is_none());
    select(&mut o, SEL);
    let d = o.take_inval().expect("something to paint");
    assert!(inside(d, SCREEN) && d.w() > SEL.w());
    assert!(o.take_inval().is_none());
}

// ---------------------------------------------------------------- the settings behind it

#[test]
fn a_variant_out_of_range_in_the_settings_is_brought_back_in() {
    config::update(|c| c.vars = [200; 7]);
    let o = overlay_at(1.0);
    for tool in Tool::ALL {
        assert_eq!(o.vars[tool.idx()], tool.count() - 1);
    }
    config::update(|c| c.vars = [0; 7]);
}

#[test]
fn settings_from_an_older_version_still_load() {
    // (1.10.0 had `shape`, and no `vars`)
    let c: config::Config = serde_json::from_str(r#"{"theme":1,"shape":3,"bar_side":2,"toasts":false}"#).unwrap();
    assert_eq!(c.vars, [0; 7]);
    assert_eq!(c.bar_side, 2);
    let c: config::Config = serde_json::from_str("{}").unwrap();
    assert_eq!(c.vars, [0; 7]);
}

#[test]
fn the_settings_survive_being_written_and_read() {
    let mut c = config::Config::default();
    c.vars = [2, 5, 1, 2, 0, 1, 1];
    c.bar_side = 4;
    let back: config::Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!((back.vars, back.bar_side), (c.vars, 4));
}

#[test]
fn the_side_of_the_toolbar_is_remembered_as_a_number() {
    for side in [Side::Below, Side::Above, Side::Left, Side::Right] {
        assert!(Side::from_saved(side.saved()) == Some(side));
    }
    assert!(Side::from_saved(0).is_none() && Side::from_saved(9).is_none());
}

#[test]
fn a_rectangle_knows_its_size_and_what_is_in_it() {
    let r = R { l: 30, t: 40, r: 10, b: 20 }.norm();
    assert!(r == R { l: 10, t: 20, r: 30, b: 40 });
    assert_eq!((r.w(), r.h()), (20, 20));
    assert!(r.has(10, 20) && r.has(29, 39) && !r.has(30, 40) && !r.has(9, 20));
}

#[test]
fn the_selection_is_on_the_monitor_that_holds_most_of_it() {
    let (a, b) = (R { l: 0, t: 0, r: 800, b: 1000 }, R { l: 800, t: 0, r: 1600, b: 1000 });
    let o = Overlay::new(shot(), 1.0, false, None, Vec::new(), vec![a, b], COLORS[0], 5.0);
    assert!(o.monitor_of(R { l: 100, t: 100, r: 500, b: 500 }) == a);
    assert!(o.monitor_of(R { l: 700, t: 100, r: 1500, b: 500 }) == b);
    assert!(o.monitor_of(R { l: 5000, t: 100, r: 5100, b: 500 }) == b);
}

#[test]
fn on_two_monitors_the_toolbar_stays_on_the_one_with_the_selection() {
    let (a, b) = (R { l: 0, t: 0, r: 800, b: 1000 }, R { l: 800, t: 0, r: 1600, b: 1000 });
    for (sel, on) in [(R { l: 100, t: 200, r: 700, b: 500 }, a), (R { l: 900, t: 200, r: 1500, b: 500 }, b)] {
        let mut o = Overlay::new(shot(), 1.0, false, None, Vec::new(), vec![a, b], COLORS[0], 5.0);
        select(&mut o, sel);
        press(&mut o, Btn::Tool(Tool::Arrow));
        assert!(inside(o.layout().unwrap().rect, on), "the toolbar left its monitor");
        assert!(inside(o.row_layout().unwrap().rect, on), "the row left its monitor");
    }
}

// ---------------------------------------------------------------- undo, step by step

#[test]
fn undo_puts_a_moved_mark_back_before_it_takes_anything_away() {
    let mut o = ov();
    make(&mut o, Tool::Shape, 0);
    let before = o.marks[0].bbox();
    let g = grip(&o, 0);
    drag(&mut o, g, (g.0 + 60, g.1 + 40));
    ctrl(&mut o, b'Z');
    assert_eq!(o.marks.len(), 1);
    assert_eq!(o.marks[0].bbox(), before);
    ctrl(&mut o, b'Z');
    assert!(o.marks.is_empty());
}

#[test]
fn undo_brings_a_deleted_mark_back_where_it_was() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    take(&mut o, Tool::Hide, 0);
    draw_at(&mut o, (850, 500), (1050, 600));
    o.selected = Some(0);
    o.key_down(Key::Delete, false, false);
    assert!(o.marks.len() == 1 && matches!(o.marks[0], Mark::Blur { .. }));
    ctrl(&mut o, b'Z');
    assert!(o.marks.len() == 2 && matches!(o.marks[0], Mark::Arrow(_)) && matches!(o.marks[1], Mark::Blur { .. }));
}

#[test]
fn undo_after_editing_an_earlier_text_takes_the_edit_back_not_the_last_mark() {
    // (it used to take away whatever was drawn last: a blur over something private)
    let mut o = ov();
    make(&mut o, Tool::Text, 0);
    take(&mut o, Tool::Hide, 0);
    draw_at(&mut o, (850, 500), (1050, 600));
    take(&mut o, Tool::Text, 0);
    let g = grip(&o, 0);
    click(&mut o, g.0, g.1);
    type_text(&mut o, " there");
    o.key_down(Key::Enter, false, false);
    assert!(matches!(&o.marks[0], Mark::Text { text, .. } if text == "Hi there"));
    ctrl(&mut o, b'Z');
    assert_eq!(o.marks.len(), 2);
    assert!(matches!(&o.marks[0], Mark::Text { text, .. } if text == "Hi"));
    assert!(matches!(o.marks[1], Mark::Blur { .. }), "undo took the blur away");
}

#[test]
fn undo_takes_a_new_colour_and_a_new_size_back() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    press(&mut o, Btn::Color(3));
    o.wheel(true);
    ctrl(&mut o, b'Z');
    assert!(matches!(o.marks[0], Mark::Arrow(a) if a.color == COLORS[3] && a.width == 5.0));
    ctrl(&mut o, b'Z');
    assert!(matches!(o.marks[0], Mark::Arrow(a) if a.color == COLORS[0]));
    assert_eq!(o.marks.len(), 1);
}

#[test]
fn a_drag_of_the_slider_is_one_step_of_undo() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    let r = o.row_layout().unwrap().items.into_iter().find(|(b, _)| *b == Btn::Slider).unwrap().1;
    let y = (r.t + r.b) / 2;
    o.mouse_move(r.l + 12, y);
    o.lbutton_down(r.l + 12, y);
    for x in (r.l + 12..r.r).step_by(7) {
        o.mouse_move(x, y);
    }
    o.lbutton_up(r.r - 2, y);
    assert!(matches!(o.marks[0], Mark::Arrow(a) if a.width > 20.0));
    ctrl(&mut o, b'Z');
    assert!(matches!(o.marks[0], Mark::Arrow(a) if a.width == 5.0));
}

#[test]
fn undo_takes_a_reshaping_back() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    drag(&mut o, (575, 375), (600, 300));
    assert!(matches!(o.marks[0], Mark::Arrow(a) if a.bent()));
    ctrl(&mut o, b'Z');
    assert!(matches!(o.marks[0], Mark::Arrow(a) if !a.bent()));
}

#[test]
fn a_click_on_a_mark_that_moves_nothing_is_not_a_step_of_undo() {
    let mut o = ov();
    make(&mut o, Tool::Shape, 0);
    let g = grip(&o, 0);
    click(&mut o, g.0, g.1);
    click(&mut o, g.0, g.1);
    ctrl(&mut o, b'Z');
    assert!(o.marks.is_empty());
}

#[test]
fn giving_up_an_edit_is_not_a_step_of_undo() {
    let mut o = ov();
    make(&mut o, Tool::Text, 0);
    let g = grip(&o, 0);
    click(&mut o, g.0, g.1);
    o.key_down(Key::Esc, false, false);
    assert_eq!(o.marks.len(), 1);
    ctrl(&mut o, b'Z');
    assert!(o.marks.is_empty());
}

#[test]
fn after_the_frame_was_moved_undo_puts_a_mark_back_inside_it() {
    let mut o = ov();
    make(&mut o, Tool::Shape, 0);
    let g = grip(&o, 0);
    drag(&mut o, g, (g.0 + 30, g.1));
    o.nudge(100, 50);
    ctrl(&mut o, b'Z');
    assert_eq!(o.marks[0].bbox(), (550.0, 350.0, 800.0, 500.0));
}

#[test]
fn after_the_frame_was_dragged_undo_puts_a_mark_back_inside_it() {
    let mut o = ov();
    make(&mut o, Tool::Shape, 0);
    let g = grip(&o, 0);
    drag(&mut o, g, (g.0 + 30, g.1));
    press(&mut o, Btn::Tool(Tool::Shape));
    drag(&mut o, (1000, 600), (1100, 620));
    assert_eq!(o.sel, Some(R { l: SEL.l + 100, t: SEL.t + 20, r: SEL.r + 100, b: SEL.b + 20 }));
    ctrl(&mut o, b'Z');
    assert_eq!(o.marks[0].bbox(), (550.0, 320.0, 800.0, 470.0));
}

#[test]
fn undo_goes_back_through_many_changes_to_nothing() {
    let mut o = ov();
    take(&mut o, Tool::Step, 0);
    for i in 0..12 {
        click(&mut o, 260 + i * 70, 300);
    }
    assert!(o.can_undo());
    for left in (0..12).rev() {
        ctrl(&mut o, b'Z');
        assert_eq!(o.marks.len(), left);
    }
    assert!(!o.can_undo());
    ctrl(&mut o, b'Z');
    assert!(o.marks.is_empty());
}

#[test]
fn a_step_that_was_undone_gives_its_number_to_the_next_one() {
    let mut o = ov();
    take(&mut o, Tool::Step, 0);
    click(&mut o, 400, 400);
    click(&mut o, 500, 400);
    ctrl(&mut o, b'Z');
    click(&mut o, 600, 400);
    assert!(matches!(o.marks[1], Mark::Step { n: 2, .. }));
}

#[test]
fn clearing_the_selection_leaves_nothing_to_undo() {
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    o.menu_pick(Mi::Clear);
    assert!(!o.can_undo());
    ctrl(&mut o, b'Z');
    assert!(o.marks.is_empty() && o.sel.is_none());
}

// ---------------------------------------------------------------- keys in the middle of a drag

#[test]
fn delete_in_the_middle_of_a_drag_takes_nothing_away() {
    // (it used to take the dragged mark away, and the drag then wrote it over the next one:
    // a blur over something private was gone)
    let mut o = ov();
    make(&mut o, Tool::Arrow, 0);
    take(&mut o, Tool::Hide, 0);
    draw_at(&mut o, (850, 500), (1050, 600));
    take(&mut o, Tool::Arrow, 0);
    let g = grip(&o, 0);
    o.mouse_move(g.0, g.1);
    o.lbutton_down(g.0, g.1);
    o.mouse_move(g.0 + 20, g.1 + 10);
    assert!(o.key_down(Key::Delete, false, false) == Action::None);
    o.mouse_move(g.0 + 40, g.1 + 20);
    o.lbutton_up(g.0 + 40, g.1 + 20);
    assert_eq!(o.marks.len(), 2);
    assert!(matches!(o.marks[0], Mark::Arrow(_)) && matches!(o.marks[1], Mark::Blur { .. }));
}

#[test]
fn undo_in_the_middle_of_a_drag_takes_nothing_away() {
    for start in [(575, 375), (700, 450)] {
        let mut o = ov();
        make(&mut o, Tool::Arrow, 0);
        take(&mut o, Tool::Hide, 1);
        draw_at(&mut o, (850, 500), (1050, 600));
        take(&mut o, Tool::Arrow, 0);
        o.selected = Some(0);
        o.mouse_move(start.0, start.1);
        o.lbutton_down(start.0, start.1);
        o.mouse_move(start.0 + 15, start.1 - 25);
        ctrl(&mut o, b'Z');
        o.lbutton_up(start.0 + 15, start.1 - 25);
        assert!(o.marks.len() == 2 && matches!(o.marks[0], Mark::Arrow(_)) && matches!(o.marks[1], Mark::Pixel { .. }));
    }
}

#[test]
fn delete_while_a_mark_is_being_drawn_keeps_the_others() {
    let mut o = ov();
    make(&mut o, Tool::Hide, 0);
    take(&mut o, Tool::Arrow, 0);
    o.selected = Some(0);
    o.mouse_move(850, 500);
    o.lbutton_down(850, 500);
    o.mouse_move(950, 560);
    o.key_down(Key::Delete, false, false);
    o.lbutton_up(950, 560);
    assert!(matches!(o.marks[0], Mark::Blur { .. }));
}

// ---------------------------------------------------------------- hidden means hidden

/// How many of the rows 60 to 200 of column `x` are the same in two pictures `w` wide.
fn rows_alike(a: &[u8], b: &[u8], w: i32, x: i32) -> usize {
    (60..200).filter(|y| a[((y * w + x) * 4) as usize..((y * w + x) * 4 + 3) as usize] == b[((y * w + x) * 4) as usize..((y * w + x) * 4 + 3) as usize]).count()
}

#[test]
fn a_blur_up_to_the_edge_of_the_selection_hides_the_same_in_the_copied_picture() {
    for var in 0..2 {
        let mut o = ov();
        take(&mut o, Tool::Hide, var);
        drag(&mut o, (SEL.l + 80, SEL.t + 40), (SEL.l - 300, SEL.t + 240));
        drag(&mut o, (SEL.r - 80, SEL.t + 40), (SEL.r + 300, SEL.t + 240));
        assert_eq!(o.marks.len(), 2);
        o.selected = None;
        o.mouse = (-1, -1);
        let shown = frame(&o);
        let copied = output::crop(&o.shot, SEL.l, SEL.t, SEL.r, SEL.b, &o.marks).unwrap();
        let plain = output::crop(&o.shot, SEL.l, SEL.t, SEL.r, SEL.b, &[]).unwrap();
        let w = SEL.w();
        for x in [0, 1, 2, 40, 79, w - 80, w - 3, w - 2, w - 1] {
            // (nothing of the screen as it was is left in the hidden part)
            assert!(rows_alike(&copied.px, &plain.px, w, x) < 30, "column {x} of the hidden part still shows the screen (variant {var})");
            // (and it is what the overlay shows there)
            for y in 60..200 {
                let a = (((SEL.t + y) * SW + SEL.l + x) * 4) as usize;
                let c = ((y * w + x) * 4) as usize;
                assert!(shown[a..a + 3] == copied.px[c..c + 3], "column {x}, row {y}: the copied picture is not what the overlay shows (variant {var})");
            }
        }
    }
}

#[test]
fn a_blur_that_sticks_out_of_a_selection_made_smaller_still_hides_its_part() {
    for var in 0..2 {
        let mut o = ov();
        take(&mut o, Tool::Hide, var);
        drag(&mut o, (900, 200), (1150, 400));
        press(&mut o, Btn::Tool(Tool::Hide));
        // (the right edge of the frame pulled in over the blur)
        drag(&mut o, (SEL.r, 500), (1000, 500));
        let s = o.sel.unwrap();
        assert_eq!(s.r, 1000);
        let copied = output::crop(&o.shot, s.l, s.t, s.r, s.b, &o.marks).unwrap();
        let plain = output::crop(&o.shot, s.l, s.t, s.r, s.b, &[]).unwrap();
        for x in [s.w() - 100, s.w() - 50, s.w() - 2, s.w() - 1] {
            assert!(rows_alike(&copied.px, &plain.px, s.w(), x) < 30, "column {x} still shows the screen (variant {var})");
        }
    }
}

#[test]
fn a_blur_half_a_pixel_off_hides_the_same_pixels_wherever_the_picture_is_cut() {
    for (l, t) in [(450.5, 300.5), (450.25, 300.75), (449.5, 299.5)] {
        for var in 0..2 {
            let mut o = ov();
            take(&mut o, Tool::Hide, var);
            drag(&mut o, (450, 300), (700, 450));
            match &mut o.marks[0] {
                Mark::Blur { l: ml, t: mt, r, b, .. } | Mark::Pixel { l: ml, t: mt, r, b, .. } => (*ml, *mt, *r, *b) = (l, t, l + 250.0, t + 150.0),
                _ => panic!(),
            }
            o.selected = None;
            o.mouse = (-1, -1);
            let shown = frame(&o);
            // The blur's first and last column: hidden in the overlay, and hidden in the
            // copied picture however it is cut (also right at the blur's corner, and through it).
            let (bl, bt, br, bb) = ((l + 0.5).floor() as i32, (t + 0.5).floor() as i32, (l + 250.5).floor() as i32, (t + 150.5).floor() as i32);
            for (cl, ct) in [(SEL.l, SEL.t), (450, 300), (451, 301), (500, 350)] {
                let copied = output::crop(&o.shot, cl, ct, SEL.r, SEL.b, &o.marks).unwrap();
                let plain = output::crop(&o.shot, cl, ct, SEL.r, SEL.b, &[]).unwrap();
                let w = SEL.r - cl;
                for x in [bl.max(cl), br - 1] {
                    let rows = bt.max(ct)..bb;
                    let n = rows.len();
                    let in_copy = rows.clone().filter(|y| { let c = (((y - ct) * w + x - cl) * 4) as usize; copied.px[c..c + 3] == plain.px[c..c + 3] }).count();
                    let in_overlay = rows.filter(|y| { let a = ((y * SW + x) * 4) as usize; shown[a..a + 3] == o.shot.px[a..a + 3] }).count();
                    assert!(in_overlay < n / 4, "column {x} of the blur shows the screen in the overlay");
                    assert!(in_copy < n / 4, "column {x} of the blur shows the screen in the picture cut at {cl}, {ct} (variant {var})");
                }
            }
        }
    }
}

// ---------------------------------------------------------------- what a review found (1 Dec 2026)

/// The overlay's picture and the copied one, pixel for pixel, in the columns `xs` and rows
/// `ys` of the selection `s`.
fn same_inside(o: &Overlay, s: R, xs: std::ops::Range<i32>, ys: std::ops::Range<i32>) -> usize {
    let shown = frame(o);
    let copied = output::crop(&o.shot, s.l, s.t, s.r, s.b, &o.marks).unwrap();
    let mut off = 0;
    for y in ys {
        for x in xs.clone() {
            let a = (((s.t + y) * SW + s.l + x) * 4) as usize;
            let c = ((y * s.w() + x) * 4) as usize;
            if shown[a..a + 3] != copied.px[c..c + 3] {
                off += 1;
            }
        }
    }
    off
}

fn quiet(o: &mut Overlay) {
    o.selected = None;
    o.mouse = (-1, -1);
}

#[test]
fn a_frame_resized_to_nothing_goes_back_to_what_it_was_with_its_marks() {
    let mut o = ov();
    take(&mut o, Tool::Step, 0);
    click(&mut o, 400, 400);
    click(&mut o, 600, 400);
    press(&mut o, Btn::Tool(Tool::Step));
    drag(&mut o, (SEL.r, 500), (SEL.l + 1, 500));
    assert_eq!(o.sel, Some(SEL));
    assert_eq!(o.marks.len(), 2);
    drag(&mut o, (700, SEL.b), (700, SEL.t - 1));
    assert_eq!(o.sel, Some(SEL));
    assert_eq!(o.marks.len(), 2);
}

#[test]
fn a_hidden_strip_one_pixel_wide_is_hidden_in_the_copied_picture_too() {
    // (a frame made narrower over a blur left one column of it: the overlay showed it
    // blurred, the copied picture had the screen as it was)
    for var in 0..2 {
        let s = R { l: 200, t: 150, r: 800, b: 500 };
        let mut o = overlay_at(1.0);
        select(&mut o, s);
        o.tool = Tool::Hide;
        o.vars[Tool::Hide.idx()] = var;
        o.marks.push(o.box_mark(193.0, 240.0, 201.0, 320.0));
        quiet(&mut o);
        let copied = output::crop(&o.shot, s.l, s.t, s.r, s.b, &o.marks).unwrap();
        let plain = output::crop(&o.shot, s.l, s.t, s.r, s.b, &[]).unwrap();
        let alike = (95..165).filter(|y| copied.px[(y * s.w() * 4) as usize..(y * s.w() * 4 + 3) as usize] == plain.px[(y * s.w() * 4) as usize..(y * s.w() * 4 + 3) as usize]).count();
        assert!(alike < 20, "the one column still shows the screen in the copied picture (variant {var})");
        // (rows clear of the handle in the middle of the frame's left side)
        assert_eq!(same_inside(&o, s, 0..40, 60..150), 0, "variant {var}");
    }
}

#[test]
fn a_blur_across_every_edge_of_the_selection_is_the_same_in_the_copied_picture() {
    for var in 0..2 {
        let s = R { l: 400, t: 300, r: 900, b: 700 };
        let mut o = overlay_at(1.0);
        select(&mut o, s);
        o.tool = Tool::Hide;
        o.vars[Tool::Hide.idx()] = var;
        for (l, t, r, b) in [(340.0, 420.0, 470.0, 520.0), (830.0, 420.0, 960.0, 520.0), (560.0, 250.0, 700.0, 360.0), (560.0, 640.0, 700.0, 760.0), (350.0, 250.0, 450.0, 350.0)] {
            o.marks.push(o.box_mark(l, t, r, b));
        }
        quiet(&mut o);
        // (the whole selection but for the band where the toolbar's and the label's soft
        // shadows fall, and the frame's handles)
        // (and clear of the handles in the middle of each side)
        assert_eq!(same_inside(&o, s, 0..80, 90..180), 0, "left (variant {var})");
        assert_eq!(same_inside(&o, s, 420..500, 90..180), 0, "right (variant {var})");
        assert_eq!(same_inside(&o, s, 120..235, 0..70), 0, "top (variant {var})");
        assert_eq!(same_inside(&o, s, 120..235, 330..360), 0, "bottom (variant {var})");
    }
}

#[test]
fn a_lens_whose_detail_is_at_the_edge_shows_the_same_in_the_copied_picture() {
    let s = R { l: 200, t: 150, r: 800, b: 500 };
    for (sx, sy) in [(200.0, 280.0), (203.0, 152.0), (799.0, 400.0), (500.0, 499.0)] {
        let mut o = overlay_at(1.0);
        select(&mut o, s);
        o.marks.push(Mark::Lens { l: 400.0, t: 240.0, r: 480.0, b: 320.0, sx, sy });
        quiet(&mut o);
        // (inside the lens, clear of its ring)
        let off = same_inside(&o, s, 210..270, 100..160);
        assert!(off <= 4, "{off} pixels of the lens differ for a detail at {sx}, {sy}");
    }
}

#[test]
fn a_mark_that_reaches_out_of_the_selection_shows_only_inside_it() {
    let mut o = ov();
    o.marks.push(Mark::Label { x: 1100.0, y: 300.0, text: "A long label that runs far out of the selection".into(), color: 0xff3b30, px: 30.0 });
    o.marks.push(Mark::Shape { l: 1150.0, t: 500.0, r: 1400.0, b: 800.0, color: 0xff3b30, width: 5.0, kind: ShapeKind::Filled });
    quiet(&mut o);
    let f = frame(&o);
    let at = |x: i32, y: i32| ((y * SW + x) * 4) as usize;
    let dimmed = |i: usize| (0..3).all(|k| f[i + k] == ((o.shot.px[i + k] as u16 * 140) >> 8) as u8);
    for (x, y) in [(1210, 310), (1300, 320), (1300, 600), (1180, 700), (1202, 560)] {
        assert!(dimmed(at(x, y)), "the mark shows outside the selection at {x}, {y}");
    }
    assert!(!dimmed(at(1150, 310)) && !dimmed(at(1180, 560)));
}

#[test]
fn undo_leaves_no_paint_behind_outside_a_frame_made_smaller() {
    // (the window is painted in parts: what a mark had painted far outside the frame stayed
    // on the screen after the mark was gone)
    let mut o = ov();
    let mut f = vec![0u8; (SW * SH * 4) as usize];
    o.update_frame(&mut f);
    take(&mut o, Tool::Shape, 2);
    drag(&mut o, (895, 250), (950, 320));
    o.update_frame(&mut f);
    press(&mut o, Btn::Tool(Tool::Shape));
    drag(&mut o, (SEL.r, 500), (450, 500));
    o.update_frame(&mut f);
    ctrl(&mut o, b'Z');
    o.update_frame(&mut f);
    assert!(o.marks.is_empty());
    for (x, y) in [(920, 280), (900, 255), (945, 315)] {
        let i = ((y * SW + x) * 4) as usize;
        let want: Vec<u8> = o.shot.px[i..i + 3].iter().map(|p| ((*p as u16 * 140) >> 8) as u8).collect();
        assert_eq!(f[i..i + 3], want[..], "the mark's paint is still on the screen at {x}, {y}");
    }
}

#[test]
fn a_selected_mark_gives_its_own_size_and_colour_to_the_controls() {
    // (a strong blur, selected while the size stood at 1, became a weak one at the first
    // step of the wheel)
    let mut o = ov();
    take(&mut o, Tool::Hide, 1);
    for _ in 0..30 {
        o.wheel(true);
    }
    drag(&mut o, (450, 300), (700, 450));
    assert!(matches!(o.marks[0], Mark::Pixel { k, .. } if k == 6.0));
    take(&mut o, Tool::Arrow, 0);
    for _ in 0..40 {
        o.wheel(false);
    }
    assert_eq!(o.width, 1.0);
    take(&mut o, Tool::Hide, 1);
    click(&mut o, 575, 375);
    assert_eq!(o.selected, Some(0));
    assert_eq!(o.width, 30.0);
    o.wheel(false);
    assert!(matches!(o.marks[0], Mark::Pixel { k, .. } if (k - 5.8).abs() < 0.001));
}

#[test]
fn a_selected_arrow_gives_its_colour_to_the_next_one() {
    let mut o = ov();
    take(&mut o, Tool::Arrow, 0);
    press(&mut o, Btn::Color(2));
    drag(&mut o, (450, 300), (700, 450));
    // (the arrow just drawn is selected: let go of it, or the next colour would be its own)
    o.selected = None;
    press(&mut o, Btn::Color(0));
    drag(&mut o, (850, 500), (1050, 600));
    let g = grip(&o, 0);
    click(&mut o, g.0, g.1);
    assert_eq!(o.color, COLORS[2]);
    assert!(matches!(o.marks[1], Mark::Arrow(a) if a.color == COLORS[0]));
}

#[test]
fn taking_a_tool_lets_go_of_the_selected_mark() {
    // (the size then chosen for the pen changed the blur drawn before it)
    let mut o = ov();
    make(&mut o, Tool::Hide, 0);
    assert_eq!(o.selected, Some(0));
    press(&mut o, Btn::Tool(Tool::Pen));
    assert!(o.selected.is_none());
    for _ in 0..10 {
        o.wheel(true);
    }
    assert!(matches!(o.marks[0], Mark::Blur { k, .. } if k == 1.0));
}

#[test]
fn the_size_of_a_mark_is_the_setting_that_made_it() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        for size in [1.0, 5.0, 12.0, 30.0] {
            let mut marks = vec![
                Mark::Arrow(Arrow::new(0.0, 0.0, 9.0, 9.0, 0, 1.0)),
                Mark::Rect { l: 0.0, t: 0.0, r: 9.0, b: 9.0, color: 0, width: 1.0 },
                Mark::Pen { pts: vec![(0.0, 0.0), (9.0, 9.0)], color: 0, width: 1.0, marker: true },
                Mark::Text { x: 0.0, y: 0.0, text: "a".into(), color: 0, px: 1.0 },
                Mark::Step { x: 0.0, y: 0.0, n: 1, color: 0, r: 1.0 },
                Mark::Blur { l: 0.0, t: 0.0, r: 9.0, b: 9.0, k: 1.0 },
                Mark::Pixel { l: 0.0, t: 0.0, r: 9.0, b: 9.0, k: 1.0 },
            ];
            for m in marks.iter_mut() {
                m.set_size(size, scale);
                let back = m.size(scale).unwrap();
                assert!((back - size).abs() < 0.6, "size {size} at {scale} came back as {back}");
            }
        }
    }
    assert!(Mark::Spot { l: 0.0, t: 0.0, r: 9.0, b: 9.0 }.size(1.0).is_none());
    assert!(Mark::Blur { l: 0.0, t: 0.0, r: 9.0, b: 9.0, k: 1.0 }.color().is_none());
    assert_eq!(Mark::Step { x: 0.0, y: 0.0, n: 1, color: 0x123456, r: 9.0 }.color(), Some(0x123456));
}

#[test]
fn the_menus_copy_copies_the_words_when_words_are_read() {
    let mut o = ov();
    o.set_words(words());
    o.rbutton_up(700, 400);
    let r = o.menu_layout().unwrap().1.into_iter().find(|(m, _)| *m == Mi::Copy).unwrap().1;
    assert!(click(&mut o, (r.l + r.r) / 2, (r.t + r.b) / 2) == Action::TextPicked);
    assert_eq!(o.picked, "Skyshot reads these words");
}

#[test]
fn recording_asked_for_twice_from_the_menu_goes_on() {
    for mi in [Mi::Record, Mi::Gif, Mi::Scroll] {
        let mut o = ov();
        make(&mut o, Tool::Step, 0);
        let pick = |o: &mut Overlay| {
            o.rbutton_up(700, 300);
            let r = o.menu_layout().unwrap().1.into_iter().find(|(m, _)| *m == mi).unwrap().1;
            click(o, (r.l + r.r) / 2, (r.t + r.b) / 2)
        };
        assert!(pick(&mut o) == Action::None);
        assert!(o.warned.is_some());
        assert!(pick(&mut o) != Action::None, "asked for a second time it must go on");
    }
}

#[test]
fn with_shift_an_arrow_keeps_its_angle_at_the_edge_of_the_selection() {
    let s = R { l: 200, t: 150, r: 800, b: 500 };
    for to in [(800, 455), (1500, 900), (760, 100), (100, 420)] {
        let mut o = overlay_at(1.0);
        select(&mut o, s);
        take(&mut o, Tool::Arrow, 0);
        o.shift = true;
        drag(&mut o, (700, 300), to);
        let Mark::Arrow(a) = o.marks[0] else { panic!() };
        let (dx, dy) = ((a.x2 - a.x1).abs(), (a.y2 - a.y1).abs());
        assert!(dx < 0.01 || dy < 0.01 || (dx - dy).abs() < 0.01, "the arrow to {to:?} left its angle: {dx} by {dy}");
        assert!(a.x2 >= 199.99 && a.x2 <= 800.01 && a.y2 >= 149.99 && a.y2 <= 500.01);
    }
}

#[test]
fn on_a_narrow_screen_at_200_percent_the_whole_toolbar_is_on_the_screen() {
    let screen = R { l: 0, t: 0, r: 1080, b: 1920 };
    let shot = Shot { x: 0, y: 0, w: 1080, h: 1920, px: vec![90; 1080 * 1920 * 4] };
    for sel in [R { l: 200, t: 400, r: 800, b: 900 }, R { l: 0, t: 0, r: 500, b: 400 }, R { l: 600, t: 1500, r: 1080, b: 1920 }] {
        let mut o = Overlay::new(Shot { x: 0, y: 0, w: 1080, h: 1920, px: shot.px.clone() }, 2.0, false, None, Vec::new(), vec![screen], COLORS[0], 5.0);
        select(&mut o, sel);
        let bar = o.layout().unwrap();
        assert!(inside(bar.rect, screen), "{:?}", bar.rect);
        assert!(bar.items.iter().all(|(_, r)| inside(*r, screen)), "a button is off the screen");
        press(&mut o, Btn::Tool(Tool::Shape));
        assert!(inside(o.row_layout().unwrap().rect, screen));
    }
}

#[test]
fn the_size_label_keeps_clear_of_a_toolbar_above_the_selection() {
    for scale in [1.0, 1.5, 2.0] {
        for sel in [R { l: 0, t: 570, r: 720, b: 1000 }, R { l: 880, t: 570, r: 1600, b: 1000 }, R { l: 300, t: 600, r: 1100, b: 1000 }] {
            let mut o = overlay_at(scale);
            select(&mut o, sel);
            let (bar, label) = (o.layout().unwrap().rect, o.label_rect(sel).0);
            assert!(apart(bar, label), "the toolbar lies over the size label at {scale}");
            assert!(inside(label, SCREEN));
        }
    }
}

#[test]
fn a_new_callout_near_the_edge_keeps_its_bubble_in_the_selection() {
    for at in [(SEL.r - 15, 400), (SEL.r - 15, SEL.t + 10), (500, SEL.t + 10), (SEL.l + 8, SEL.b - 8), (SEL.r - 8, SEL.b - 8)] {
        for text in ["Check the date", "A longer sentence that needs room to be read in full"] {
            let mut o = ov();
            take(&mut o, Tool::Text, 1);
            click(&mut o, at.0, at.1);
            type_text(&mut o, text);
            frame(&o);
            o.key_down(Key::Enter, false, false);
            let Mark::Callout { x, y, text, px, dx, dy, .. } = o.marks[0].clone() else { panic!() };
            let (l, t, w, h, _) = callout_box(x, y, &text, px);
            let (l, t) = (l + dx, t + dy);
            assert!(l >= SEL.l as f32 && l + w <= SEL.r as f32 && t >= SEL.t as f32 && t + h <= SEL.b as f32, "the bubble of a callout at {at:?} is out of the selection: {l} {t} {w} {h}");
            assert_eq!((x, y), (at.0 as f32, at.1 as f32));
        }
    }
}

#[test]
fn a_callout_in_the_middle_keeps_its_own_place() {
    let mut o = ov();
    make(&mut o, Tool::Text, 1);
    assert!(matches!(o.marks[0], Mark::Callout { dx, dy, .. } if (dx, dy) == (0.0, 0.0)));
}

#[test]
fn a_long_line_is_cut_to_fit_quickly_and_ends_with_an_ellipsis() {
    use crate::text::Font;
    let long = "A sample shipment is ready for the warehouse. ".repeat(100);
    let started = std::time::Instant::now();
    let cut = crate::ui::panel::fit_end(&long, 160.0, Font::Small, 1.0);
    // (generous: the test may share the computer with many others. Trying every length, as
    // it used to, takes far longer than this for a line of this length.)
    assert!(started.elapsed().as_millis() < 3000, "fitting a long line took {} ms", started.elapsed().as_millis());
    assert!(cut.ends_with('…') && cut.starts_with("A sample"));
    assert!(crate::text::measure(&cut, Font::Small, 1.0).0 <= 160);
    // (and no shorter than it has to be)
    let more: String = long.chars().take(cut.chars().count() + 2).collect::<String>() + "…";
    assert!(crate::text::measure(&more, Font::Small, 1.0).0 > 160);
    assert_eq!(crate::ui::panel::fit_end("short", 160.0, Font::Small, 1.0), "short");
    assert_eq!(crate::ui::panel::fit_end("", 160.0, Font::Small, 1.0), "");
    assert_eq!(crate::ui::panel::fit_end(&long, 0.0, Font::Small, 1.0), "");
}

#[test]
fn a_path_is_cut_at_its_start_to_fit() {
    let path = "C:\\Folder\\Another folder\\And one more\\Pictures\\Screenshots";
    let cut = crate::ui::panel::fit(path, 120.0, 1.0);
    assert!(cut.starts_with('…') && cut.ends_with("Screenshots"));
    assert!(crate::text::measure(&cut, crate::text::Font::Small, 1.0).0 <= 120);
    assert_eq!(crate::ui::panel::fit("C:\\A", 500.0, 1.0), "C:\\A");
}

#[test]
fn a_large_blur_is_drawn_fast_enough_to_drag_over_it() {
    let mut o = overlay_at(1.0);
    select(&mut o, R { l: 100, t: 100, r: 1500, b: 900 });
    o.marks.push(Mark::Blur { l: 160.0, t: 140.0, r: 1440.0, b: 860.0, k: 1.0 });
    quiet(&mut o);
    frame(&o);
    let started = std::time::Instant::now();
    for _ in 0..5 {
        frame(&o);
    }
    let each = started.elapsed().as_millis() / 5;
    // (generous, for a busy computer; at full size, as it used to be, it is many times this)
    assert!(each < 1500, "a frame with a large blur took {each} ms");
}

#[test]
fn another_scaling_sizes_the_toolbar_and_leaves_the_marks() {
    let mut o = ov();
    make(&mut o, Tool::Shape, 0);
    let marks = o.marks.clone();
    assert!(!marks.is_empty());
    let before = o.layout().expect("a toolbar").rect;
    o.take_inval();
    o.set_scale(2.0);
    let after = o.layout().expect("a toolbar").rect;
    assert!(after.w() > before.w() * 3 / 2 || after.h() > before.h() * 3 / 2, "{before:?} then {after:?}");
    assert!(o.marks == marks);
    // (everything is painted again)
    assert_eq!(o.take_inval(), Some(o.bounds()));
    // (the same scaling again asks for nothing, and a senseless one is not taken)
    o.set_scale(2.0);
    assert_eq!(o.take_inval(), None);
    o.set_scale(0.0);
    o.set_scale(f32::NAN);
    assert_eq!(o.scale, 2.0);
}

#[test]
fn undo_does_not_reach_into_the_selection_before() {
    let mut o = ov();
    make(&mut o, Tool::Hide, 0);
    assert_eq!(o.marks.len(), 1);
    // (the blur is deleted, then another area is selected)
    o.selected = Some(0);
    o.key_down(Key::Delete, false, false);
    assert!(o.marks.is_empty());
    assert!(o.can_undo());
    o.tool = Tool::None;
    // (begun outside the old one, and lying partly over it)
    let other = R { l: SEL.l - 100, t: SEL.t - 100, r: SEL.l + 300, b: SEL.t + 200 };
    select(&mut o, other);
    assert_eq!(o.sel, Some(other));
    // (nothing of the old selection comes back, into the picture or under the pointer)
    assert!(!o.can_undo());
    o.key_down(Key::Letter(b'Z'), true, false);
    assert!(o.marks.is_empty());
    let clean = output::crop(&o.shot, other.l, other.t, other.r, other.b, &[]).unwrap();
    let copied = output::crop(&o.shot, other.l, other.t, other.r, other.b, &o.marks).unwrap();
    assert!(clean.px == copied.px);
}

#[test]
fn a_step_up_never_weakens_a_blur_after_the_scaling_changed() {
    for (from, to) in [(2.0f32, 1.0f32), (1.0, 2.0), (1.5, 1.0), (1.0, 1.25), (2.0, 1.25)] {
        let mut o = overlay_at(from);
        select(&mut o, SEL);
        make(&mut o, Tool::Hide, 0);
        o.selected = Some(0);
        let strength = |o: &Overlay| match &o.marks[0] {
            Mark::Blur { k, .. } => *k,
            _ => panic!("not a blur"),
        };
        let before = strength(&o);
        o.set_scale(to);
        assert!(strength(&o) == before, "the scaling alone changed the blur");
        // (the wheel up, a few steps: stronger or the same, never weaker)
        let mut last = before;
        for _ in 0..4 {
            o.set_size(o.width + 1.0);
            let now = strength(&o);
            assert!(now >= last - 0.0001, "{from} to {to}: {last} became {now}");
            last = now;
        }
        // (and down makes it weaker, as asked)
        o.set_size(1.0);
        assert!(strength(&o) <= last);
    }
}

#[test]
fn the_size_label_of_a_thin_selection_at_the_bottom_stays_on_the_screen() {
    let mut o = overlay_at(1.0);
    select(&mut o, R { l: 100, t: SCREEN.b - 9, r: 700, b: SCREEN.b - 1 });
    let s = o.sel.expect("a selection");
    let (r, _) = o.label_rect(s);
    assert!(r.t >= SCREEN.t && r.b <= SCREEN.b && r.l >= SCREEN.l && r.r <= SCREEN.r, "{r:?}");
}

#[test]
fn a_blur_stronger_than_the_slider_can_say_still_goes_up_and_down_by_steps() {
    for hide in [0u8, 1] {
        let mut o = overlay_at(2.0);
        select(&mut o, SEL);
        take(&mut o, Tool::Hide, hide);
        o.set_size(SIZE_MAX);
        make(&mut o, Tool::Hide, hide);
        o.selected = Some(0);
        let strength = |o: &Overlay| match &o.marks[0] {
            Mark::Blur { k, .. } | Mark::Pixel { k, .. } => *k,
            _ => panic!("not a hiding mark"),
        };
        let strong = strength(&o);
        assert!((strong - 12.0).abs() < 0.01, "{strong}");
        // (on a screen at 100 % the slider's largest is half of that)
        o.set_scale(1.0);
        assert!(strength(&o) == strong);
        o.set_size(o.width + 1.0);
        let up = strength(&o);
        assert!(up > strong, "a step up made {strong} into {up}");
        o.set_size(o.width - 1.0);
        o.set_size(o.width - 1.0);
        let down = strength(&o);
        assert!(down < strong && down > strong - 1.0, "two steps down made {up} into {down}");
        // (and the copied picture hides at least as much as before the step up)
        o.set_size(o.width + 1.0);
        assert!((strength(&o) - strong).abs() < 0.01);
    }
}

#[test]
fn below_the_sliders_largest_a_step_changes_the_size_strictly() {
    let mut o = ov();
    make(&mut o, Tool::Hide, 0);
    o.selected = Some(0);
    let strength = |o: &Overlay| match &o.marks[0] {
        Mark::Blur { k, .. } => *k,
        _ => panic!("not a blur"),
    };
    let mut last = strength(&o);
    for _ in 0..5 {
        o.set_size(o.width + 1.0);
        assert!(strength(&o) > last);
        last = strength(&o);
    }
    for _ in 0..5 {
        o.set_size(o.width - 1.0);
        assert!(strength(&o) < last);
        last = strength(&o);
    }
}

/// An area dragged with the middle button.
fn mdrag(o: &mut Overlay, a: (i32, i32), b: (i32, i32)) -> Action {
    o.mouse_move(a.0, a.1);
    o.mbutton_down(a.0, a.1);
    o.mouse_move((a.0 + b.0) / 2, (a.1 + b.1) / 2);
    o.mouse_move(b.0, b.1);
    o.mbutton_up(b.0, b.1)
}

#[test]
fn an_area_dragged_with_the_middle_button_is_copied_at_once() {
    let mut o = overlay_at(1.0);
    assert!(mdrag(&mut o, (300, 200), (700, 500)) == Action::Copy);
    assert!(o.sel == Some(R { l: 300, t: 200, r: 700, b: 500 }));
    assert!(matches!(o.drag, Drag::None));
    // (dragged backwards: the same area)
    let mut o = overlay_at(1.0);
    assert!(mdrag(&mut o, (700, 500), (300, 200)) == Action::Copy);
    assert!(o.sel == Some(R { l: 300, t: 200, r: 700, b: 500 }));
}

#[test]
fn an_area_dragged_with_ctrl_held_is_copied_at_once() {
    let mut o = overlay_at(1.0);
    o.cmd = true;
    assert!(drag(&mut o, (300, 200), (700, 500)) == Action::Copy);
    assert!(o.sel == Some(R { l: 300, t: 200, r: 700, b: 500 }));
    // (without it the area is only selected)
    let mut o = overlay_at(1.0);
    assert!(drag(&mut o, (300, 200), (700, 500)) == Action::None);
}

#[test]
fn a_quick_area_replaces_a_selection_with_nothing_drawn_on_it() {
    // (also begun inside the selection, where the left button would move it)
    let mut o = ov();
    assert!(mdrag(&mut o, (400, 300), (600, 450)) == Action::Copy);
    assert!(o.sel == Some(R { l: 400, t: 300, r: 600, b: 450 }));
}

#[test]
fn a_quick_area_never_throws_marks_away() {
    let mut o = ov();
    o.tool = Tool::Arrow;
    drag(&mut o, (300, 250), (500, 400));
    assert!(o.marks.len() == 1);
    assert!(mdrag(&mut o, (20, 20), (150, 120)) == Action::None);
    assert!(o.sel == Some(SEL) && o.marks.len() == 1);
    // (with Ctrl held the left button does what it always does: here it draws)
    o.cmd = true;
    assert!(drag(&mut o, (600, 250), (800, 400)) == Action::None);
    assert!(o.sel == Some(SEL) && o.marks.len() == 2);
}

#[test]
fn a_middle_press_that_drags_nothing_keeps_the_selection() {
    let mut o = ov();
    o.mouse_move(50, 50);
    o.mbutton_down(50, 50);
    assert!(o.mbutton_up(50, 50) == Action::None);
    assert!(o.sel == Some(SEL));
    assert!(matches!(o.drag, Drag::None));
}

#[test]
fn a_middle_press_on_a_window_copies_that_window() {
    let win = R { l: 100, t: 100, r: 900, b: 700 };
    let mut o = Overlay::new(shot(), 1.0, false, None, vec![win], vec![SCREEN], COLORS[0], 5.0);
    o.mouse_move(400, 300);
    o.mbutton_down(400, 300);
    assert!(o.mbutton_up(400, 300) == Action::Copy);
    assert!(o.sel == Some(win));
    // (beside every window: nothing is selected and nothing copied)
    let mut o = Overlay::new(shot(), 1.0, false, None, vec![win], vec![SCREEN], COLORS[0], 5.0);
    o.mouse_move(1200, 900);
    o.mbutton_down(1200, 900);
    assert!(o.mbutton_up(1200, 900) == Action::None);
    assert!(o.sel.is_none());
}

#[test]
fn a_quick_area_is_not_begun_on_the_toolbar_a_menu_or_text() {
    // (on the toolbar)
    let mut o = ov();
    let bar = o.layout().unwrap().rect;
    let (bx, by) = ((bar.l + bar.r) / 2, (bar.t + bar.b) / 2);
    o.mbutton_down(bx, by);
    assert!(o.mbutton_up(bx, by) == Action::None);
    assert!(o.sel == Some(SEL));
    // (with the menu open)
    let mut o = ov();
    o.rbutton_up(400, 300);
    assert!(mdrag(&mut o, (20, 20), (150, 120)) == Action::None);
    assert!(o.sel == Some(SEL));
    // (an overlay opened to copy text, and one opened to record)
    let mut o = overlay_at(1.0);
    o.text = true;
    assert!(mdrag(&mut o, (300, 200), (700, 500)) == Action::None);
    assert!(o.sel.is_none());
    let mut o = Overlay::new(shot(), 1.0, true, None, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
    assert!(mdrag(&mut o, (300, 200), (700, 500)) == Action::None);
    assert!(o.sel.is_none());
}

#[test]
fn a_middle_button_let_go_with_nothing_begun_does_nothing() {
    // (the left button is dragging a new area: the middle one neither begins nor ends it)
    let mut o = overlay_at(1.0);
    o.lbutton_down(300, 200);
    o.mouse_move(500, 400);
    o.mbutton_down(500, 400);
    assert!(o.mbutton_up(500, 400) == Action::None);
    assert!(matches!(o.drag, Drag::New { .. }));
    assert!(o.lbutton_up(700, 500) == Action::None);
    assert!(o.sel == Some(R { l: 300, t: 200, r: 700, b: 500 }));
}

#[test]
fn a_thin_area_dragged_to_be_copied_is_that_area_and_not_the_window() {
    let win = R { l: 100, t: 100, r: 900, b: 700 };
    for (a, b) in [((300, 300), (650, 302)), ((300, 300), (302, 650))] {
        let mut o = Overlay::new(shot(), 1.0, false, None, vec![win], vec![SCREEN], COLORS[0], 5.0);
        assert!(mdrag(&mut o, a, b) == Action::Copy);
        assert!(o.sel == Some(R { l: a.0, t: a.1, r: b.0, b: b.1 }), "the window was taken for a drag to {b:?}");
    }
    // (a drag along one line outlines nothing: nothing is copied, and no window is taken)
    let mut o = Overlay::new(shot(), 1.0, false, None, vec![win], vec![SCREEN], COLORS[0], 5.0);
    assert!(mdrag(&mut o, (300, 300), (650, 300)) == Action::None);
    assert!(o.sel.is_none());
}

#[test]
fn a_middle_click_leaves_undo_as_it_was() {
    let mut o = ov();
    o.tool = Tool::Hide;
    drag(&mut o, (300, 250), (500, 400));
    assert!(o.marks.len() == 1);
    o.key_down(Key::Delete, false, false);
    assert!(o.marks.is_empty() && o.can_undo());
    o.mouse_move(600, 300);
    o.mbutton_down(600, 300);
    assert!(o.mbutton_up(600, 300) == Action::None);
    assert!(o.sel == Some(SEL) && o.can_undo());
    o.key_down(Key::Letter(b'Z'), true, false);
    assert!(o.marks.len() == 1, "the deleted mark did not come back");
}

#[test]
fn the_other_button_is_not_heard_while_an_area_is_dragged_to_be_copied() {
    // (begun with Ctrl and the left button: a tap of the middle one ends nothing)
    let mut o = overlay_at(1.0);
    o.cmd = true;
    o.lbutton_down(300, 200);
    o.mouse_move(500, 350);
    o.mbutton_down(500, 350);
    assert!(o.mbutton_up(500, 350) == Action::None);
    assert!(matches!(o.drag, Drag::New { .. }));
    o.mouse_move(700, 500);
    assert!(o.lbutton_up(700, 500) == Action::Copy);
    assert!(o.sel == Some(R { l: 300, t: 200, r: 700, b: 500 }));
    // (begun with the middle button: a tap of the left one ends nothing)
    let mut o = overlay_at(1.0);
    o.mbutton_down(300, 200);
    o.mouse_move(500, 350);
    o.lbutton_down(500, 350);
    assert!(o.lbutton_up(500, 350) == Action::None);
    assert!(matches!(o.drag, Drag::New { .. }));
    o.mouse_move(700, 500);
    assert!(o.mbutton_up(700, 500) == Action::Copy);
    assert!(o.sel == Some(R { l: 300, t: 200, r: 700, b: 500 }));
}

#[test]
fn a_step_up_never_makes_a_mark_just_beyond_the_slider_smaller() {
    // (drawn at 200 %, now on a screen at 125 %: its size is a fraction above the largest)
    let mut o = overlay_at(2.0);
    select(&mut o, SEL);
    o.tool = Tool::Hide;
    o.vars[Tool::Hide.idx()] = 1;
    o.set_size(19.0);
    drag(&mut o, (300, 250), (700, 500));
    let i = o.selected.expect("the mark drawn is selected");
    o.set_scale(1.25);
    let own = o.marks[i].size(o.scale).expect("a size");
    assert!(own > SIZE_MAX && own < SIZE_MAX + 0.5, "the case is not the one meant: {own}");
    o.wheel(true);
    let after = o.marks[i].size(o.scale).unwrap();
    assert!(after > own, "a step up took it from {own} to {after}");
    o.wheel(false);
    o.wheel(false);
    assert!(o.marks[i].size(o.scale).unwrap() < own);
}

#[test]
fn a_drag_whose_end_never_arrives_leaves_no_stale_start() {
    // (an area dragged to be copied: given up, and the next one starts where it starts)
    let mut o = overlay_at(1.0);
    o.mbutton_down(100, 100);
    o.mouse_move(300, 250);
    o.drag_lost();
    assert!(o.sel.is_none() && matches!(o.drag, Drag::None));
    assert!(mdrag(&mut o, (500, 400), (540, 440)) == Action::Copy);
    assert!(o.sel == Some(R { l: 500, t: 400, r: 540, b: 440 }));
    // (an arrow being drawn: kept as far as it got)
    let mut o = ov();
    o.tool = Tool::Arrow;
    o.lbutton_down(300, 250);
    o.mouse_move(500, 400);
    o.drag_lost();
    assert!(o.marks.len() == 1 && matches!(o.drag, Drag::None));
    assert!(o.lbutton_up(700, 500) == Action::None);
    assert!(o.marks.len() == 1);
}

#[test]
fn ctrl_p_prints_and_with_shift_it_saves_a_pdf() {
    // (where the system does not print yet, Ctrl+P saves a PDF as before and there is no button)
    if !crate::ui::print::PRINTS {
        let mut o = ov();
        assert!(o.key_down(Key::Letter(b'P'), true, false) == Action::SavePdf);
        assert!(!o.layout().unwrap().items.iter().any(|(b, _)| *b == Btn::Print));
        assert!(!o.menu_enabled(Mi::Print));
        return;
    }
    let mut o = ov();
    assert!(o.click(Btn::Print) == Action::Print && o.menu_enabled(Mi::Print));
    let mut o = ov();
    assert!(o.key_down(Key::Letter(b'P'), true, false) == Action::Print);
    let mut o = ov();
    assert!(o.key_down(Key::Letter(b'P'), true, true) == Action::SavePdf);
    // (without Ctrl the letter does neither)
    let mut o = ov();
    assert!(o.key_down(Key::Letter(b'P'), false, false) == Action::None);
    // (the toolbar has Print right after Save, and the menu too)
    let o = ov();
    let bar = o.layout().unwrap();
    let at = |b: Btn| bar.items.iter().position(|(x, _)| *x == b).expect("on the toolbar");
    assert_eq!(at(Btn::Print), at(Btn::Save) + 1);
    assert_eq!(at(Btn::Pdf), at(Btn::Print) + 1);
    let mi = |m: Mi| MENU.iter().position(|(x, _, _)| *x == m).unwrap();
    assert_eq!(mi(Mi::Print), mi(Mi::Save) + 1);
    assert!(Btn::Print.tip().contains("Ctrl+P") && Btn::Pdf.tip().contains("Ctrl+Shift+P"));
}

#[test]
fn the_keys_listed_for_a_capture_are_the_keys_that_work() {
    let keys = capture_keys();
    // (every letter listed once)
    let letters: Vec<&str> = keys.iter().map(|(_, k)| *k).collect();
    assert_eq!(letters.iter().collect::<std::collections::HashSet<_>>().len(), letters.len());
    for (name, k) in &keys {
        let Some(c) = k.strip_prefix("Ctrl+Shift+").or_else(|| k.strip_prefix("Ctrl+")).filter(|c| c.len() == 1) else { continue };
        let want = match *name {
            "Copy" => Action::Copy,
            "Save" => Action::Save,
            "Print" => Action::Print,
            "PDF" => Action::SavePdf,
            "Copy text" => Action::Ocr,
            "Pin" => Action::Pin,
            "Whole page" => Action::Scroll,
            "Record video" => Action::Record,
            "Record GIF" => Action::Gif,
            _ => continue,
        };
        let mut o = ov();
        assert!(o.key_down(Key::Letter(c.as_bytes()[0]), true, k.contains("Shift")) == want, "{name}: {k}");
    }
    assert_eq!(keys.iter().any(|(n, _)| *n == "Print"), crate::ui::print::PRINTS);
}

#[test]
fn private_details_are_blurred_as_one_change_that_undo_takes_back() {
    use crate::ui::words::Word;
    let mut o = ov();
    let w = |x: f32, y: f32, t: &str| Word { x, y, w: t.len() as f32 * 9.0, h: 16.0, text: t.to_string() };
    let words = vec![w(20.0, 30.0, "Mail:"), w(80.0, 30.0, "ana@primjer.ba"), w(20.0, 60.0, "Tel"), w(60.0, 60.0, "+387"), w(110.0, 60.0, "61"), w(140.0, 60.0, "123"), w(180.0, 60.0, "456"), w(20.0, 90.0, "Nothing")];
    assert_eq!(o.hide_private(&words), 2);
    assert_eq!(o.marks.len(), 2);
    // (where the words are on the screen: the selection's corner plus their place, a little wider)
    match &o.marks[0] {
        Mark::Blur { l, t, r, b, .. } => {
            assert!(*l < (SEL.l + 80) as f32 && *l > (SEL.l + 70) as f32, "{l}");
            assert!(*t < (SEL.t + 30) as f32 && *b > (SEL.t + 46) as f32);
            assert!(*r > (SEL.l + 80) as f32 + 14.0 * 9.0);
        }
        _ => panic!("not a blur"),
    }
    // (asked again, nothing is laid twice)
    assert_eq!(o.hide_private(&words), 0);
    assert_eq!(o.marks.len(), 2);
    // (one undo takes both away)
    o.key_down(Key::Letter(b'Z'), true, false);
    assert!(o.marks.is_empty());
    // (nothing private: nothing changes, and undo has nothing new)
    let mut o = ov();
    assert_eq!(o.hide_private(&[w(10.0, 10.0, "hello")]), 0);
    assert!(o.marks.is_empty() && !o.can_undo());
    // (the key and the button ask for it where the system has it)
    let mut o = ov();
    let want = if crate::ui::private::FINDS { Action::Private } else { Action::None };
    assert!(o.key_down(Key::Letter(b'H'), true, false) == want);
    assert_eq!(o.layout().unwrap().items.iter().any(|(b, _)| *b == Btn::Private), crate::ui::private::FINDS);
}

#[test]
fn the_same_button_shows_hidden_private_details_again() {
    use crate::ui::words::Word;
    let w = |x: f32, y: f32, t: &str| Word { x, y, w: t.len() as f32 * 9.0, h: 16.0, text: t.to_string() };
    let words = vec![w(20.0, 30.0, "Mail:"), w(80.0, 30.0, "ana@example.com"), w(20.0, 60.0, "Card"), w(70.0, 60.0, "4111"), w(110.0, 60.0, "1111"), w(150.0, 60.0, "1111"), w(190.0, 60.0, "1111")];
    let mut o = ov();
    assert!(!o.private_hidden());
    assert!(o.tip(Btn::Private).starts_with("Hide"));
    // (a blur of the user's own stays when the details are shown again)
    o.marks.push(Mark::Blur { l: 300.0, t: 300.0, r: 340.0, b: 320.0, k: 4.0 });
    assert_eq!(o.hide_private(&words), 2);
    assert!(o.private_hidden());
    assert!(o.tip(Btn::Private).starts_with("Show"));
    // (with them hidden, Ctrl+H shows them again here: nothing is read again)
    assert!(o.key_down(Key::Letter(b'H'), true, false) == Action::None);
    assert!(!o.private_hidden());
    assert_eq!(o.marks.len(), 1);
    assert!(matches!(o.marks[0], Mark::Blur { l, .. } if l == 300.0));
    assert!(o.tip(Btn::Private).starts_with("Hide"));
    // (showing them is one change: undo hides them again)
    o.key_down(Key::Letter(b'Z'), true, false);
    assert!(o.private_hidden() && o.marks.len() == 3);
    // (the menu's row does the same)
    assert!(o.menu_pick(Mi::Private) == Action::None);
    assert!(!o.private_hidden() && o.marks.len() == 1);
    // (and then it asks for them to be found again)
    let want = if crate::ui::private::FINDS { Action::Private } else { Action::None };
    assert!(o.menu_pick(Mi::Private) == want);
    // (undone back to before the hiding, the button hides again)
    let mut o = ov();
    assert_eq!(o.hide_private(&words), 2);
    o.key_down(Key::Letter(b'Z'), true, false);
    assert!(!o.private_hidden() && o.marks.is_empty());
}

/// An oval drawn by hand around (700, 400), 200 wide each way and 150 high, with Alt held.
fn lasso(o: &mut Overlay) {
    let pts: Vec<(i32, i32)> = (0..=72).map(|i| {
        let a = i as f32 / 72.0 * std::f32::consts::TAU;
        (700 + (200.0 * a.cos()).round() as i32, 400 + (150.0 * a.sin()).round() as i32)
    }).collect();
    o.alt = true;
    o.mouse_move(pts[0].0, pts[0].1);
    o.lbutton_down(pts[0].0, pts[0].1);
    o.alt = false;
    for p in &pts[1..] {
        o.mouse_move(p.0, p.1);
    }
    let last = pts[pts.len() - 1];
    o.lbutton_up(last.0, last.1);
}

fn near(a: R, b: R, by: i32) -> bool {
    (a.l - b.l).abs() <= by && (a.t - b.t).abs() <= by && (a.r - b.r).abs() <= by && (a.b - b.b).abs() <= by
}

#[test]
fn an_area_drawn_by_hand_with_alt_is_taken_with_nothing_outside_its_outline() {
    let mut o = overlay_at(1.0);
    lasso(&mut o);
    assert!(o.shaped(), "no freeform area");
    let s = o.sel.unwrap();
    assert!(near(s, R { l: 500, t: 250, r: 900, b: 550 }, 4), "{:?}", (s.l, s.t, s.r, s.b));
    // (the toolbar comes, as for any selection)
    assert!(o.layout().is_some());
    let img = o.picture(true).unwrap();
    assert_eq!((img.w as i32, img.h as i32), (s.w(), s.h()));
    let at = |x: i32, y: i32| {
        let i = (((y - s.t) * s.w() + (x - s.l)) * 4) as usize;
        [img.px[i], img.px[i + 1], img.px[i + 2], img.px[i + 3]]
    };
    // The middle is the screen as it was; a corner of the rectangle around is see-through
    // white; and along the outline the edge is smooth.
    let sh = shot();
    let i = ((400 * SW + 700) * 4) as usize;
    assert_eq!(at(700, 400), [sh.px[i], sh.px[i + 1], sh.px[i + 2], 255]);
    assert_eq!(at(s.l, s.t), [255, 255, 255, 0]);
    assert_eq!(at(s.r - 1, s.b - 1), [255, 255, 255, 0]);
    assert!(img.px.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255), "a hard edge");
    // Laid on white, nothing is see-through and the corner is white.
    let flat = output::on_white(&img);
    assert!(flat.px.chunks_exact(4).all(|p| p[3] == 255));
    assert_eq!(&flat.px[..4], &[255, 255, 255, 255]);
    // On screen, outside the outline is dimmed as outside the frame, and the middle is not.
    let f = frame(&o);
    let px = |x: i32, y: i32| f[((y * SW + x) * 4) as usize];
    let dim = |x: i32, y: i32| ((sh.px[((y * SW + x) * 4) as usize] as u16 * 140) >> 8) as u8;
    // (away from the corner's handle)
    assert_eq!(px(s.l + 15, s.t + 15), dim(s.l + 15, s.t + 15));
    assert_eq!(px(700, 400), sh.px[i]);
}

#[test]
fn an_area_drawn_by_hand_moves_and_resizes_with_its_outline() {
    let mut o = overlay_at(1.0);
    lasso(&mut o);
    let s = o.sel.unwrap();
    let shape = o.shape.clone().unwrap();
    let before = o.outline().unwrap();
    // Moved by its label: the same outline, 100 to the right and 50 down.
    let (lr, _) = o.label_rect(s);
    let g = ((lr.l + lr.r) / 2, (lr.t + lr.b) / 2);
    drag(&mut o, g, (g.0 + 100, g.1 + 50));
    let m = o.sel.unwrap();
    assert_eq!((m.l - s.l, m.t - s.t, m.w(), m.h()), (100, 50, s.w(), s.h()));
    assert_eq!(o.shape.as_ref().unwrap(), &shape);
    for (a, b) in before.iter().zip(o.outline().unwrap()) {
        assert!((b.0 - a.0 - 100.0).abs() < 0.01 && (b.1 - a.1 - 50.0).abs() < 0.01);
    }
    // Made wider by its right edge: the outline is stretched with it, and still the one shape.
    let y = (m.t + m.b) / 2;
    drag(&mut o, (m.r, y), (m.r + 200, y));
    let r = o.sel.unwrap();
    assert_eq!((r.l, r.w(), r.h()), (m.l, m.w() + 200, m.h()));
    assert_eq!(o.shape.as_ref().unwrap(), &shape);
    let xs: Vec<f32> = o.outline().unwrap().iter().map(|p| p.0).collect();
    let (lo, hi) = xs.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    assert!(hi - lo > (m.w() + 190) as f32, "{lo} {hi}");
    // Nudged with the arrow keys: it goes along too.
    o.key_down(Key::Left, false, false);
    assert_eq!(o.sel.unwrap().l, r.l - 1);
    assert!(o.shaped());
}

#[test]
fn a_new_rectangle_or_a_window_clicked_with_alt_is_no_freeform_area() {
    // A rectangle dragged after it, away from it: a plain rectangle again.
    let mut o = overlay_at(1.0);
    lasso(&mut o);
    drag(&mut o, (1300, 100), (1500, 300));
    assert_eq!(o.sel, Some(R { l: 1300, t: 100, r: 1500, b: 300 }));
    assert!(!o.shaped());
    // A click with Alt held (nothing drawn) takes the window under it, as a rectangle.
    let win = R { l: 300, t: 200, r: 900, b: 700 };
    let mut o = Overlay::new(shot(), 1.0, false, None, vec![win], vec![SCREEN], COLORS[0], 5.0);
    o.alt = true;
    click(&mut o, 400, 300);
    assert_eq!(o.sel, Some(win));
    assert!(!o.shaped());
    // Opened for a freeform area, a plain drag draws one; recording and copying text take a
    // rectangle even with Alt held.
    let mut f = overlay_at(1.0);
    f.free = true;
    lasso(&mut f);
    assert!(f.shaped());
    let mut v = Overlay::new(shot(), 1.0, true, None, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
    lasso(&mut v);
    assert!(!v.shaped());
    let mut t = overlay_at(1.0);
    t.text = true;
    lasso(&mut t);
    assert!(!t.shaped());
}

#[test]
fn a_freeform_area_is_saved_with_its_see_through_pixels_and_on_white_as_a_pdf() {
    let mut o = overlay_at(1.0);
    lasso(&mut o);
    let img = o.picture(true).unwrap();
    let png = output::encode_cut(&img, "png", true).unwrap();
    let reader = png::Decoder::new(std::io::Cursor::new(&png)).read_info().unwrap();
    assert_eq!(reader.info().color_type, png::ColorType::Rgba);
    // (read back as a picture, the see-through part is white)
    let back = output::decode_png(&png).unwrap();
    assert_eq!(&back.px[..4], &[255, 255, 255, 255]);
    // A rectangle is still saved as before, without an alpha channel.
    let plain = output::encode_cut(&img, "png", false).unwrap();
    let reader = png::Decoder::new(std::io::Cursor::new(&plain)).read_info().unwrap();
    assert_eq!(reader.info().color_type, png::ColorType::Rgb);
    let pdf = output::encode_cut(&img, "pdf", true).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
}

#[test]
fn the_line_of_an_area_drawn_by_hand_is_pulled_into_a_new_shape() {
    let mut o = overlay_at(1.0);
    lasso(&mut o);
    let s = o.sel.unwrap();
    let before = o.outline().unwrap();
    // Taken hold of at its rightmost point (900, 400) and pulled 120 to the right: that point
    // goes with the pointer, the ones beside it less, the far side of the oval not at all.
    let (i, _) = before.iter().enumerate().max_by(|a, b| a.1 .0.total_cmp(&b.1 .0)).unwrap();
    let grab = (before[i].0.round() as i32, before[i].1.round() as i32);
    assert!(o.line_at(grab.0, grab.1).is_some());
    o.mouse_move(grab.0, grab.1 + 30);
    assert!(matches!(o.cursor(), Cursor::Hand) || o.line_at(grab.0, grab.1 + 30).is_none());
    // (the middle of the right side is a round handle: there it resizes; a little above it,
    // where the line runs along the frame, the line is taken)
    let grab = (grab.0, grab.1 - 20);
    let (i, _) = nearest_on(&before, grab.0 as f32, grab.1 as f32).unwrap();
    o.mouse_move(grab.0, grab.1);
    assert!(matches!(o.cursor(), Cursor::Hand));
    drag(&mut o, grab, (grab.0 + 120, grab.1));
    let after = o.outline().unwrap();
    assert_eq!(after.len(), before.len());
    assert!((after[i].0 - before[i].0 - 120.0).abs() < 1.5, "{:?} {:?}", before[i], after[i]);
    let (j, _) = before.iter().enumerate().min_by(|a, b| a.1 .0.total_cmp(&b.1 .0)).unwrap();
    assert!((after[j].0 - before[j].0).abs() < 0.5 && (after[j].1 - before[j].1).abs() < 0.5);
    // Points a little along the line went part of the way, and none went the other way.
    let part = before.iter().zip(&after).filter(|(b, a)| a.0 - b.0 > 20.0 && a.0 - b.0 < 100.0).count();
    assert!(part >= 2, "{part}");
    assert!(before.iter().zip(&after).all(|(b, a)| a.0 >= b.0 - 0.01));
    // The selection grew to hold it, and it is still a freeform area.
    let r = o.sel.unwrap();
    assert!(o.shaped() && (r.r - s.r - 120).abs() <= 2 && r.l == s.l, "{:?}", (r.l, r.r));
    // Inside, away from the line, a drag still moves the whole area; with a tool on, the line
    // is not taken hold of.
    assert!(o.line_at(700, 400).is_none());
    o.tool = Tool::Arrow;
    let now = o.outline().unwrap();
    let p = (now[i].0.round() as i32, now[i].1.round() as i32);
    assert!(o.line_at(p.0, p.1).is_none());
}

#[test]
fn a_pull_bends_the_line_smoothly_and_reaches_only_so_far() {
    // A square of 400 points around (0, 0)..(100, 100), pulled at one corner.
    let mut sq: Vec<(f32, f32)> = Vec::new();
    for i in 0..100 {
        sq.push((i as f32, 0.0));
    }
    for i in 0..100 {
        sq.push((100.0, i as f32));
    }
    for i in 0..100 {
        sq.push((100.0 - i as f32, 100.0));
    }
    for i in 0..100 {
        sq.push((0.0, 100.0 - i as f32));
    }
    let p = pulled(&sq, 100, 40.0, 0.0, 20.0);
    assert_eq!(p[100], (140.0, 0.0));
    // half as much 20 along the line, either way round
    assert!((p[120].0 - 120.0).abs() < 0.6 && (p[80].0 - 100.0).abs() < 0.6, "{:?} {:?}", p[120], p[80]);
    // and nothing on the far side
    assert!((p[300].0 - sq[300].0).abs() < 1e-3 && p[300].1 == sq[300].1);
}

#[test]
fn with_shift_held_the_line_drawn_by_hand_runs_straight_between_corners() {
    let mut o = overlay_at(1.0);
    o.alt = true;
    o.mouse_move(300, 300);
    o.lbutton_down(300, 300);
    o.alt = false;
    // freehand down to (320, 500), then Shift: straight to (700, 520) however the mouse goes
    for y in (300..=500).step_by(20) {
        o.mouse_move(300 + (y - 300) / 10, y);
    }
    o.shift = true;
    for p in [(400, 600), (650, 380), (700, 520)] {
        o.mouse_move(p.0, p.1);
    }
    // Shift let go: freehand again, back up to near the start
    o.shift = false;
    o.mouse_move(700, 520);
    for p in [(690, 420), (600, 330), (450, 300), (310, 300)] {
        o.mouse_move(p.0, p.1);
    }
    o.lbutton_up(310, 300);
    assert!(o.shaped());
    let pts = o.outline().unwrap();
    // The straight piece from (320, 500) to (700, 520): every point near it lies on the line
    // between them (none of the mouse's way round by (400, 600) or (650, 380) is left).
    let on_line = |p: &(f32, f32)| {
        let (ax, ay, bx, by) = (320.0f32, 500.0f32, 700.0f32, 520.0f32);
        let t = ((p.0 - ax) * (bx - ax) + (p.1 - ay) * (by - ay)) / ((bx - ax).powi(2) + (by - ay).powi(2));
        (0.05..=0.95).contains(&t) && ((ax + t * (bx - ax) - p.0).hypot(ay + t * (by - ay) - p.1)) < 1.0
    };
    let n = pts.iter().filter(|p| on_line(p)).count();
    assert!(n >= 20, "only {n} points on the straight piece");
    assert!(pts.iter().all(|p| p.1 < 525.0), "the mouse's way below the line was kept");
    assert!(pts.iter().all(|p| !(p.0 > 600.0 && p.1 < 400.0 && p.1 > 395.0 && p.0 < 660.0)));
}

#[test]
fn a_freeform_area_keeps_its_see_through_on_a_pin_and_the_card() {
    let mut o = overlay_at(1.0);
    lasso(&mut o);
    let img = o.picture(true).unwrap();
    let pm = crate::ui::pin::prepare_clear(&img).unwrap();
    assert_eq!(pm.pixel(0, 0).unwrap().alpha(), 0);
    let (cx, cy) = (img.w / 2, img.h / 2);
    assert_eq!(pm.pixel(cx, cy).unwrap().alpha(), 255);
    // (the opaque way, as before, fills the corner)
    assert_eq!(crate::ui::pin::prepare(&img).unwrap().pixel(0, 0).unwrap().alpha(), 255);
    // Drawn pinned, nothing shows in the corner of its rectangle (no frame), and nothing
    // around it (no shadow); the corner is all but invisible, but the pointer over it is
    // over the pin, so its buttons and its grip there can be reached.
    let (pw, ph) = (img.w as i32, img.h as i32);
    let m = (crate::ui::pin::M * 1.0).round() as i32;
    let (lw, lh) = (pw + 2 * m, ph + 2 * m);
    let v = crate::ui::pin::View { pm: &pm, zoom: 1.0, over: false, hover: None, send: false };
    let mut buf = vec![0u8; (lw * lh * 4) as usize];
    crate::ui::pin::draw_with(&mut buf, lw, lh, 1.0, pw, ph, &v, true);
    let at = |x: i32, y: i32| buf[((y * lw + x) * 4 + 3) as usize];
    assert_eq!(at(m + 1, m + 1), crate::ui::pin::HOLD_ALPHA);
    assert_eq!(at(m + pw - 2, m + ph - 2), crate::ui::pin::HOLD_ALPHA);
    assert_eq!(at(m - 6, m + ph + 6), 0, "a shadow");
    assert_eq!(at(m - 2, m - 2), 0, "outside its rectangle");
    assert_eq!(at(m + pw / 2, m + ph / 2), 255);
    // The card's small picture is see-through there too.
    let small = crate::ui::thumb::small_of(&img, 1.0, true).unwrap();
    assert_eq!(small.pixel(0, 0).unwrap().alpha(), 0);
    // And a PNG sent to another computer comes back with it.
    let png = output::encode_png_clear(&img).unwrap();
    let (back, clear) = output::decode_png_clear(&png).unwrap();
    assert!(clear && back.px[3] == 0 && back.px == img.px);
    let (_, plain) = output::decode_png_clear(&output::encode_png(&img).unwrap()).unwrap();
    assert!(!plain);
}

#[test]
fn the_hide_tool_blurs_a_shape_drawn_by_hand_and_nothing_outside_it() {
    let mut o = ov();
    take(&mut o, Tool::Hide, 2);
    assert_eq!(o.vars[Tool::Hide.idx()], 2);
    // a triangle: (400, 250), (700, 550), (400, 550)
    o.mouse_move(400, 250);
    o.lbutton_down(400, 250);
    for i in 1..=30 {
        o.mouse_move(400 + i * 10, 250 + i * 10);
    }
    for i in 1..=30 {
        o.mouse_move(700 - i * 10, 550);
    }
    for i in 1..=29 {
        o.mouse_move(400, 550 - i * 10);
    }
    o.lbutton_up(400, 260);
    let m = o.marks.last().expect("no mark").clone();
    assert!(matches!(m, Mark::BlurShape { .. }), "not a blurred shape");
    let img = output::crop(&o.shot, SEL.l, SEL.t, SEL.r, SEL.b, &o.marks).unwrap();
    let plain = output::crop(&o.shot, SEL.l, SEL.t, SEL.r, SEL.b, &[]).unwrap();
    let px = |i: &output::Image, x: i32, y: i32| {
        let k = (((y - SEL.t) * SEL.w() + (x - SEL.l)) * 4) as usize;
        [i.px[k], i.px[k + 1], i.px[k + 2]]
    };
    // inside the triangle the picture changed; in its box but outside it (top right) not
    assert_ne!(px(&img, 450, 500), px(&plain, 450, 500));
    assert_eq!(px(&img, 650, 300), px(&plain, 650, 300));
    // It moves with its box, as the blur does.
    let before = m.bbox();
    let mut moved = m.clone();
    moved.translate(50.0, 20.0);
    assert_eq!(moved.bbox(), (before.0 + 50.0, before.1 + 20.0, before.2 + 50.0, before.3 + 20.0));
}

#[test]
fn a_freeform_area_can_have_a_line_or_a_sticker_edge() {
    let mut o = overlay_at(1.0);
    lasso(&mut o);
    let s = o.sel.unwrap();
    let img = o.picture(true).unwrap();
    let pts: Vec<(f32, f32)> = o.outline().unwrap().iter().map(|&(x, y)| (x - s.l as f32, y - s.t as f32)).collect();
    assert_eq!(output::with_edge(&img, &pts, 0, 1.0).px, img.px);
    let line = output::with_edge(&img, &pts, 1, 1.0);
    let m = (line.w - img.w) / 2;
    assert!(m >= 2 && line.h - img.h == 2 * m);
    // white along the outline (the rightmost point), see-through in the corner
    let (rx, ry) = pts.iter().fold((0.0f32, 0.0f32), |a, &p| if p.0 > a.0 { p } else { a });
    let k = (((ry.round() as u32 + m) * line.w + rx.round() as u32 + m) * 4) as usize;
    assert_eq!(&line.px[k..k + 4], &[255, 255, 255, 255]);
    assert_eq!(line.px[3], 0);
    // with a shadow: something under the shape's bottom, beyond the line
    let sticker = output::with_edge(&img, &pts, 2, 1.0);
    let m2 = (sticker.w - img.w) / 2;
    assert!(m2 > m);
    let (bx, by) = pts.iter().fold((0.0f32, 0.0f32), |a, &p| if p.1 > a.1 { p } else { a });
    let below = (((by.round() as u32 + m2 + 7) * sticker.w + bx.round() as u32 + m2) * 4 + 3) as usize;
    assert!(sticker.px[below] > 0 && sticker.px[below] < 255, "{}", sticker.px[below]);
    // The menu has the edge only for a freeform area.
    o.rbutton_up(700, 400);
    assert!(o.menu_layout().unwrap().1.iter().any(|(m, _)| *m == Mi::Edge));
    let mut r = ov();
    r.rbutton_up(700, 400);
    assert!(!r.menu_layout().unwrap().1.iter().any(|(m, _)| *m == Mi::Edge));
}

#[test]
fn a_line_drawn_by_hand_is_made_even_and_calm_and_keeps_its_corners() {
    // A shaky hand along y = 100: the pointer's whole pixels make steps up and down.
    let shaky: Vec<(f32, f32)> = (0..200).map(|x| (x as f32, 100.0 + if x % 2 == 0 { 1.0 } else { -1.0 })).collect();
    let calm = calm_line(&shaky, &[0], 2.0, false);
    assert!(calm.iter().skip(8).take(calm.len() - 16).all(|p| (p.1 - 100.0).abs() < 0.35), "still shaky");
    // evenly apart, and the ends kept
    for w in calm.windows(2) {
        let d = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
        assert!(d < 3.0, "a gap of {d}");
    }
    assert_eq!(calm[0], shaky[0]);
    assert_eq!(*calm.last().unwrap(), shaky[199]);
    // Closed: the way back to where it began is evened too, so it goes round with no long
    // straight jump and no point is a sharp corner.
    let ring: Vec<(f32, f32)> = (0..64).map(|i| {
        let a = i as f32 / 72.0 * std::f32::consts::TAU;
        (300.0 + 100.0 * a.cos(), 300.0 + 100.0 * a.sin())
    }).collect();
    let round = calm_line(&ring, &[0], 2.0, true);
    let n = round.len();
    for i in 0..n {
        let (a, b) = (round[i], round[(i + 1) % n]);
        assert!((b.0 - a.0).hypot(b.1 - a.1) < 3.0, "a jump at {i}");
    }
    // With a corner (where a straight piece drawn with Shift began), the corner stays put.
    let mut bent: Vec<(f32, f32)> = (0..50).map(|x| (x as f32 * 2.0, 0.0)).collect();
    bent.extend((1..50).map(|y| (98.0, y as f32 * 2.0)));
    let kept = calm_line(&bent, &[0, 49], 2.0, false);
    assert!(kept.iter().any(|&p| p == (98.0, 0.0)), "the corner was rounded");
}

#[test]
fn a_pin_fades_softly_to_a_little_see_through_and_back() {
    use crate::ui::pin::{faded, FADE_MS, HOLD_ALPHA, REST};
    assert!(REST > 0.5 && REST < 1.0);
    assert_eq!(faded(1.0, REST, 0.0), 1.0);
    assert_eq!(faded(1.0, REST, FADE_MS), REST);
    assert_eq!(faded(1.0, REST, FADE_MS * 3.0), REST);
    // on its way, and further along the earlier half (it comes to rest softly)
    let half = faded(1.0, REST, FADE_MS / 2.0);
    assert!(half < 1.0 && half > REST);
    assert!((1.0 - half) > (1.0 - REST) / 2.0);
    assert_eq!(faded(REST, 1.0, FADE_MS), 1.0);
    // a freeform pin's all-but-invisible rectangle still holds the pointer when faded
    assert!((HOLD_ALPHA as f32 * REST).round() >= 2.0);
}

#[test]
fn a_pin_zooms_by_parts_of_a_notch_and_stretches_its_last_drawing_while_it_does() {
    use crate::ui::pin::{stretch, zoomed, zoomed_by};
    // a whole notch as before; parts of one add up to it; limits kept
    assert!((zoomed_by(1.0, 1.0, 800, 600) - zoomed(1.0, true, 800, 600)).abs() < 1e-6);
    let mut z = 1.0;
    for _ in 0..4 {
        z = zoomed_by(z, 0.25, 800, 600);
    }
    assert!((z - 1.1).abs() < 1e-4);
    assert_eq!(zoomed_by(1.0, 100.0, 800, 600), crate::ui::pin::ZOOM_MAX);
    // stretched: each pixel from the nearest one, the corners from the corners
    let src: Vec<u8> = (0..4u8).flat_map(|i| [i, i, i, 255]).collect(); // 2 x 2
    let mut dst = vec![0u8; 4 * 4 * 4];
    stretch(&src, 2, 2, &mut dst, 4, 4);
    let at = |x: usize, y: usize| dst[(y * 4 + x) * 4];
    assert_eq!((at(0, 0), at(1, 1), at(2, 1), at(3, 3), at(0, 3)), (0, 0, 1, 3, 2));
    let mut small = vec![0u8; 4];
    stretch(&src, 2, 2, &mut small, 1, 1);
    assert_eq!(small[3], 255);
}

// ── The round menu ──

/// An overlay with the round menu `kind`, and `SEL` chosen: the ring opens where it was let go.
fn ring_ov(kind: radial::Kind) -> Overlay {
    let mut o = overlay_at(1.0);
    o.ring_kind = Some(kind);
    select(&mut o, SEL);
    o
}

/// The point `d` units from the ring's centre at `ang` degrees (-90 is the top).
fn polar(o: &Overlay, ang: f32, d: f32) -> (i32, i32) {
    let r = o.ring.as_ref().expect("the ring is open");
    let a = ang.to_radians();
    // (at the menu's own scale: on a small screen a ring is as much smaller as it takes to fit)
    ((r.cx as f32 + a.cos() * d * o.ui()).round() as i32, (r.cy as f32 + a.sin() * d * o.ui()).round() as i32)
}

/// Moves the mouse there in a few steps, as a hand does.
fn glide_to(o: &mut Overlay, to: (i32, i32)) {
    let from = o.mouse;
    for k in 1..=4 {
        o.mouse_move(from.0 + (to.0 - from.0) * k / 4, from.1 + (to.1 - from.1) * k / 4);
    }
}

fn act_at(o: &Overlay, b: Btn) -> (i32, i32) {
    let r = o.ring.as_ref().unwrap();
    let i = r.acts.iter().position(|x| *x == b).expect("the command is on the ring");
    polar(o, r.act_angle(i), 110.0)
}

#[test]
fn the_round_menu_opens_where_an_area_is_chosen_instead_of_the_toolbar() {
    for kind in [radial::Kind::One, radial::Kind::Two] {
        let o = ring_ov(kind);
        let r = o.ring.as_ref().expect("the ring opened");
        assert_eq!((r.cx, r.cy), (SEL.r, SEL.b));
        assert!(o.layout().is_none(), "no toolbar beside the ring");
        // every command of the toolbar is on it
        for b in [Btn::Copy, Btn::Save, Btn::Pdf, Btn::Undo, Btn::Scroll, Btn::Record, Btn::Gif, Btn::Close] {
            assert!(r.acts.contains(&b));
        }
    }
}

#[test]
fn a_command_on_the_ring_runs_with_a_click_and_with_a_let_go() {
    let mut o = ring_ov(radial::Kind::Two);
    let p = act_at(&o, Btn::Copy);
    glide_to(&mut o, p);
    assert_eq!(click(&mut o, p.0, p.1), Action::Copy);
    // pressed in the middle, dragged to Save and let go there
    let mut o = ring_ov(radial::Kind::One);
    let r = o.ring.as_ref().unwrap();
    let (c, s) = ((r.cx, r.cy), act_at(&o, Btn::Save));
    o.mouse_move(c.0, c.1);
    o.lbutton_down(c.0, c.1);
    glide_to(&mut o, s);
    assert_eq!(o.lbutton_up(s.0, s.1), Action::Save);
    // Close closes the capture
    let mut o = ring_ov(radial::Kind::One);
    let p = act_at(&o, Btn::Close);
    glide_to(&mut o, p);
    assert_eq!(click(&mut o, p.0, p.1), Action::Close);
}

#[test]
fn mark_up_opens_the_tools_and_a_tool_its_options() {
    let mut o = ring_ov(radial::Kind::Two);
    let mk = act_at(&o, radial::MARKUP);
    glide_to(&mut o, mk);
    let (k, shape) = (Tool::Shape.idx(), Tool::Shape);
    let a = o.ring.as_ref().unwrap().tool_angle(k);
    let p = polar(&o, a, 160.0);
    glide_to(&mut o, p);
    assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Tool(k)));
    assert_eq!(click(&mut o, p.0, p.1), Action::None);
    let opts = o.ring.as_ref().unwrap().opts.clone().expect("the shapes' options opened");
    assert_eq!(opts.tool, shape);
    // the star, then the tool draws stars and the rings are gone
    let star = opts.segs.iter().find(|(b, _, _)| *b == Btn::Var(4)).copied().expect("the star is among them");
    let q = polar(&o, (star.1 + star.2) / 2.0, 208.0);
    glide_to(&mut o, q);
    click(&mut o, q.0, q.1);
    assert!(o.ring.is_none());
    assert_eq!((o.tool, o.vars[k]), (shape, 4));
}

#[test]
fn in_one_ring_the_tools_are_the_inner_band_and_a_colour_starts_the_tool() {
    let mut o = ring_ov(radial::Kind::One);
    let k = Tool::Arrow.idx();
    let a = o.ring.as_ref().unwrap().tool_angle(k);
    let p = polar(&o, a, 69.0);
    glide_to(&mut o, p);
    click(&mut o, p.0, p.1);
    let opts = o.ring.as_ref().unwrap().opts.clone().expect("the arrow's options opened");
    let green = opts.segs.iter().find(|(b, _, _)| *b == Btn::Color(2)).copied().unwrap();
    // out to the green dot, between the tools and the commands, which have stepped out
    let q = polar(&o, (green.1 + green.2) / 2.0, 117.0);
    glide_to(&mut o, q);
    assert_eq!(o.ring.as_ref().unwrap().hover.map(|h| matches!(h, radial::Slot::Opt(_))), Some(true));
    click(&mut o, q.0, q.1);
    assert!(o.ring.is_none());
    assert_eq!((o.tool, o.color), (Tool::Arrow, COLORS[2]));
}

#[test]
fn the_size_is_dragged_along_its_arc() {
    let mut o = ring_ov(radial::Kind::Two);
    let mk = act_at(&o, radial::MARKUP);
    glide_to(&mut o, mk);
    let a = o.ring.as_ref().unwrap().tool_angle(Tool::Pen.idx());
    let p = polar(&o, a, 160.0);
    glide_to(&mut o, p);
    click(&mut o, p.0, p.1);
    let opts = o.ring.as_ref().unwrap().opts.clone().unwrap();
    let (_, s0, s1) = opts.segs.iter().find(|(b, _, _)| *b == Btn::Slider).copied().unwrap();
    let lo = polar(&o, s0 + 2.0, 208.0);
    let hi = polar(&o, s1 - 2.0, 208.0);
    glide_to(&mut o, lo);
    o.lbutton_down(lo.0, lo.1);
    assert_eq!(o.width, 1.0);
    glide_to(&mut o, hi);
    assert_eq!(o.width, SIZE_MAX);
    o.lbutton_up(hi.0, hi.1);
    // (a drag of the size runs nothing: the ring stays)
    assert!(o.ring.is_some());
}

#[test]
fn the_middle_closes_the_ring_and_right_click_brings_it_back_with_the_tool_ready() {
    let mut o = ring_ov(radial::Kind::Two);
    let r = o.ring.as_ref().unwrap();
    let c = (r.cx, r.cy);
    click(&mut o, c.0, c.1);
    assert!(o.ring.is_none());
    o.tool = Tool::Pen;
    o.rbutton_up(500, 400);
    let r = o.ring.as_ref().expect("right-click opened it");
    assert_eq!((r.cx, r.cy), (500, 400));
    assert_eq!(r.hover, Some(radial::Slot::Tool(Tool::Pen.idx())));
    assert_eq!(r.opts.as_ref().map(|o| o.tool), Some(Tool::Pen));
    // no text menu with the round menu
    assert!(o.menu.is_none());
}

#[test]
fn esc_shuts_one_ring_at_a_time() {
    let mut o = ring_ov(radial::Kind::Two);
    o.tool = Tool::Shape;
    o.rbutton_up(700, 400);
    assert!(o.ring.as_ref().unwrap().opts.is_some());
    assert_eq!(o.key_down(Key::Esc, false, false), Action::None);
    assert!(o.ring.as_ref().unwrap().opts.is_none());
    assert_eq!(o.key_down(Key::Esc, false, false), Action::None);
    assert_eq!(o.key_down(Key::Esc, false, false), Action::None);
    assert!(o.ring.is_none());
    // and with no ring, Esc closes the capture as always
    assert_eq!(o.key_down(Key::Esc, false, false), Action::Close);
}

#[test]
fn the_keyboard_goes_round_the_ring() {
    let mut o = ring_ov(radial::Kind::One);
    o.key_down(Key::Right, false, false);
    o.key_down(Key::Right, false, false);
    assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Act(1)));
    assert_eq!(o.key_down(Key::Enter, false, false), Action::Save);
    // the shortcuts still work with the ring open
    let mut o = ring_ov(radial::Kind::Two);
    assert_eq!(o.key_down(Key::Letter(b'C'), true, false), Action::Copy);
}

#[test]
fn the_ring_steps_aside_while_the_selection_is_moved_or_resized() {
    let mut o = ring_ov(radial::Kind::Two);
    // a handle of the selection, away from the ring
    o.mouse_move(SEL.l, SEL.t);
    o.lbutton_down(SEL.l, SEL.t);
    assert!(o.ring.is_none(), "it steps aside");
    o.mouse_move(SEL.l - 50, SEL.t - 30);
    o.lbutton_up(SEL.l - 50, SEL.t - 30);
    let r = o.ring.as_ref().expect("it is back");
    // (where the button was let go, moved in from the screen's edge as far as it must be)
    assert!(r.cx >= SEL.l - 50 && r.cy >= SEL.t - 30);
    assert_eq!(o.sel.unwrap().l, SEL.l - 50);
    // a press outside the selection makes a new area, and the ring opens at its end
    let mut o = ring_ov(radial::Kind::One);
    drag(&mut o, (20, 20), (150, 120));
    let r = o.ring.as_ref().expect("open on the new area");
    assert!(r.cx >= 150 && r.cy >= 120);
}

#[test]
fn scrolling_with_marks_placed_warns_in_the_middle_of_the_ring_first() {
    let mut o = ring_ov(radial::Kind::Two);
    o.marks.push(Mark::Rect { l: 300.0, t: 200.0, r: 400.0, b: 300.0, color: COLORS[0], width: 4.0 });
    let p = act_at(&o, Btn::Scroll);
    glide_to(&mut o, p);
    assert_eq!(click(&mut o, p.0, p.1), Action::None);
    assert!(o.ring.is_some(), "the ring stays, saying so");
    assert_eq!(o.warned, Some(Btn::Scroll));
    assert_eq!(click(&mut o, p.0, p.1), Action::Scroll);
}

#[test]
fn the_ring_is_drawn_without_trouble_at_every_scale_and_edge() {
    for sc in [1.0, 1.5, 2.0] {
        for (x, y) in [(5, 5), (SW - 5, SH - 5), (SW / 2, SH / 2)] {
            let mut o = overlay_at(sc);
            o.ring_kind = Some(radial::Kind::Two);
            select(&mut o, R { l: 100, t: 100, r: 400, b: 300 });
            o.open_ring(x, y);
            let r = o.ring.as_ref().unwrap();
            // kept on the screen
            assert!(r.cx >= 0 && r.cy >= 0 && r.cx <= SW && r.cy <= SH);
            let mut frame = vec![0u8; (SW * SH * 4) as usize];
            o.compose(&mut frame, o.bounds());
        }
    }
}

#[test]
fn the_far_side_fades_smoothly_down_to_its_floor() {
    use radial::focus_alpha;
    assert_eq!(focus_alpha(0.0, 30.0, 120.0, 0.7, 1.0), 1.0);
    assert_eq!(focus_alpha(30.0, 30.0, 120.0, 0.7, 1.0), 1.0);
    assert!((focus_alpha(180.0, 30.0, 120.0, 0.7, 1.0) - 0.7).abs() < 1e-6);
    let mid = focus_alpha(90.0, 30.0, 120.0, 0.7, 1.0);
    assert!(mid < 1.0 && mid > 0.7);
    // with no strength, nothing fades
    assert_eq!(focus_alpha(180.0, 30.0, 120.0, 0.3, 0.0), 1.0);
}

#[test]
fn most_used_first_puts_the_used_commands_at_the_front_and_close_last() {
    config::update(|c| {
        c.menu_uses.clear();
        c.menu_uses.insert("pin".into(), 9);
        c.menu_uses.insert("save".into(), 4);
        c.menu_ranked.clear();
        c.menu_ranked_day = 0;
    });
    let v = radial::by_use(vec![Btn::Copy, Btn::Save, Btn::Pin, Btn::Pdf, Btn::Close], true);
    assert_eq!(v, vec![Btn::Pin, Btn::Save, Btn::Copy, Btn::Pdf, Btn::Close]);
    // off: as it is
    assert_eq!(radial::by_use(vec![Btn::Copy, Btn::Close, Btn::Pin], false), vec![Btn::Copy, Btn::Close, Btn::Pin]);
    // the order holds for the day, whatever is used meanwhile
    config::update(|c| *c.menu_uses.get_mut("save").unwrap() = 99);
    assert_eq!(radial::by_use(vec![Btn::Save, Btn::Pin], true), vec![Btn::Pin, Btn::Save]);
    config::update(|c| {
        c.menu_uses.clear();
        c.menu_ranked.clear();
        c.menu_ranked_day = 0;
    });
}

#[test]
fn the_favourite_waits_in_the_middle_and_a_click_there_runs_it() {
    config::update(|c| {
        c.menu_uses.clear();
        c.menu_uses.insert("pin".into(), 5);
        c.menu_ranked.clear();
        c.menu_ranked_day = 0;
    });
    let mut o = overlay_at(1.0);
    o.ring_kind = Some(radial::Kind::Two);
    o.look.fav = true;
    select(&mut o, SEL);
    let r = o.ring.as_ref().unwrap();
    let pin = r.acts.iter().position(|b| *b == Btn::Pin).unwrap();
    assert_eq!(r.hover, Some(radial::Slot::Act(pin)), "the favourite is lit at once");
    let c = (r.cx, r.cy);
    assert_eq!(click(&mut o, c.0, c.1), Action::Pin);
    config::update(|c| {
        c.menu_uses.clear();
        c.menu_ranked.clear();
        c.menu_ranked_day = 0;
    });
}

#[test]
fn every_look_of_the_ring_and_the_toolbar_is_drawn_without_trouble() {
    for halo in [false, true] {
        for focus in 0..4u8 {
            for labels in [false, true] {
                for kind in [None, Some(radial::Kind::One), Some(radial::Kind::Two)] {
                    let mut o = overlay_at(1.5);
                    o.animate = true;
                    o.ring_kind = kind;
                    o.look = radial::Look { halo, focus, far: 0.5, labels, keys: labels, fav: false, order: false, size: 1.0, grad: false };
                    select(&mut o, SEL);
                    o.mouse_move(SEL.r + 40, SEL.b + 30);
                    o.mouse_move(SEL.l + 100, SEL.b + 30);
                    let mut frame = vec![0u8; (SW * SH * 4) as usize];
                    o.compose(&mut frame, o.bounds());
                    o.tick();
                    o.compose(&mut frame, o.bounds());
                }
            }
        }
    }
}

#[test]
fn the_toolbar_lights_the_button_under_the_pointer() {
    let mut o = ov();
    let p = spot(&o, Btn::Save);
    o.mouse_move(p.0, p.1);
    assert!(o.hov_on.val() > 0.9);
    let bar = o.layout().unwrap();
    let r = bar.items.iter().find(|(b, _)| *b == Btn::Save).unwrap().1;
    assert_eq!(o.hov_at.val(), ((r.l + r.r) / 2) as f32);
    // red for Close
    let p = spot(&o, Btn::Close);
    o.mouse_move(p.0, p.1);
    assert!(o.hov_red);
}

#[test]
fn the_row_beside_the_toolbar_lights_the_button_under_the_pointer_too() {
    let mut o = ov();
    let p = spot(&o, Btn::Tool(Tool::Shape));
    click(&mut o, p.0, p.1);
    let q = spot(&o, Btn::Color(1));
    o.mouse_move(q.0, q.1);
    o.mouse_move(q.0 + 1, q.1);
    assert!(o.row_hov_on.val() > 0.9, "lit");
    let row = o.row_layout().unwrap();
    let r = row.items.iter().find(|(b, _)| *b == Btn::Color(1)).unwrap().1;
    assert_eq!(o.row_hov_at.val(), ((r.l + r.r) / 2) as f32);
}

#[test]
fn a_drag_along_the_size_arc_is_one_change_to_undo() {
    let mut o = ring_ov(radial::Kind::Two);
    o.marks.push(Mark::Rect { l: 300.0, t: 200.0, r: 400.0, b: 300.0, color: COLORS[0], width: 4.0 });
    o.selected = Some(0);
    o.tool = Tool::Shape;
    o.rbutton_up(700, 400);
    let opts = o.ring.as_ref().unwrap().opts.clone().expect("the options are open");
    let (_, s0, s1) = opts.segs.iter().find(|(b, _, _)| *b == Btn::Slider).copied().unwrap();
    let before = o.history.len();
    // (out from the tool, as a hand goes, not across the commands)
    let t = o.ring.as_ref().unwrap().tool_angle(Tool::Shape.idx());
    let from = polar(&o, t, 160.0);
    o.mouse_move(from.0, from.1);
    let a = polar(&o, s0 + 2.0, 208.0);
    glide_to(&mut o, a);
    o.lbutton_down(a.0, a.1);
    for k in 1..=30 {
        let p = polar(&o, s0 + 2.0 + (s1 - s0 - 4.0) * k as f32 / 30.0, 208.0);
        o.mouse_move(p.0, p.1);
    }
    o.lbutton_up(o.mouse.0, o.mouse.1);
    assert_eq!(o.history.len(), before + 1, "one step back, whatever the drag");
}

#[test]
fn a_ring_moved_to_a_screen_with_other_scaling_stays_on_it() {
    let mut o = ring_ov(radial::Kind::Two);
    o.open_ring(150, 150);
    o.set_scale(2.0);
    let r = o.ring.as_ref().unwrap();
    // the band of commands (132 units) stays inside the screen at the new scaling
    assert!(r.cx - 264 >= 0 && r.cy - 264 >= 0, "centre {:?}", (r.cx, r.cy));
}

#[test]
fn esc_on_a_tools_options_gives_the_keys_back_to_the_tool() {
    let mut o = ring_ov(radial::Kind::Two);
    for _ in 0..3 {
        o.key_down(Key::Down, false, false);
    }
    assert!(matches!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Opt(_))));
    o.key_down(Key::Esc, false, false);
    let r = o.ring.as_ref().unwrap();
    assert!(r.opts.is_none());
    assert_eq!(r.hover, Some(radial::Slot::Tool(0)));
    // and Right goes on to the next tool
    o.key_down(Key::Right, false, false);
    assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Tool(1)));
}

#[test]
fn undo_from_the_ring_counts_as_a_use() {
    let mut o = ring_ov(radial::Kind::One);
    let p = act_at(&o, Btn::Undo);
    glide_to(&mut o, p);
    click(&mut o, p.0, p.1);
    assert!(o.uses.contains(&Btn::Undo));
}

/// How long a frame of the open ring takes at 200 % on a 4K screen (run by hand:
/// `cargo test --release ring_frame_time -- --ignored --nocapture`).
#[test]
#[ignore]
fn ring_frame_time() {
    for (size, focus) in [(1.0f32, 1u8), (1.4, 1), (1.5, 1), (1.5, 0)] {
    let (w, h) = (3840, 2160);
    let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() };
    let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
    o.look.size = size;
    o.look.focus = focus;
    o.ring_kind = Some(radial::Kind::Two);
    o.animate = true;
    select(&mut o, R { l: 600, t: 400, r: 2000, b: 1300 });
    o.tool = Tool::Shape;
    o.rbutton_up(1800, 1100);
    let mut frame = vec![0u8; (w * h * 4) as usize];
    o.compose(&mut frame, o.bounds());
    // (open: the frames measured are those of the pointer moving over it)
    std::thread::sleep(std::time::Duration::from_millis(700));
    o.compose(&mut frame, o.bounds());
    o.compose(&mut frame, o.bounds());
    let mut times = Vec::new();
    for k in 0..20 {
        // (on the commands, clear of the arc of tools, which stands by "Mark up" lower on the
        // right: the options and the arc fold away from the first move)
        o.mouse_move(1800 + 140 + k, 1100 - 285 + k * 3);
        let e = o.ring_extent().unwrap();
        let t0 = std::time::Instant::now();
        o.compose(&mut frame, e);
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(|a, b| a.total_cmp(b));
    eprintln!("ring frame at 200 % on 4K, menu size {size}, see-through {focus}, while the options and the arc fold away: median {:.1} ms, worst {:.1} ms", times[times.len() / 2], times[times.len() - 1]);
    // (and once nothing opens or folds: the pointer going round the band of commands)
    std::thread::sleep(std::time::Duration::from_millis(600));
    o.tick();
    o.compose(&mut frame, o.bounds());
    o.compose(&mut frame, o.bounds());
    let (cx, cy) = o.ring.as_ref().map(|r| (r.cx as f32, r.cy as f32)).unwrap();
    let mut times = Vec::new();
    for k in 0..60 {
        let a = (k as f32 * 2.0).to_radians();
        o.mouse_move((cx + a.cos() * 110.0 * o.ui()) as i32, (cy + a.sin() * 110.0 * o.ui()) as i32);
        o.tick();
        let e = o.ring_extent().unwrap();
        let t0 = std::time::Instant::now();
        o.compose(&mut frame, e);
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(|a, b| a.total_cmp(b));
    eprintln!("    the pointer going round the commands: median {:.1} ms, 90th {:.1} ms, worst {:.1} ms", times[times.len() / 2], times[times.len() * 9 / 10], times[times.len() - 1]);
    }
}

#[test]
fn the_ring_comes_back_after_a_mark_is_drawn() {
    let mut o = ring_ov(radial::Kind::Two);
    o.close_ring();
    o.tool = Tool::Arrow;
    drag(&mut o, (300, 300), (500, 420));
    assert_eq!(o.marks.len(), 1);
    let r = o.ring.as_ref().expect("the ring is back");
    assert!((r.cx - 500).abs() < 300 && (r.cy - 420).abs() < 300);
    // a new drag away from it draws the next mark, and the ring comes back again
    drag(&mut o, (250, 200), (280, 260));
    assert_eq!(o.marks.len(), 2);
    assert!(o.ring.is_some());
    // numbered steps are placed one after the other: no ring after each
    o.close_ring();
    o.tool = Tool::Step;
    click(&mut o, 900, 300);
    assert!(o.ring.is_none());
}

/// How many of the points along the arrow from `a` to `b` lie under the ring's disc (its band
/// of commands) when the ring is centred at `c`.
fn arrow_under(o: &Overlay, a: (i32, i32), b: (i32, i32), c: (i32, i32)) -> usize {
    let rad = o.ring.as_ref().unwrap().radii_now().0.max(132.0) * o.scale;
    (0..=40).filter(|i| {
        let t = *i as f32 / 40.0;
        let (x, y) = (a.0 as f32 + (b.0 - a.0) as f32 * t, a.1 as f32 + (b.1 - a.1) as f32 * t);
        (x - c.0 as f32).hypot(y - c.1 as f32) < rad
    }).count()
}

#[test]
fn the_ring_that_comes_back_does_not_cover_the_mark_just_drawn() {
    for kind in [radial::Kind::One, radial::Kind::Two] {
        // arrows in every direction, short and long, and one that ends in the screen's corner
        for (a, b) in [((300, 300), (500, 420)), ((700, 400), (640, 380)), ((900, 500), (400, 200)), ((600, 300), (600, 560)), ((400, 500), (1100, 480)), ((900, 400), (SW - 6, SH - 6))] {
            let mut o = overlay_at(1.0);
            o.ring_kind = Some(kind);
            select(&mut o, R { l: 200, t: 150, r: SW, b: SH });
            o.close_ring();
            o.tool = Tool::Arrow;
            drag(&mut o, a, b);
            let r = o.ring.as_ref().expect("the ring is back");
            let c = (r.cx, r.cy);
            let (rad, hover) = ((if kind == radial::Kind::One { 140.0 } else { 132.0 }) * o.scale, r.hover);
            // the end of the arrow is in view, and none of the arrow is under the ring; around
            // the pointer it covered the end and more
            assert!(((b.0 - c.0) as f32).hypot((b.1 - c.1) as f32) > rad, "{kind:?} {a:?} {b:?}: the end is under the ring at {c:?}");
            assert_eq!(arrow_under(&o, a, b, c), 0, "{kind:?} {a:?} {b:?} at {c:?}");
            assert!(arrow_under(&o, a, b, b) > 0);
            // it is on the screen, and the pointer has little way to it
            assert!(c.0 - rad as i32 >= 0 && c.1 - rad as i32 >= 0 && c.0 + rad as i32 <= SW && c.1 + rad as i32 <= SH, "{c:?} is off the screen");
            if b.0 < SW - 200 {
                assert!(((b.0 - c.0) as f32).hypot((b.1 - c.1) as f32) < rad + 40.0, "{kind:?} {a:?} {b:?}: {c:?} is far from the pointer");
            }
            // the pointer, beside the ring, lights nothing: not where it is, nor on its way off
            // to draw the next mark
            assert_eq!(hover, None);
            assert!(!o.on_ring(b.0, b.1));
            let off = (b.0 + (b.0 - c.0).signum() * 8, b.1 + (b.1 - c.1).signum() * 8);
            o.mouse_move(off.0, off.1);
            assert_eq!(o.ring.as_ref().unwrap().hover, None, "{kind:?} {a:?} {b:?}");
            assert!(o.ring_live());
        }
    }
}

#[test]
fn the_ring_beside_a_mark_is_used_once_the_pointer_is_on_it() {
    for kind in [radial::Kind::One, radial::Kind::Two] {
        let mut o = ring_ov(kind);
        o.close_ring();
        o.tool = Tool::Arrow;
        drag(&mut o, (300, 300), (500, 420));
        assert_eq!(o.ring.as_ref().unwrap().hover, None);
        // onto Copy: it lights, and a click runs it
        let p = act_at(&o, Btn::Copy);
        glide_to(&mut o, p);
        let r = o.ring.as_ref().unwrap();
        assert_eq!(r.hover, r.acts.iter().position(|b| *b == Btn::Copy).map(radial::Slot::Act), "{kind:?}");
        assert!(click(&mut o, p.0, p.1) == Action::Copy);
    }
    // a press beside the ring, near where the pointer was left, draws the next mark and runs nothing
    let mut o = ring_ov(radial::Kind::One);
    o.close_ring();
    o.tool = Tool::Arrow;
    drag(&mut o, (300, 300), (500, 420));
    assert!(drag(&mut o, (480, 440), (420, 520)) == Action::None);
    assert_eq!(o.marks.len(), 2);
    // right-click still opens it around the pointer
    o.rbutton_up(700, 400);
    let r = o.ring.as_ref().unwrap();
    assert_eq!((r.cx, r.cy), (700, 400));
}

#[test]
fn a_box_and_a_scribble_are_left_clear_too_and_a_full_one_gets_the_ring_at_its_start() {
    // a box drawn from its top left corner: the ring lies outside the box
    let mut o = ring_ov(radial::Kind::One);
    o.close_ring();
    o.tool = Tool::Hide;
    drag(&mut o, (400, 250), (700, 450));
    assert_eq!(o.marks.len(), 1);
    let r = o.ring.as_ref().expect("the ring is back");
    let (nx, ny) = (r.cx.clamp(400, 700), r.cy.clamp(250, 450));
    assert!(((nx - r.cx) as f32).hypot((ny - r.cy) as f32) > 140.0, "the ring at ({}, {}) lies on the box", r.cx, r.cy);
    // nowhere clear (the points are all over the place): where the drag began
    let all: Vec<(f32, f32)> = (0..40).flat_map(|i| (0..30).map(move |j| (i as f32 * 40.0, j as f32 * 40.0))).collect();
    let c = radial::clear_spot(&all, (320.0, 240.0), (900.0, 600.0), 146.0, 12.0, |c| c, |c| c.0 > 150.0 && c.0 < 1400.0 && c.1 > 150.0 && c.1 < 1000.0);
    assert_eq!(c, (320.0, 240.0));
    // straight on from a line is preferred to beside it, at the same distance
    let line: Vec<(f32, f32)> = (0..=20).map(|i| (100.0 + i as f32 * 10.0, 300.0)).collect();
    let c = radial::clear_spot(&line, (100.0, 300.0), (300.0, 300.0), 146.0, 12.0, |c| c, |_| true);
    assert!((c.0 - 458.0).abs() < 1.0 && (c.1 - 300.0).abs() < 1.0, "{c:?}");
}

#[test]
fn the_ring_comes_back_after_drawing_with_a_tool_picked_from_it() {
    let mut o = ring_ov(radial::Kind::Two);
    o.animate = true;
    // Mark up, then the arrow tool's options, then its first variant
    let wait = |o: &mut Overlay| {
        std::thread::sleep(std::time::Duration::from_millis(450));
        o.tick();
    };
    wait(&mut o);
    let mk = act_at(&o, radial::MARKUP);
    glide_to(&mut o, mk);
    wait(&mut o);
    let a = o.ring.as_ref().unwrap().tool_angle(Tool::Arrow.idx());
    let p = polar(&o, a, 160.0);
    glide_to(&mut o, p);
    click(&mut o, p.0, p.1);
    wait(&mut o);
    let opts = o.ring.as_ref().unwrap().opts.clone().expect("options");
    let v0 = opts.segs.iter().find(|(b, _, _)| *b == Btn::Var(0)).copied().unwrap();
    let q = polar(&o, (v0.1 + v0.2) / 2.0, 208.0);
    glide_to(&mut o, q);
    click(&mut o, q.0, q.1);
    assert_eq!(o.tool, Tool::Arrow);
    // draw right away, while the ring is still fading out
    drag(&mut o, (300, 300), (500, 420));
    assert_eq!(o.marks.len(), 1);
    assert!(o.ring.as_ref().map(|r| r.closing_is_none()).unwrap_or(false), "the ring is back");
}

#[test]
fn resting_on_a_tool_opens_its_row_and_a_variant_from_it_puts_it_in_use() {
    let mut o = ov();
    assert_eq!(o.tool, Tool::None);
    let p = spot(&o, Btn::Tool(Tool::Shape));
    o.mouse_move(p.0, p.1);
    o.mouse_move(p.0 + 1, p.1);
    assert_eq!(o.row_peek, Some(Tool::Shape), "the shapes' row is open");
    assert!(o.row_layout().map(|r| r.items.iter().any(|(b, _)| *b == Btn::Var(3))).unwrap_or(false));
    assert_eq!(o.tool, Tool::None, "nothing is in use yet");
    // down into the row and the triangle
    let q = spot(&o, Btn::Var(3));
    o.mouse_move((p.0 + q.0) / 2, (p.1 + q.1) / 2);
    click(&mut o, q.0, q.1);
    assert_eq!((o.tool, o.vars[Tool::Shape.idx()]), (Tool::Shape, 3));
    assert_eq!(o.row_peek, None);
    // the pointer leaving both goes back to the row of the tool in use
    let r = spot(&o, Btn::Tool(Tool::Pen));
    o.mouse_move(r.0, r.1);
    o.mouse_move(r.0 + 1, r.1);
    assert_eq!(o.row_peek, Some(Tool::Pen));
    o.mouse_move(SEL.l + 50, SEL.t + 50);
    assert_eq!(o.row_peek, None);
}

#[test]
fn in_one_ring_the_commands_step_out_for_a_tools_options_and_still_work() {
    let mut o = ring_ov(radial::Kind::One);
    let a = o.ring.as_ref().unwrap().tool_angle(Tool::Pen.idx());
    let p = polar(&o, a, 69.0);
    glide_to(&mut o, p);
    click(&mut o, p.0, p.1);
    assert!(o.ring.as_ref().unwrap().opts.is_some());
    // Copy now stands further out (its band was 96 to 140, now 142 to 186)
    let i = o.ring.as_ref().unwrap().acts.iter().position(|b| *b == Btn::Copy).unwrap();
    let ca = o.ring.as_ref().unwrap().act_angle(i);
    let c = polar(&o, ca, 164.0);
    o.mouse_move(c.0, c.1);
    assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Act(i)));
    // (out on the commands the tool's options go; the commands stay out under the pointer)
    assert!(o.ring.as_ref().unwrap().opts.is_none(), "the options do not stay open on a command");
    assert!(o.on_ring(c.0, c.1), "Copy is still under the pointer");
    assert_eq!(click(&mut o, c.0, c.1), Action::Copy);
}

#[test]
fn in_one_ring_the_commands_step_out_at_once_when_a_click_opens_the_options() {
    let mut o = ring_ov(radial::Kind::One);
    // (how far the ring itself reaches: its box only grows while it is open, `ring_extent`)
    let before = o.ring_reach().unwrap();
    let a = o.ring.as_ref().unwrap().tool_angle(Tool::Pen.idx());
    let p = polar(&o, a, 69.0);
    glide_to(&mut o, p);
    // the click, and no move after it
    o.lbutton_down(p.0, p.1);
    o.lbutton_up(p.0, p.1);
    assert!(o.ring.as_ref().unwrap().opts.is_some());
    let after = o.ring_reach().unwrap();
    assert!(after > before, "the commands stood out: {:?} -> {:?}", before, after);
    // and Esc, still without a move, brings them back
    o.key_down(Key::Esc, false, false);
    assert_eq!(o.ring_reach().unwrap(), before);
}

#[test]
fn in_one_ring_the_options_unfold_into_the_room_the_commands_make_and_fold_away_before_they_step_back() {
    let mut o = ring_ov(radial::Kind::One);
    o.animate = true;
    std::thread::sleep(std::time::Duration::from_millis(480));
    o.tick();
    let a = o.ring.as_ref().unwrap().tool_angle(Tool::Pen.idx());
    let p = polar(&o, a, 69.0);
    glide_to(&mut o, p);
    click(&mut o, p.0, p.1);
    let opts = o.ring.as_ref().unwrap().opts.clone().expect("the pen's options");
    // right after the click: the commands have hardly moved, and no options are drawn yet
    let (a0, open, _) = o.ring.as_ref().unwrap().radii_now();
    assert!(a0 < 110.0 && open.is_none(), "at the start: {a0} {open:?}");
    // the pointer where a colour will lie does not mean the colour yet (a command still
    // stands there)
    let c = opts.segs.iter().find(|(b, _, _)| *b == Btn::Color(2)).copied().unwrap();
    let on_colour = polar(&o, (c.1 + c.2) / 2.0, 117.0);
    o.mouse_move(on_colour.0, on_colour.1);
    assert!(!matches!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Opt(_))));
    assert!(o.ring.as_ref().unwrap().opts.is_some());
    // all the way: the options never reach the commands, and both arrive within 0.4 s
    let t0 = std::time::Instant::now();
    let mut done = None;
    while t0.elapsed().as_secs_f32() < 0.6 {
        o.tick();
        let (a0, open, _) = o.ring.as_ref().unwrap().radii_now();
        if let Some(r1) = open {
            assert!(r1 <= a0 - 4.9, "the options ({r1}) lie over the commands ({a0})");
            if done.is_none() && r1 >= 136.9 && a0 >= 141.9 {
                done = Some(t0.elapsed().as_secs_f32());
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    assert!(done.map(|t| t < 0.42).unwrap_or(false), "open after {done:?}");
    // (the pointer has not moved: now it means the colour under it)
    assert!(matches!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Opt(_))));
    // Esc: the options fold away first, the commands still out; then the commands step back
    o.key_down(Key::Esc, false, false);
    let (a0, open, folding) = o.ring.as_ref().unwrap().radii_now();
    assert!(o.ring.as_ref().unwrap().opts.is_none() && open.is_none());
    assert!(a0 >= 141.9 && folding.is_some(), "at the start of closing: {a0} {folding:?}");
    let t0 = std::time::Instant::now();
    let mut done = None;
    while t0.elapsed().as_secs_f32() < 0.6 {
        o.tick();
        let (a0, _, folding) = o.ring.as_ref().unwrap().radii_now();
        if let Some(r1) = folding {
            assert!(r1 <= a0 - 4.9, "the folding options ({r1}) lie over the commands ({a0})");
            assert!(t0.elapsed().as_secs_f32() < 0.2, "they fold away quickly");
        }
        if done.is_none() && folding.is_none() && a0 <= 96.1 {
            done = Some(t0.elapsed().as_secs_f32());
        }
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    assert!(done.map(|t| t < 0.42).unwrap_or(false), "shut after {done:?}");
    // (the loop ran 0.6 s with the pointer at rest: Esc's options did not open again)
    assert!(o.ring.as_ref().unwrap().opts.is_none(), "they stay shut");
}

#[test]
fn in_one_ring_nothing_waits_when_nothing_is_animated() {
    let mut o = ring_ov(radial::Kind::One);
    let a = o.ring.as_ref().unwrap().tool_angle(Tool::Pen.idx());
    let p = polar(&o, a, 69.0);
    glide_to(&mut o, p);
    click(&mut o, p.0, p.1);
    assert_eq!(o.ring.as_ref().unwrap().radii_now(), (142.0, Some(137.0), None));
    o.key_down(Key::Esc, false, false);
    assert_eq!(o.ring.as_ref().unwrap().radii_now(), (96.0, None, None));
    // the pointer still rests on the pen: its options do not open again by themselves
    o.tick();
    assert!(o.ring.as_ref().unwrap().opts.is_none());
    // a click on it opens them again
    click(&mut o, p.0, p.1);
    assert!(o.ring.as_ref().unwrap().opts.is_some());
}

#[test]
fn a_row_looked_at_ahead_is_gone_at_once_on_a_button_without_a_row_and_away_from_the_toolbar() {
    let rest = |o: &mut Overlay, t: Tool| {
        let p = spot(o, Btn::Tool(t));
        o.mouse_move(p.0, p.1);
        std::thread::sleep(std::time::Duration::from_millis(280));
        o.tick();
        assert_eq!(o.row_peek, Some(t));
        std::thread::sleep(std::time::Duration::from_millis(220));
        o.tick();
        assert!(o.row_layout().map(|r| r.open >= 1.0).unwrap_or(false), "the row is open");
        p
    };
    // no tool in use: on Copy the row is gone with the same move
    let mut o = ov();
    o.animate = true;
    rest(&mut o, Tool::Pen);
    let c = spot(&o, Btn::Copy);
    o.mouse_move(c.0, c.1);
    assert_eq!(o.row_peek, None);
    assert!(o.row_layout().is_none(), "no row glides shut beside Copy");
    // and away from the toolbar and the row
    rest(&mut o, Tool::Pen);
    o.mouse_move(SEL.l + 50, SEL.t + 50);
    assert_eq!(o.row_peek, None);
    assert!(o.row_layout().is_none());
    // on the way to the row it stays: half way from the tool to the far end of its row
    let p = rest(&mut o, Tool::Pen);
    let q = spot(&o, Btn::Slider);
    o.mouse_move((p.0 + q.0) / 2, (p.1 + q.1) / 2);
    assert_eq!(o.row_peek, Some(Tool::Pen));
    o.mouse_move(q.0, q.1);
    assert_eq!(o.row_peek, Some(Tool::Pen));
    assert!(o.row_layout().map(|r| r.open >= 1.0).unwrap_or(false));
    // past the row's far end is not on the way
    let row = o.row_layout().unwrap().rect;
    let far = if (row.r - p.0).abs() > (row.l - p.0).abs() { row.r + 40 } else { row.l - 40 };
    let side = (far, (row.t + row.b) / 2);
    assert!(o.layout().map(|b| !b.rect.has(side.0, side.1)).unwrap_or(true));
    o.mouse_move(side.0, side.1);
    assert_eq!(o.row_peek, None);
    assert!(o.row_layout().is_none());
    // a tool in use: its own row comes back, opening anew, not the other's row changing length
    let s = spot(&o, Btn::Tool(Tool::Shape));
    click(&mut o, s.0, s.1);
    assert_eq!(o.tool, Tool::Shape);
    rest(&mut o, Tool::Pen);
    let c = spot(&o, Btn::Copy);
    o.mouse_move(c.0, c.1);
    assert_eq!(o.row_peek, None);
    assert!(o.row_layout().map(|r| r.open < 0.5).unwrap_or(true), "the pen's row did not stay");
    assert!(!o.row_len.busy(), "no row changes its length");
    std::thread::sleep(std::time::Duration::from_millis(220));
    o.tick();
    let row = o.row_layout().expect("the row of the tool in use");
    assert!(row.open >= 1.0 && row.items.iter().any(|(b, _)| *b == Btn::Var(3)));
}

/// A press made before the overlay was there, as the window that listened meanwhile hands it on.
fn caught(down: (i32, i32), path: &[(i32, i32)], up: Option<(i32, i32)>) -> Carried {
    let mut p = Carried::press(down.0, down.1, false, false, false);
    for m in path {
        p.moved(m.0, m.1);
    }
    if let Some(u) = up {
        p.up(u.0, u.1);
    }
    p
}

#[test]
fn a_drag_begun_before_the_overlay_was_there_goes_on_in_it() {
    let mut o = overlay_at(1.0);
    let p = caught((SEL.l, SEL.t), &[(SEL.l + 40, SEL.t + 30), (SEL.l + 300, SEL.t + 200)], None);
    assert!(p.held && p.now == (SEL.l + 300, SEL.t + 200));
    assert_eq!(o.carry(p), Action::None);
    // the area is under way from where the button went down to where the mouse is now
    assert!(matches!(o.drag, Drag::New { .. }));
    assert_eq!(o.sel, Some(R { l: SEL.l, t: SEL.t, r: SEL.l + 300, b: SEL.t + 200 }));
    assert!(o.layout().is_none(), "no toolbar while the area is dragged");
    // and the rest of the drag, which the overlay's own window now sees, ends it as any other
    o.mouse_move(SEL.r, SEL.b);
    o.lbutton_up(SEL.r, SEL.b);
    assert_eq!(o.sel, Some(SEL));
    assert!(matches!(o.drag, Drag::None) && o.layout().is_some());
}

#[test]
fn a_press_held_still_before_the_overlay_was_there_is_a_drag_about_to_begin() {
    let mut o = overlay_at(1.0);
    assert_eq!(o.carry(caught((SEL.l, SEL.t), &[], None)), Action::None);
    o.mouse_move(SEL.r, SEL.b);
    o.lbutton_up(SEL.r, SEL.b);
    assert_eq!(o.sel, Some(SEL));
}

#[test]
fn a_click_made_before_the_overlay_was_there_takes_the_window_under_it() {
    let win = R { l: 300, t: 200, r: 900, b: 700 };
    let mut o = Overlay::new(shot(), 1.0, false, None, vec![win], vec![SCREEN], COLORS[0], 5.0);
    assert_eq!(o.carry(caught((500, 400), &[], Some((500, 400)))), Action::None);
    assert_eq!(o.sel, Some(win));
    assert!(matches!(o.drag, Drag::None));
    // on nothing, it selects nothing, as a click does
    let mut o = overlay_at(1.0);
    o.carry(caught((500, 400), &[], Some((500, 400))));
    assert!(o.sel.is_none() && o.layout().is_none());
}

#[test]
fn a_whole_drag_made_before_the_overlay_was_there_is_the_selection() {
    let mut o = overlay_at(1.0);
    let p = caught((SEL.l, SEL.t), &[(SEL.l + 90, SEL.t + 90)], Some((SEL.r, SEL.b)));
    assert!(!p.held);
    assert_eq!(o.carry(p), Action::None);
    assert_eq!(o.sel, Some(SEL));
    assert!(matches!(o.drag, Drag::None) && o.layout().is_some());
}

#[test]
fn only_the_first_press_is_carried_over() {
    // let go, the listener takes nothing more in: a second press waits for the overlay
    let mut p = caught((100, 100), &[], Some((180, 160)));
    p.moved(700, 700);
    p.up(710, 710);
    assert_eq!((p.down, p.now, p.held), ((100, 100), (180, 160), false));
}

#[test]
fn ctrl_held_at_a_carried_press_copies_the_area_at_once() {
    let mut o = overlay_at(1.0);
    let mut p = Carried::press(SEL.l, SEL.t, false, true, false);
    p.moved(SEL.l + 50, SEL.t + 50);
    p.up(SEL.r, SEL.b);
    assert_eq!(o.carry(p), Action::Copy);
    assert_eq!(o.sel, Some(SEL));
}

/// Everything the hub of the ring can say is written whole, at every scaling, in the smaller
/// room one ring has: the name at the strong or the small size, the helper under it at the
/// small one. Nothing ends in an ellipsis ("Copy" over "to the clipboa…" did), and no helper
/// is left out for want of room. The shortcuts of "Show shortcuts" fit too.
#[test]
fn everything_the_hub_says_fits_it() {
    for sc in [1.0, 1.25, 1.5, 1.75, 2.0, 3.0] {
        let room = (radial::HUB_ROOM * sc) as i32;
        for (name, helper) in radial::hub_says() {
            let (n, _, h) = radial::hub_fit(&name, &helper, room, sc);
            assert_eq!(n, name, "the name is cut at {sc}");
            assert_eq!(h, helper, "the helper under {name:?} does not fit at {sc}: it is {} wide, the room {room}", text::measure(&helper, Font::Small, sc).0);
            assert!(!helper.is_empty());
        }
        for b in [Btn::Copy, Btn::Save, Btn::Print, Btn::Pdf, Btn::Private, Btn::Ocr, Btn::Pin, Btn::Scroll, Btn::Record, Btn::Gif, Btn::Undo, Btn::Close] {
            if let Some(k) = radial::shortcut(b) {
                let keys = crate::ui::keys(k);
                assert_eq!(radial::hub_fit("Copy", &keys, room, sc).2, keys, "at {sc}");
            }
        }
    }
    // what cannot fit is left out, not cut; a name too wide even small is cut
    let (n, f, h) = radial::hub_fit("Copy", "to the clipboard and far beyond it", 72, 1.0);
    assert_eq!((n.as_str(), h.as_str()), ("Copy", ""));
    assert!(matches!(f, Font::Strong));
    assert!(radial::hub_fit("A name much too long for the hub", "", 72, 1.0).0.ends_with('…'));
    // (that room is the hub's of one ring; two rings have more)
    for (kind, least) in [(radial::Kind::One, radial::HUB_ROOM), (radial::Kind::Two, radial::HUB_ROOM + 8.0)] {
        assert_eq!(radial::hub_room(kind), least);
    }
}

/// The names on the ring say one thing each: the text tool is "Type" and reading text is
/// "OCR" (both were "Text").
#[test]
fn the_names_on_the_ring_are_all_different() {
    let names = radial::ring_names();
    for (i, a) in names.iter().enumerate() {
        assert!(!a.is_empty());
        assert!(!names[i + 1..].contains(a), "{a} is there twice");
    }
    assert!(names.contains(&"Type") && names.contains(&"OCR") && !names.contains(&"Text"));
}

/// An overlay with an area in a corner of the screen (0 top left, 1 top right, 2 bottom left,
/// 3 bottom right), the ring `kind` opened by a right-click in that very corner with the
/// arrow tool in use (so its options are open), and "More colours" open.
fn ring_in_corner(kind: radial::Kind, scale: f32, corner: usize) -> Overlay {
    let m = (20.0 * scale) as i32;
    let (w, h) = ((500.0 * scale) as i32, (300.0 * scale) as i32);
    let sel = [R { l: m, t: m, r: m + w, b: m + h }, R { l: SW - m - w, t: m, r: SW - m, b: m + h }, R { l: m, t: SH - m - h, r: m + w, b: SH - m }, R { l: SW - m - w, t: SH - m - h, r: SW - m, b: SH - m }][corner];
    let mut o = overlay_at(scale);
    o.ring_kind = Some(kind);
    select(&mut o, sel);
    o.tool = Tool::Arrow;
    // (right-click in the very corner of the area: the ring is moved in from the screen's edges)
    let at = [(sel.l + 5, sel.t + 5), (sel.r - 5, sel.t + 5), (sel.l + 5, sel.b - 5), (sel.r - 5, sel.b - 5)][corner];
    o.rbutton_up(at.0, at.1);
    o.palette = true;
    o.refresh();
    o
}

/// The palette opened from the ring lies on nothing of the ring that takes the mouse, in every
/// corner of the screen and at both scalings: not on a command, a tool or an option, and not
/// on the dot it was opened from (in the upper corners it covered that dot and half the ring).
/// It keeps 8 units from the screen's edges and 12 from the nearest arc, and it is beside
/// the ring, not somewhere far off.
#[test]
fn the_palette_keeps_clear_of_the_ring_in_every_corner() {
    for kind in [radial::Kind::One, radial::Kind::Two] {
        for scale in [1.0f32, 1.25, 2.0] {
            for corner in 0..4 {
                let o = ring_in_corner(kind, scale, corner);
                let what = format!("{kind:?} at {scale} in corner {corner}");
                let p = o.palette_parts().unwrap_or_else(|| panic!("no palette: {what}")).rect;
                let e = (8.0 * scale).round() as i32;
                assert!(inside(p, R { l: e, t: e, r: SW - e, b: SH - e }), "{what}: {p:?} is off the screen");
                // nothing that takes the mouse lies within 12 units of it (a pixel for rounding)
                let gap = 12.0 * scale - 1.0;
                for k in o.palette_keep() {
                    assert!(!k.meets(p.l as f32 - gap, p.t as f32 - gap, p.r as f32 + gap, p.b as f32 + gap), "{what}: {p:?} lies on {k:?}");
                }
                // (counted again without `Keep`: points all over the bands of commands and of
                // tools, and over the options with their dot of "More colours")
                let r = o.ring.as_ref().unwrap();
                let opts = r.opts.as_ref().expect("the options are open");
                let (tools, opt_mid) = if kind == radial::Kind::One { (69.0, 117.0) } else { (160.0, 208.0) };
                for a in (0..360).step_by(3) {
                    let (x, y) = polar(&o, a as f32, r.act_mid());
                    assert!(!p.has(x, y), "{what}: a command is under the palette");
                    if kind == radial::Kind::One {
                        let (x, y) = polar(&o, a as f32, tools);
                        assert!(!p.has(x, y), "{what}: a tool is under the palette");
                    }
                }
                for k in 0..Tool::ALL.len() {
                    let (x, y) = polar(&o, r.tool_angle(k), tools);
                    assert!(!p.has(x, y), "{what}: tool {k} is under the palette");
                }
                let mut dot = None;
                for (b, a0, a1) in &opts.segs {
                    for a in [*a0, (a0 + a1) / 2.0, *a1] {
                        let (x, y) = polar(&o, a, opt_mid);
                        assert!(!p.has(x, y), "{what}: {b:?} is under the palette");
                    }
                    if *b == Btn::Palette {
                        dot = Some(polar(&o, (a0 + a1) / 2.0, opt_mid));
                    }
                }
                // beside the ring: the dot it was opened from is no further off than the ring is wide
                let (dx, dy) = dot.expect("the dot of More colours");
                let (nx, ny) = (dx.clamp(p.l, p.r), dy.clamp(p.t, p.b));
                let far = ((nx - dx) as f32).hypot((ny - dy) as f32) / scale;
                assert!(far < 2.0 * 190.0, "{what}: the palette is {far} units from its dot");
            }
        }
    }
}

/// The same for the toolbar, with its row: the palette never lies on a button of either, in
/// every corner and beside a standing toolbar, and it is on the screen with 8 units to spare.
#[test]
fn the_palette_keeps_clear_of_the_toolbar_in_every_corner() {
    for scale in [1.0f32, 2.0] {
        let m = (12.0 * scale) as i32;
        let (w, h) = (700, 300);
        for (n, sel) in [R { l: m, t: m, r: m + w, b: m + h }, R { l: SW - m - w, t: m, r: SW - m, b: m + h }, R { l: m, t: SH - m - h, r: m + w, b: SH - m }, R { l: SW - m - w, t: SH - m - h, r: SW - m, b: SH - m }, R { l: 300, t: m, r: 1300, b: SH - m }].into_iter().enumerate() {
            let mut o = overlay_at(scale);
            select(&mut o, sel);
            press(&mut o, Btn::Tool(Tool::Arrow));
            press(&mut o, Btn::Palette);
            for custom in [false, true] {
                o.palette_custom(custom);
                let p = o.palette_parts().expect("the palette").rect;
                let e = (8.0 * scale).round() as i32;
                assert!(inside(p, R { l: e, t: e, r: SW - e, b: SH - e }), "at {scale}, area {n}: {p:?} is off the screen");
                let (bar, row) = (o.layout().unwrap(), o.row_layout().unwrap());
                assert!(apart(p, bar.rect) && apart(p, row.rect), "at {scale}, area {n}: {p:?} lies on the toolbar");
                let (bx, by) = spot(&o, Btn::Palette);
                assert!(!p.has(bx, by));
                // beside its button, not across the screen
                let (nx, ny) = (bx.clamp(p.l, p.r), by.clamp(p.t, p.b));
                assert!(((nx - bx) as f32).hypot((ny - by) as f32) / scale < 140.0, "at {scale}, area {n}");
            }
        }
    }
}

/// `panel_spot` by itself: the side asked for when it is free, the opposite one when it is not,
/// a side across when neither is; the nearest clear place wins; nowhere clear is None.
#[test]
fn a_panel_goes_to_the_nearest_clear_side_of_its_button() {
    let screen = R { l: 0, t: 0, r: 1000, b: 800 };
    let ring = [Keep::Disc(500.0, 400.0, 100.0)];
    let spot = |from: (f32, f32), prefer: (f32, f32), keep: &[Keep], m: R| panel_spot(200, 100, from, prefer, keep, 12.0, m, 8, 2.0);
    let clear = |at: (i32, i32), keep: &[Keep]| !keep.iter().any(|k| k.meets(at.0 as f32 - 11.0, at.1 as f32 - 11.0, at.0 as f32 + 211.0, at.1 as f32 + 111.0));
    // from the top of the ring, upward: straight above it, 12 clear of it
    let at = spot((500.0, 310.0), (0.0, -1.0), &ring, screen).unwrap();
    assert!(clear(at, &ring) && at.0 == 400 && (at.1 + 100 - (300 - 12)).abs() <= 2, "{at:?}");
    // a low screen with no room above the ring: the opposite side is no better, so beside it
    let low = R { l: 0, t: 250, r: 1000, b: 550 };
    let at = spot((500.0, 310.0), (0.0, -1.0), &ring, low).unwrap();
    // (beside it, not over it: clear of the disc itself, which is round, so a corner may come
    // nearer than its widest point)
    assert!(clear(at, &ring) && (at.0 + 200 <= 500 || at.0 >= 500), "{at:?}");
    assert!(at.1 >= 258 && at.1 + 100 <= 542);
    // a box in the way on the side asked for: the other side of the button
    let bar = [Keep::Box(R { l: 0, t: 380, r: 1000, b: 420 }), Keep::Box(R { l: 300, t: 430, r: 700, b: 470 })];
    let at = spot((500.0, 450.0), (0.0, 1.0), &bar, screen).unwrap();
    assert_eq!(at, (400, 482));
    let at = spot((500.0, 450.0), (0.0, 1.0), &bar, R { l: 0, t: 0, r: 1000, b: 560 }).unwrap();
    assert_eq!(at, (400, 268));
    // an arc is kept clear of as it is: beside its end there is room, on it there is not
    let arc = Keep::Arc(500.0, 400.0, 150.0, 200.0, -120.0, -60.0);
    assert!(arc.meets(480.0, 210.0, 520.0, 240.0) && !arc.meets(480.0, 260.0, 520.0, 300.0) && !arc.meets(680.0, 300.0, 720.0, 340.0));
    assert!(arc.meets(300.0, 100.0, 700.0, 500.0), "a box round all of the arc meets it");
    // nowhere clear, or a screen smaller than the panel: nothing
    assert_eq!(spot((500.0, 400.0), (0.0, -1.0), &[Keep::Box(screen)], screen), None);
    assert_eq!(spot((50.0, 40.0), (0.0, -1.0), &[], R { l: 0, t: 0, r: 150, b: 90 }), None);
}

/// A screen of 1280 by 720 at 200 %: all nineteen buttons of the toolbar are 1332 pixels long
/// with their margins, too long for it lying or upright, and they used to be laid out all
/// the same with the last 52 pixels (Close among them) beyond the edge. Now the commands that
/// send the picture somewhere, Copy and Save apart, are under one button, "More": the toolbar
/// is on the screen, and the list that button opens has them, for the mouse and for the keys.
#[test]
fn on_a_small_screen_the_toolbar_keeps_some_commands_under_more() {
    let (w, h) = (1280, 720);
    let screen = R { l: 0, t: 0, r: w, b: h };
    let small = || {
        let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() };
        Overlay::new(shot, 2.0, false, None, Vec::new(), vec![screen], COLORS[0], 5.0)
    };
    let edge = R { l: 16, t: 16, r: w - 16, b: h - 16 };
    for sel in [R { l: 200, t: 100, r: 900, b: 400 }, R { l: 0, t: 0, r: w, b: h }, R { l: 900, t: 500, r: 1270, b: 700 }, R { l: 10, t: 300, r: 400, b: 420 }] {
        let mut o = small();
        select(&mut o, sel);
        let bar = o.layout().expect("the toolbar");
        assert!(inside(bar.rect, edge), "{sel:?}: the toolbar is at {:?}", bar.rect);
        assert!(bar.items.iter().all(|(_, r)| inside(*r, bar.rect)));
        let has = |b: Btn| bar.items.iter().any(|(x, _)| *x == b);
        assert!(has(Btn::Copy) && has(Btn::Save) && has(Btn::Close) && has(Btn::More) && has(Btn::Undo));
        assert!(Tool::ALL.iter().all(|t| has(Btn::Tool(*t))), "every tool keeps its button");
        let under = o.overflow();
        assert!(under.contains(&Btn::Pdf) && under.contains(&Btn::Scroll));
        // (the three in red stand side by side on the short toolbar too, where they open seconds)
        if DELAYS {
            let at = |b: Btn| bar.items.iter().position(|(x, _)| *x == b).expect("one of the three in red");
            assert_eq!((at(Btn::Record), at(Btn::Gif)), (at(Btn::Delay) + 1, at(Btn::Delay) + 2));
        } else {
            assert!(under.contains(&Btn::Record) && under.contains(&Btn::Gif));
        }
        assert!(under.iter().all(|b| !has(*b)) && !under.contains(&Btn::Copy) && !under.contains(&Btn::Save));
        assert_eq!(bar.items.len() + under.len(), o.groups_all().iter().map(|g| g.len()).sum::<usize>() + 1, "every command, and More");
        // "More" opens the list: on the screen, one row for each command, and not on its button
        assert!(press(&mut o, Btn::More) == Action::None);
        assert!(o.more_open());
        let (list, rows) = o.menu_layout().expect("the list under More");
        assert_eq!(rows.len(), under.len());
        assert!(inside(list, edge), "{sel:?}: the list is at {list:?}");
        assert!(rows.iter().all(|(_, r)| inside(*r, list)));
        for (i, (_, a)) in rows.iter().enumerate() {
            assert!(rows[i + 1..].iter().all(|(_, b)| apart(*a, *b)), "two rows of the list lie on each other");
        }
        let (mx, my) = spot(&o, Btn::More);
        assert!(!list.has(mx, my), "{sel:?}: the list covers its own button");
        // (drawn without trouble, the list open)
        let mut f = vec![0u8; (w * h * 4) as usize];
        o.compose(&mut f, screen);
        // the pointer lights the row it is on, and a click runs it and puts the list away
        let at = rows.iter().find(|(m, _)| *m == Mi::Pdf).map(|(_, r)| mid(*r)).expect("Save as PDF");
        o.mouse_move(at.0, at.1);
        assert_eq!(o.menu_hot(), rows.iter().position(|(m, _)| *m == Mi::Pdf));
        assert!(click(&mut o, at.0, at.1) == Action::SavePdf);
        assert!(!o.more_open() && o.menu.is_none());
        // the keys: Down and Up go through the rows, Enter takes the one reached
        press(&mut o, Btn::More);
        o.mouse_move(sel.l.max(20) + 2, sel.t.max(20) + 2);
        assert_eq!(o.menu_hot(), None);
        o.key_down(Key::Down, false, false);
        assert_eq!(o.menu_hot(), Some(0));
        o.key_down(Key::Down, false, false);
        o.key_down(Key::Down, false, false);
        o.key_down(Key::Up, false, false);
        assert_eq!(o.menu_hot(), Some(1));
        o.key_down(Key::Up, false, false);
        o.key_down(Key::Up, false, false);
        assert_eq!(o.menu_hot(), Some(rows.len() - 1), "Up from the first row goes round to the last");
        o.key_down(Key::Down, false, false);
        let first = rows[0].0;
        let a = o.key_down(Key::Enter, false, false);
        let want = match first {
            Mi::Print => Action::Print,
            Mi::Pdf => Action::SavePdf,
            Mi::Ocr => Action::Ocr,
            Mi::Pin => Action::Pin,
            Mi::Scroll => Action::Scroll,
            Mi::Record => Action::Record,
            _ => Action::Gif,
        };
        assert!(a == want, "Enter runs the first row");
        assert!(!o.more_open());
        // Esc puts the list away and leaves the capture open; so does a second click on More
        press(&mut o, Btn::More);
        assert!(o.key_down(Key::Esc, false, false) == Action::None && !o.more_open() && o.sel.is_some());
        press(&mut o, Btn::More);
        assert!(o.more_open());
        assert!(press(&mut o, Btn::More) == Action::None && !o.more_open());
        // a command under More still has its shortcut
        assert!(o.key_down(Key::Letter(b'L'), true, false) == Action::Scroll);
    }
    // where the whole toolbar fits there is no such button, and the right-click menu is whole
    let mut o = ov();
    assert!(o.overflow().is_empty() && o.layout().unwrap().items.iter().all(|(b, _)| *b != Btn::More));
    o.rbutton_up(600, 400);
    assert_eq!(o.menu_layout().unwrap().1.len(), MENU.len() - 1);
    assert!(!o.more_open());
    // (its rows answer to the arrow keys too)
    o.key_down(Key::Down, false, false);
    assert_eq!(o.menu_hot(), Some(0));
    assert!(o.key_down(Key::Enter, false, false) == Action::Copy);
}

/// The ring opens with its whole entrance the first time and with the right button; after a
/// mark was drawn it comes back by itself with a short fade (140 ms, its icons moving 3 units
/// at most) and its commands work at once.
#[test]
fn the_ring_that_comes_back_after_a_mark_fades_in_at_once() {
    for kind in [radial::Kind::One, radial::Kind::Two] {
        let mut o = overlay_at(1.0);
        o.ring_kind = Some(kind);
        o.animate = true;
        select(&mut o, SEL);
        let whole = o.ring.as_ref().expect("the ring opened").entrance();
        if crate::ui::anim::reduced() {
            // (with less motion asked for it only dissolves, every time)
            assert_eq!(whole.1, 0.0);
            continue;
        }
        assert!((whole.0 - 0.43).abs() < 1e-6 && whole.1 == 10.0, "{whole:?}");
        o.rbutton_up(700, 400);
        assert_eq!(o.ring.as_ref().unwrap().entrance(), whole, "the right button opens it whole");
        o.close_ring();
        o.tool = Tool::Arrow;
        drag(&mut o, (300, 300), (500, 420));
        let back = o.ring.as_ref().expect("the ring is back").entrance();
        assert!(back.0 <= 0.14 + 1e-6 && back.1 <= 3.0 && back.0 > 0.0, "{back:?}");
        // drawn in its first moment without trouble, and a click on Copy at once runs it
        frame(&o);
        let p = act_at(&o, Btn::Copy);
        assert!(click(&mut o, p.0, p.1) == Action::Copy, "{kind:?}");
        // moved aside for a resize and let go, or opened by the right button again: whole
        let mut o = overlay_at(1.0);
        o.ring_kind = Some(kind);
        o.animate = true;
        select(&mut o, SEL);
        o.tool = Tool::Arrow;
        drag(&mut o, (300, 300), (500, 420));
        o.rbutton_up(700, 400);
        assert_eq!(o.ring.as_ref().unwrap().entrance(), whole);
        // by a quarter of a second the ring that came back stands still; the whole entrance
        // is still under way then
        o.close_ring();
        drag(&mut o, (320, 500), (420, 560));
        assert!(o.ring.as_ref().unwrap().entrance().0 <= 0.14 + 1e-6);
        o.mouse_move(0, 0);
        std::thread::sleep(std::time::Duration::from_millis(260));
        o.tick();
        assert!(!o.ring.as_ref().unwrap().busy(), "{kind:?}: still moving after 260 ms");
    }
}

/// From the list under "More", a recording with marks placed says once that the marks are not
/// kept, with the list still open, and a second click on the same row goes on. (Closed, the
/// list's button had to be clicked again, which took the warning back: it was said again.)
#[test]
fn from_the_list_under_more_a_recording_warns_once_and_then_goes_on() {
    let (w, h) = (1280, 720);
    let screen = R { l: 0, t: 0, r: w, b: h };
    for (mi, act, btn) in [(Mi::Record, Action::Record, Btn::Record), (Mi::Gif, Action::Gif, Btn::Gif), (Mi::Scroll, Action::Scroll, Btn::Scroll)] {
        let shot = Shot { x: 0, y: 0, w, h, px: vec![40; (w * h * 4) as usize] };
        let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![screen], COLORS[0], 5.0);
        select(&mut o, R { l: 200, t: 100, r: 900, b: 400 });
        // (where the three in red keep their buttons, a recording is not in the list)
        if !o.overflow().contains(&btn) {
            assert!(DELAYS && trio(btn));
            continue;
        }
        o.marks.push(Mark::Rect { l: 250.0, t: 150.0, r: 400.0, b: 300.0, color: COLORS[0], width: 4.0 });
        press(&mut o, Btn::More);
        let row = |o: &Overlay| o.menu_layout().and_then(|(_, rows)| rows.into_iter().find(|(m, _)| *m == mi)).map(|(_, r)| mid(r)).expect("the row");
        let at = row(&o);
        o.mouse_move(at.0, at.1);
        assert!(click(&mut o, at.0, at.1) == Action::None, "{btn:?}: the first click only warns");
        assert_eq!(o.warned, Some(btn));
        assert!(o.more_open(), "{btn:?}: the list stays open");
        let mut f = vec![0u8; (w * h * 4) as usize];
        o.compose(&mut f, screen);
        let at = row(&o);
        assert!(click(&mut o, at.0, at.1) == act, "{btn:?}: the second click goes on");
        assert_eq!(o.warned, None);
    }
}

/// A screen too small for the ring with its options and the palette together (1280 by 720 at
/// 200 %): the palette still never covers the dot that opened it, and covers as few of the
/// options as the screen allows (at most a quarter of them).
#[test]
fn on_a_tiny_screen_the_palette_covers_least_of_what_matters() {
    let (w, h) = (1280, 720);
    let screen = R { l: 0, t: 0, r: w, b: h };
    for kind in [radial::Kind::One, radial::Kind::Two] {
        for corner in 0..4 {
            let shot = Shot { x: 0, y: 0, w, h, px: vec![40; (w * h * 4) as usize] };
            let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![screen], COLORS[0], 5.0);
            o.ring_kind = Some(kind);
            let sel = [R { l: 20, t: 20, r: 620, b: 320 }, R { l: 660, t: 20, r: 1260, b: 320 }, R { l: 20, t: 400, r: 620, b: 700 }, R { l: 660, t: 400, r: 1260, b: 700 }][corner];
            select(&mut o, sel);
            o.tool = Tool::Arrow;
            let at = [(sel.l + 5, sel.t + 5), (sel.r - 5, sel.t + 5), (sel.l + 5, sel.b - 5), (sel.r - 5, sel.b - 5)][corner];
            o.rbutton_up(at.0, at.1);
            o.palette = true;
            o.refresh();
            let what = format!("{kind:?} in corner {corner}");
            let Some(p) = o.palette_parts().map(|p| p.rect) else { panic!("no palette: {what}") };
            assert!(inside(p, screen), "{what}: {p:?} is off the screen");
            let r = o.ring.as_ref().unwrap();
            let opts = r.opts.as_ref().expect("the options are open");
            let opt_mid = if kind == radial::Kind::One { 117.0 } else { 208.0 };
            let (mut under, mut all) = (0, 0);
            for (b, a0, a1) in &opts.segs {
                let (x, y) = polar(&o, (a0 + a1) / 2.0, opt_mid);
                if *b == Btn::Palette {
                    assert!(!p.has(x, y), "{what}: the palette covers its own dot");
                }
                all += 1;
                under += p.has(x, y) as i32;
            }
            assert!(under * 4 <= all, "{what}: {under} of {all} options under the palette");
        }
    }
}

/// The size chosen in Settings > Appearance makes the toolbar, its row, the colour panel and the
/// rings smaller or larger together, and leaves the selection's own handles as they are.
#[test]
fn the_menus_size_scales_the_toolbar_and_the_rings_together() {
    let measure = |k: f32, kind: Option<radial::Kind>| {
        let mut o = ov();
        o.look.size = k;
        o.ring_kind = kind;
        o.tool = Tool::Arrow;
        o.palette = kind.is_none();
        o.refresh();
        match kind {
            None => {
                let bar = o.layout().unwrap().rect;
                let row = o.row_layout().unwrap().rect;
                let pal = o.palette_parts().unwrap().rect;
                (bar.h() as f32, row.h() as f32, pal.w() as f32)
            }
            Some(_) => {
                o.rbutton_up(600, 400);
                let e = o.ring_extent().unwrap();
                (e.w() as f32, 0.0, 0.0)
            }
        }
    };
    // (below 75 % the toolbar's buttons keep to `CELL_MIN`, so it is not as low as its size
    // says: `at_a_small_menu_size_the_buttons_are_still_24_units_to_press`)
    let (b1, r1, p1) = measure(1.0, None);
    for k in [0.8f32, 1.2, 1.5] {
        let (b, r, p) = measure(k, None);
        assert!((b / b1 - k).abs() < 0.06 && (r / r1 - k).abs() < 0.06 && (p / p1 - k).abs() < 0.08, "toolbar at {k}: {b}/{b1}, {r}/{r1}, {p}/{p1}");
    }
    for kind in [radial::Kind::One, radial::Kind::Two] {
        let (e1, _, _) = measure(1.0, Some(kind));
        let (e, _, _) = measure(0.6, Some(kind));
        assert!((e / e1 - 0.6).abs() < 0.08, "{kind:?}: {e}/{e1}");
    }
    // the settings slider: 50 to 150 in steps of 5, from end to end of its track
    let track = [100.0, 0.0, 190.0, 42.0];
    assert_eq!(crate::ui::settings::menu_size_at(track, 0.0), 50);
    assert_eq!(crate::ui::settings::menu_size_at(track, 400.0), 150);
    assert_eq!(crate::ui::settings::menu_size_at(track, 195.0), 100);
    assert_eq!(crate::ui::settings::menu_size_at(track, 140.0) % 5, 0);
    assert_eq!(radial::size_of(20), 0.5);
    assert_eq!(radial::size_of(400), 1.5);
}

/// How long the frames of opening the ring and of the toolbar's hover take on a 4K screen at
/// 200 %, at 100 and 150 % menu size: for 120 frames a second each must be under 8.3 ms.
/// (`cargo test --release open_frame_time -- --ignored --nocapture`)
#[test]
#[ignore]
fn open_frame_time() {
    let (w, h) = (3840, 2160);
    for size in [1.0f32, 1.4, 1.5] {
        for kind in [Some(radial::Kind::One), Some(radial::Kind::Two), None] {
            let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() };
            let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
            o.look.size = size;
            o.ring_kind = kind;
            o.animate = true;
            let mut frame = vec![0u8; (w * h * 4) as usize];
            select(&mut o, R { l: 600, t: 400, r: 2000, b: 1300 });
            o.compose(&mut frame, o.bounds());
            let mut times = Vec::new();
            if kind.is_some() {
                // the opening: frames as fast as they come for half a second
                o.rbutton_up(1800, 1100);
                let t = std::time::Instant::now();
                while t.elapsed().as_secs_f32() < 0.5 {
                    o.tick();
                    let e = o.ring_extent().unwrap();
                    let t0 = std::time::Instant::now();
                    o.compose(&mut frame, e);
                    times.push(t0.elapsed().as_secs_f64() * 1000.0);
                }
            } else {
                // the toolbar: the pointer gliding along it
                let bar = o.layout().unwrap().rect;
                for k in 0..40 {
                    o.mouse_move(bar.l + 20 + k * (bar.w() - 40) / 40, (bar.t + bar.b) / 2);
                    o.tick();
                    // (only what changed is drawn again, as the window does)
                    let Some(dirty) = o.take_inval() else { continue };
                    let t0 = std::time::Instant::now();
                    o.compose(&mut frame, dirty);
                    times.push(t0.elapsed().as_secs_f64() * 1000.0);
                }
            }
            times.sort_by(|a, b| a.total_cmp(b));
            eprintln!("{:?} at {size}: {} frames, median {:.1} ms, 90th {:.1} ms, worst {:.1} ms", kind, times.len(), times[times.len() / 2], times[times.len() * 9 / 10], times[times.len() - 1]);
        }
    }
}

/// With the round menu, a text being typed is part of what the ring then copies: a right-click
/// brings the ring back, and the text becomes a mark first (it was left out of the copy).
#[test]
fn a_text_typed_is_in_the_copy_made_from_the_ring() {
    let mut o = ring_ov(radial::Kind::Two);
    o.close_ring();
    o.tool = Tool::Text;
    click(&mut o, 400, 300);
    type_text(&mut o, "Hi");
    assert!(o.typing.is_some());
    o.rbutton_up(600, 400);
    assert!(o.typing.is_none(), "the text is a mark now");
    assert!(o.marks.iter().any(|m| matches!(m, Mark::Text { text, .. } if text == "Hi")));
    let n = o.marks.len();
    // and Undo from the ring takes it away once, not twice over an edit
    o.undo();
    assert_eq!(o.marks.len(), n - 1);
}

/// With the eyedropper out, the arrows move the point it samples and Enter takes the colour
/// there, as a click would (Enter copied the whole capture, the arrows moved the selection).
#[test]
fn the_eyedropper_works_by_keyboard() {
    let mut o = ov();
    let sel = o.sel;
    o.dropper = true;
    o.mouse_move(400, 300);
    o.key_down(Key::Right, false, false);
    o.key_down(Key::Down, false, true);
    assert_eq!(o.mouse, (401, 310));
    assert_eq!(o.sel, sel, "the selection stays where it was");
    let want = o.color_at(401, 310).unwrap();
    assert_eq!(o.key_down(Key::Enter, false, false), Action::None, "Enter does not copy");
    assert!(!o.dropper);
    assert_eq!(o.color, want);
    assert_eq!(o.sel, sel);
}

/// The blurred picture kept behind the toolbar's glass follows a mark moved under it: the same
/// frame drawn with the kept picture thrown away is the same (it showed the mark at its old
/// place while it was dragged).
#[test]
fn the_toolbar_glass_follows_a_mark_moved_under_it() {
    let mut o = ov();
    // (the whole screen chosen: the toolbar lies over the picture, and marks under it show)
    let all = o.bounds();
    select(&mut o, all);
    o.refresh();
    let bar = o.layout().unwrap().rect;
    let (w, h) = (o.shot.w, o.shot.h);
    o.marks.push(Mark::Rect { l: (bar.l - 40) as f32, t: (bar.t - 10) as f32, r: (bar.l + 120) as f32, b: (bar.b + 10) as f32, color: COLORS[0], width: 30.0 });
    let mut f = vec![0u8; (w * h * 4) as usize];
    o.compose(&mut f, o.bounds());
    o.compose(&mut f, o.bounds());
    // (moved as a drag moves it: no new step of history, the same number of marks)
    if let Mark::Rect { l, r, .. } = &mut o.marks[0] {
        *l += 300.0;
        *r += 300.0;
    }
    o.compose(&mut f, o.bounds());
    *o.bar_under.borrow_mut() = None;
    let mut fresh = vec![0u8; (w * h * 4) as usize];
    o.compose(&mut fresh, o.bounds());
    let row = (w * 4) as usize;
    let mut differ = 0;
    for y in bar.t.max(0)..bar.b.min(h) {
        let a = y as usize * row + bar.l.max(0) as usize * 4;
        let e = y as usize * row + bar.r.min(w) as usize * 4;
        differ += f[a..e].iter().zip(&fresh[a..e]).filter(|(p, q)| p != q).count();
    }
    assert_eq!(differ, 0, "the toolbar's glass shows the mark where it was");
}

/// On a small screen at a large menu size the toolbar is made as small as fits, its less used
/// commands under "More": every button on the screen (Close and "More" ran off it).
#[test]
fn on_a_small_screen_at_a_large_size_the_toolbar_still_fits() {
    let (w, h) = (1280, 720);
    let screen = R { l: 0, t: 0, r: w, b: h };
    for size in [1.0f32, 1.4, 1.5] {
        let shot = Shot { x: 0, y: 0, w, h, px: vec![40; (w * h * 4) as usize] };
        let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![screen], COLORS[0], 5.0);
        o.look.size = size;
        for sel in [R { l: 200, t: 100, r: 900, b: 400 }, R { l: 0, t: 0, r: w, b: h }, R { l: 900, t: 500, r: 1270, b: 700 }] {
            select(&mut o, sel);
            let bar = o.layout().expect("the toolbar");
            assert!(bar.items.iter().all(|(_, r)| r.l >= 0 && r.r <= w && r.t >= 0 && r.b <= h), "at {size}, {sel:?}: a button off the screen, {:?}", bar.rect);
            assert!(bar.items.iter().any(|(b, _)| *b == Btn::Close) && bar.items.iter().any(|(b, _)| *b == Btn::More));
        }
    }
}

/// At a menu size of 60 % (and 50 %) every button of the toolbar and every part of its row is
/// still at least 24 of the screen's units to press, in both directions; the icons are as
/// small as the size says. From 75 % on a button is 32 units of the menu's size, as before.
#[test]
fn at_a_small_menu_size_the_buttons_are_still_24_units_to_press() {
    for scale in [1.0f32, 1.5, 2.0] {
        for size in [0.5f32, 0.6, 0.7, 0.75, 1.0, 1.4] {
            let mut o = overlay_at(scale);
            o.look.size = size;
            select(&mut o, SEL);
            o.tool = Tool::Arrow;
            o.refresh();
            let least = (CELL_MIN * scale).round() as i32;
            let bar = o.layout().expect("the toolbar");
            let row = o.row_layout().expect("the tool's row");
            for (b, r) in bar.items.iter().chain(&row.items) {
                assert!(r.w() >= least && r.h() >= least, "{b:?} is {} by {} at {scale} and {size}", r.w(), r.h());
            }
            // (and each is found where it is drawn)
            for (b, r) in &bar.items {
                assert_eq!(o.bar_hit((r.l + r.r) / 2, (r.t + r.b) / 2).0, Some(*b));
            }
            let want = (32.0 * scale * size).round() as i32;
            assert_eq!(o.cell(), want.max(least));
            assert_eq!(bar.items[0].1.w(), o.cell());
            if size >= 0.75 {
                assert_eq!(o.cell(), o.ux(32.0), "from 75 % on nothing changes");
            }
            // (the toolbar is on the screen)
            assert!(bar.rect.l >= 0 && bar.rect.r <= SW && bar.rect.t >= 0 && bar.rect.b <= SH, "{:?} at {scale} and {size}", bar.rect);
        }
    }
    // On a screen too small for the toolbar with such buttons, it fits before all else.
    let (w, h) = (640, 400);
    let shot = Shot { x: 0, y: 0, w, h, px: vec![40; (w * h * 4) as usize] };
    let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
    o.look.size = 0.5;
    select(&mut o, R { l: 100, t: 60, r: 500, b: 300 });
    let bar = o.layout().expect("the toolbar");
    assert!(bar.items.iter().all(|(_, r)| r.l >= 0 && r.r <= w && r.t >= 0 && r.b <= h), "{:?}", bar.rect);
}

/// The first time ever that a click in the ring's middle hides it, a line where it was says
/// that a right-click brings it back; the next click or key takes the line away, the settings
/// remember it, and it is never said again.
#[test]
fn the_hint_that_a_right_click_brings_the_ring_back_is_said_once() {
    crate::config::update(|c| c.ring_hint_seen = false);
    let mut o = ring_ov(radial::Kind::Two);
    let (cx, cy) = o.ring.as_ref().map(|r| (r.cx, r.cy)).unwrap();
    assert!(o.ring_hint.is_none() && o.ring_hint_rect().is_none());
    click(&mut o, cx, cy);
    assert!(!o.ring_live(), "the click in the middle hid the ring");
    assert_eq!(o.ring_hint, Some((cx, cy)));
    assert!(crate::config::get().ring_hint_seen, "and the settings remember that it was said");
    // (it stands where the ring was, on the screen, and is part of what is drawn)
    let r = o.ring_hint_rect().expect("the hint");
    let b = o.bounds();
    assert!(r.l >= b.l && r.r <= b.r && r.t >= b.t && r.b <= b.b && r.w() > 0);
    let mut with = vec![0u8; (SW * SH * 4) as usize];
    o.compose(&mut with, o.bounds());
    // the right-click brings the ring back, and the line goes
    o.rbutton_up(cx - 40, cy - 40);
    assert!(o.ring_live() && o.ring_hint.is_none());
    assert_eq!(o.take_inval(), Some(o.bounds()), "all of it is drawn again without the line");
    // hidden again: nothing is said a second time, in this capture or the next
    let (cx, cy) = o.ring.as_ref().map(|r| (r.cx, r.cy)).unwrap();
    click(&mut o, cx, cy);
    assert!(!o.ring_live() && o.ring_hint.is_none());
    let mut without = vec![0u8; (SW * SH * 4) as usize];
    o.compose(&mut without, o.bounds());
    let row = (SW * 4) as usize;
    let differ = (r.t..r.b).any(|y| with[y as usize * row + r.l as usize * 4..y as usize * row + r.r as usize * 4] != without[y as usize * row + r.l as usize * 4..y as usize * row + r.r as usize * 4]);
    assert!(differ, "the line was drawn while it stood");
    let mut next = ring_ov(radial::Kind::One);
    let (cx, cy) = next.ring.as_ref().map(|r| (r.cx, r.cy)).unwrap();
    click(&mut next, cx, cy);
    assert!(next.ring_hint.is_none());
    // a key takes it away too
    crate::config::update(|c| c.ring_hint_seen = false);
    let mut o = ring_ov(radial::Kind::Two);
    let (cx, cy) = o.ring.as_ref().map(|r| (r.cx, r.cy)).unwrap();
    click(&mut o, cx, cy);
    assert!(o.ring_hint.is_some());
    o.key_down(Key::Left, false, false);
    assert!(o.ring_hint.is_none());
}

/// Until a colour has been picked, the row under "Recent" holds a line of words and no empty
/// places; with one picked, that colour and the places still free. The panel is as large
/// either way, and the line fits it.
#[test]
fn the_empty_recent_row_says_what_fills_it() {
    for scale in [1.0f32, 1.5, 2.0] {
        for size in [0.6f32, 1.0, 1.4] {
            let mut o = overlay_at(scale);
            o.look.size = size;
            select(&mut o, SEL);
            o.tool = Tool::Arrow;
            o.recent = Vec::new();
            o.palette = true;
            o.refresh();
            let none = o.palette_parts().expect("the palette");
            assert!(none.empty.is_empty() && none.dots.len() == colors::PALETTE.len());
            let wide = crate::text::measure(colors::RECENT_NONE, Font::Small, o.ui()).0;
            assert!(none.label.0 + wide <= none.rect.r - o.ux(6.0), "the line is {wide} wide in {} at {scale} and {size}", none.rect.w());
            o.recent = vec![0x123456];
            let one = o.palette_parts().expect("the palette");
            assert_eq!((one.rect.w(), one.rect.h()), (none.rect.w(), none.rect.h()), "the panel keeps its size");
            assert_eq!(one.dots.len(), colors::PALETTE.len() + 1);
            assert_eq!(one.empty.len(), crate::config::RECENT_COLORS - 1);
        }
    }
}

/// What records is red in the list under "More" too, as on the toolbar.
#[test]
fn the_names_in_the_menu_are_the_commands_own() {
    let o = ov();
    let rows = o.menu_rows();
    let name = |m: Mi| rows.iter().find(|(x, _, _)| *x == m).map(|(_, n, _)| *n);
    assert_eq!(name(Mi::Ocr), Some(names::OCR));
    assert_eq!(name(Mi::Scroll), Some(names::SCROLL));
    assert_eq!(name(Mi::Pin), Some(names::PIN));
    assert_eq!(name(Mi::Record), Some(names::RECORD));
}

/// Where the frame painted in parts differs from the frame painted whole: how many pixels,
/// and the box around them.
fn leftovers(o: &Overlay, f: &[u8]) -> (usize, Option<R>) {
    // (drawn afresh: a picture the ring kept of itself must not stand for what is there now)
    if let Some(r) = &o.ring {
        r.forget_kept();
    }
    let whole = frame(o);
    let (mut n, mut b): (usize, Option<R>) = (0, None);
    for (i, (a, w)) in f.chunks_exact(4).zip(whole.chunks_exact(4)).enumerate() {
        if (0..3).any(|k| (a[k] as i32 - w[k] as i32).abs() > 3) {
            n += 1;
            let (x, y) = (i as i32 % SW, i as i32 / SW);
            b = Some(match b {
                Some(r) => R { l: r.l.min(x), t: r.t.min(y), r: r.r.max(x + 1), b: r.b.max(y + 1) },
                None => R { l: x, t: y, r: x + 1, b: y + 1 },
            });
        }
    }
    (n, b)
}

/// The window as Windows shows it: the overlay paints its frame, and the screen gets only the
/// parts the window asked to have painted (`take_inval` after each message), as `WM_PAINT`
/// copies only its rectangle.
struct Screen {
    frame: Vec<u8>,
    shown: Vec<u8>,
    asked: Vec<R>,
    /// The theme everything was painted in, and whether another test running meanwhile
    /// changed it (it is the program's own, shared): then what is shown proves nothing.
    theme: u8,
    spoiled: bool,
}

impl Screen {
    fn new(o: &mut Overlay) -> Screen {
        let mut frame = frame(o);
        o.update_frame(&mut frame);
        let _ = o.take_inval();
        Screen { shown: frame.clone(), frame, asked: Vec::new(), theme: crate::draw::theme(), spoiled: false }
    }
    /// After a message: what the window asks to have painted.
    fn message(&mut self, o: &mut Overlay) {
        if let Some(r) = o.take_inval() {
            self.asked.push(r);
        }
    }
    /// The system paints: the frame is brought up to date and the asked parts are shown.
    fn paint(&mut self, o: &mut Overlay) {
        self.spoiled |= crate::draw::theme() != self.theme;
        if self.asked.is_empty() {
            return;
        }
        o.update_frame(&mut self.frame);
        // (Windows paints the bounding box of the update region at once)
        let r = self.asked.drain(..).reduce(|a, c| R { l: a.l.min(c.l), t: a.t.min(c.t), r: a.r.max(c.r), b: a.b.max(c.b) }).unwrap();
        for y in r.t.max(0)..r.b.min(SH) {
            let (a, e) = (((y * SW + r.l.max(0)) * 4) as usize, ((y * SW + r.r.min(SW)) * 4) as usize);
            if e > a {
                self.shown[a..e].copy_from_slice(&self.frame[a..e]);
            }
        }
    }
    /// Frames for at least `ms` milliseconds and until nothing moves (as the window stops its
    /// frames then, after one last tick).
    fn run(&mut self, o: &mut Overlay, ms: u64) {
        let t0 = std::time::Instant::now();
        while t0.elapsed().as_millis() < ms as u128 || (o.animating() && t0.elapsed().as_secs() < 4) {
            o.tick();
            self.message(o);
            self.paint(o);
            std::thread::sleep(std::time::Duration::from_millis(std::env::var("SKYSHOT_TEST_FRAME_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(8)));
        }
        o.tick();
        self.message(o);
        self.paint(o);
    }
    /// Frames for `ms` milliseconds, whether or not something still moves.
    fn run_for(&mut self, o: &mut Overlay, ms: u64) {
        let t0 = std::time::Instant::now();
        while t0.elapsed().as_millis() < ms as u128 {
            o.tick();
            self.message(o);
            self.paint(o);
            std::thread::sleep(std::time::Duration::from_millis(std::env::var("SKYSHOT_TEST_FRAME_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(8)));
        }
    }
    fn glide(&mut self, o: &mut Overlay, to: (i32, i32)) {
        let from = o.mouse;
        for k in 1..=4 {
            o.mouse_move(from.0 + (to.0 - from.0) * k / 4, from.1 + (to.1 - from.1) * k / 4);
            self.message(o);
        }
        self.paint(o);
    }
}

/// Takes the pointer round the ring (`kind`, at `scale` with the menu at `size`), as a hand
/// does: over Mark up and its tools, resting on tools till their options open, off to the
/// commands, out of the ring and back. With `quick` the pointer moves on before anything has
/// settled. After each move (or, when quick, at the end) the screen must show exactly what a
/// whole paint shows; the first place it does not is returned.
fn ring_route_on_screen(kind: radial::Kind, scale: f32, size: f32, quick: bool) -> Result<(), (bool, String)> {
    let mut o = overlay_at(scale);
    o.animate = true;
    o.look.size = size;
    o.ring_kind = Some(kind);
    select(&mut o, SEL);
    let mut s = Screen::new(&mut o);
    s.run(&mut o, 300);
    let acts = o.ring.as_ref().unwrap().acts.clone();
    let (cx, cy) = { let r = o.ring.as_ref().unwrap(); (r.cx, r.cy) };
    let mut route: Vec<(String, (i32, i32))> = Vec::new();
    for b in [radial::MARKUP, Btn::Copy, radial::MARKUP, Btn::Save, Btn::Close, radial::MARKUP, Btn::Gif, Btn::Copy, radial::MARKUP, Btn::Pin, radial::MARKUP, Btn::Undo] {
        if acts.contains(&b) {
            route.push((format!("{b:?}"), act_at(&o, b)));
        }
    }
    // (a tool's options opened by resting on it, then left for a command)
    let g = if kind == radial::Kind::Two { (138.0 + 182.0) / 2.0 } else { (47.0 + 91.0) / 2.0 };
    for k in [0usize, 2, 5, 6] {
        if kind == radial::Kind::Two {
            route.push(("Mark up again".into(), act_at(&o, radial::MARKUP)));
        }
        let ang = o.ring.as_ref().unwrap().tool_angle(k);
        let r = o.ring.as_ref().unwrap();
        let a = ang.to_radians();
        let k_at = ((r.cx as f32 + a.cos() * g * o.ui()).round() as i32, (r.cy as f32 + a.sin() * g * o.ui()).round() as i32);
        route.push((format!("tool {k}"), k_at));
        route.push(("Copy after options".into(), act_at(&o, Btn::Copy)));
    }
    route.push(("outside".into(), (cx - 500, cy - 400)));
    route.push(("middle".into(), (cx, cy)));
    let check = |o: &Overlay, s: &Screen, name: &str| -> Result<(), (bool, String)> {
        // (a glow that breathes round one of the seconds the pointer came to rest on never
        // stands still: a whole paint a moment after the last frame is a moment further on)
        if o.ring.as_ref().and_then(|r| r.beat()).is_some() {
            return Ok(());
        }
        let (n, bx) = leftovers(o, &s.shown);
        if n == 0 {
            return Ok(());
        }
        let spoiled = s.spoiled || crate::draw::theme() != s.theme;
        // (`SKYSHOT_TEST_LEFTOVERS=folder`: the screen and a whole paint of every failing check
        // are written there, to see what was left; `SKYSHOT_TEST_FRAME_MS` sets the time between
        // frames, to play a slow machine)
        if let Ok(dir) = std::env::var("SKYSHOT_TEST_LEFTOVERS") {
            let k = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
            for (img, nm) in [(s.shown.clone(), "shown"), (frame(o), "whole")] {
                let full = crate::output::Shot { x: 0, y: 0, w: SW, h: SH, px: img };
                if let Some(d) = crate::output::encode_png(&crate::output::crop(&full, 0, 0, SW, SH, &[]).unwrap()) {
                    let _ = std::fs::write(format!("{dir}/{k}-{nm}-{spoiled}.png"), d);
                }
            }
            let _ = std::fs::write(format!("{dir}/{k}-why.txt"), format!("{name} {bx:?} {n}"));
        }
        Err((spoiled, format!("{kind:?} at {scale} and {size}: after {name}, {n} pixels on the screen differ from a whole paint, in {bx:?} (in the frame itself: {:?}; ring at {:?}, extent {:?})", leftovers(o, &s.frame), o.ring.as_ref().map(|r| (r.cx, r.cy)), o.ring_extent())))
    };
    for (name, p) in route {
        s.glide(&mut o, p);
        if quick {
            s.run_for(&mut o, if name.starts_with("tool") { 380 } else { 70 });
        } else {
            s.run(&mut o, 300);
            check(&o, &s, &name)?;
        }
    }
    s.run(&mut o, 300);
    check(&o, &s, "the last move")
}

/// Runs a route till it holds. A run in which another test changed the theme meanwhile (it is
/// the whole program's) proves nothing and is run again; a part left unpainted is left every
/// time, so two runs that fail cleanly fail the test (one alone may be a machine too busy).
fn ring_route_holds(kind: radial::Kind, scale: f32, size: f32, quick: bool) {
    let (mut failed, mut last) = (0, String::new());
    for _ in 0..12 {
        match ring_route_on_screen(kind, scale, size, quick) {
            Ok(()) => return,
            Err((true, e)) => last = e,
            Err((false, e)) => {
                failed += 1;
                last = e;
                if failed == 2 {
                    break;
                }
            }
        }
    }
    panic!("{last}");
}

#[test]
fn the_ring_on_the_screen_leaves_nothing_behind() {
    // (on the screen an empty tile stayed above the compact ring once Mark up's tools folded
    // away: the ring put back a picture it had kept of an arc all but folded, as the same as
    // none. And bits of a ring of options stayed beside it: the part painted again did not
    // reach as far as the options folding away)
    for kind in [radial::Kind::Two, radial::Kind::One] {
        ring_route_holds(kind, 1.0, 1.0, false);
    }
}

#[test]
fn the_ring_on_a_large_screen_leaves_nothing_behind_even_in_a_hurry() {
    ring_route_holds(radial::Kind::Two, 2.0, 1.0, true);
    ring_route_holds(radial::Kind::One, 2.0, 1.0, true);
    ring_route_holds(radial::Kind::Two, 1.0, 1.5, true);
    ring_route_holds(radial::Kind::One, 1.5, 0.6, true);
}

#[test]
fn icons_with_a_direction_follow_the_ring_and_the_others_stand_upright() {
    use crate::draw::Icon;
    // (drawn pointing up and right; along the ring, the way a clock's hands go: right at the
    // top, down on the right, left at the bottom, up on the left)
    for icon in [Icon::Arrow, Icon::Double, Icon::Line] {
        assert_eq!(radial::icon_turn(icon, -90.0), 45.0);
        assert_eq!(radial::icon_turn(icon, 0.0), 135.0);
        assert_eq!(radial::icon_turn(icon, 90.0), -135.0);
        assert_eq!(radial::icon_turn(icon, 180.0), -45.0);
        for ang in (-180..=270).step_by(15) {
            let t = radial::icon_turn(icon, ang as f32);
            assert!((-180.0..180.0).contains(&t), "{ang} turns it {t}");
        }
    }
    for icon in [Icon::Copy, Icon::Save, Icon::Pen, Icon::Text, Icon::Undo] {
        assert_eq!(radial::icon_turn(icon, 0.0), 0.0);
    }
}

// ---------------------------------------------------------------- delay capture and the countdown

/// Delay capture, Record and GIF stand side by side in that order, between Whole page and
/// Close, in the toolbar and in both rings; and "Most used first" never moves them or Close:
/// the others arrange themselves in the places around them.
#[test]
fn the_three_in_red_keep_their_places_whatever_is_used_most() {
    let rank: Vec<String> = ["gif", "video", "page", "pin", "copy"].iter().map(|s| s.to_string()).collect();
    let list = vec![Btn::Copy, Btn::Save, Btn::Pin, Btn::Pdf, radial::MARKUP, Btn::Undo, Btn::Scroll, Btn::Delay, Btn::Record, Btn::Gif, Btn::Close];
    let v = radial::by_rank(list.clone(), &rank);
    assert_eq!(v, vec![Btn::Scroll, Btn::Pin, Btn::Copy, Btn::Save, Btn::Pdf, radial::MARKUP, Btn::Undo, Btn::Delay, Btn::Record, Btn::Gif, Btn::Close]);
    for (i, b) in list.iter().enumerate() {
        if trio(*b) || *b == Btn::Close {
            assert_eq!(v[i], *b, "{b:?} keeps its place");
        }
    }
    // (wherever they stand in a list, not only at its end)
    assert_eq!(radial::by_rank(vec![Btn::Delay, Btn::Copy, Btn::Record, Btn::Pin, Btn::Gif, Btn::Close, Btn::Save], &rank), vec![Btn::Delay, Btn::Pin, Btn::Record, Btn::Copy, Btn::Gif, Btn::Close, Btn::Save]);
    if !DELAYS {
        return;
    }
    let side_by_side = |acts: &[Btn]| {
        let i = acts.iter().position(|b| *b == Btn::Delay).expect("Delay capture is there");
        assert_eq!(acts[i..i + 3], [Btn::Delay, Btn::Record, Btn::Gif]);
        i
    };
    for order in [false, true] {
        config::update(|c| {
            c.menu_uses.clear();
            for (n, k) in [("gif", 9), ("page", 8), ("video", 7), ("backdrop", 6), ("save", 5)] {
                c.menu_uses.insert(n.into(), k);
            }
            c.menu_ranked.clear();
            c.menu_ranked_day = 0;
        });
        for kind in [radial::Kind::One, radial::Kind::Two] {
            let mut o = overlay_at(1.0);
            o.ring_kind = Some(kind);
            o.look.order = order;
            select(&mut o, SEL);
            let acts = o.ring.as_ref().unwrap().acts.clone();
            let i = side_by_side(&acts);
            assert_eq!((i + 3, acts[i + 3]), (acts.len() - 1, Btn::Close), "then Close, the last");
            // (Whole page and Backdrop right before them, whatever is used most: the five
            // that open a band of choices are neighbours on a ring, and stay so)
            let before: Vec<Btn> = [Btn::Scroll, Btn::Backdrop].into_iter().filter(|b| *b != Btn::Backdrop || BACKDROPS).collect();
            assert_eq!(acts[i - before.len()..i], before[..], "{kind:?}, most used first {order}");
            if order {
                let at = |b: Btn| acts.iter().position(|x| *x == b).unwrap();
                assert!(at(Btn::Save) < at(Btn::Copy), "the others by use: Save before Copy");
            } else {
                assert_eq!(acts, o.ring_acts(kind));
            }
        }
        let mut o = overlay_at(1.0);
        o.look.order = order;
        select(&mut o, SEL);
        let items: Vec<Btn> = o.layout().unwrap().items.iter().map(|(b, _)| *b).collect();
        let i = side_by_side(&items);
        assert_eq!(items[i + 3], Btn::Close);
        if order {
            let at = |b: Btn| items.iter().position(|x| *x == b).unwrap();
            assert!(at(Btn::Save) < at(Btn::Copy), "the others by use: Save before Copy");
            // (the toolbar is as it was: there Whole page and Backdrop go by use as the rest)
            assert_eq!(items[at(Btn::Tool(Tool::Focus)) + 1..].iter().filter(|b| matches!(b, Btn::Scroll | Btn::Backdrop | Btn::Save | Btn::Copy)).copied().collect::<Vec<_>>(), [Btn::Scroll, Btn::Backdrop, Btn::Save, Btn::Copy].into_iter().filter(|b| *b != Btn::Backdrop || BACKDROPS).collect::<Vec<_>>());
        } else {
            let at = |b: Btn| items.iter().position(|x| *x == b).unwrap();
            assert!(at(Btn::Copy) < at(Btn::Scroll) && at(Btn::Scroll) + 1 == i, "the toolbar's own order: {items:?}");
        }
    }
    config::update(|c| {
        c.menu_uses.clear();
        c.menu_ranked.clear();
        c.menu_ranked_day = 0;
    });
}

/// Pointing at one of the three in red opens its seconds: "now" first, then 3, 5 and 10 s. On
/// the ring with tools "now" lies at the pointer's own angle. Record and GIF still start at once
/// by a plain click; Delay capture never captures by itself.
#[test]
fn the_seconds_open_with_now_first_and_delay_capture_never_captures_by_itself() {
    if !DELAYS {
        return;
    }
    // (and, where this system records sound, the computer's and the microphone after them)
    let chips = crate::ui::overlay::chips(Btn::Record);
    assert_eq!(chips[..4], [Btn::Now, Btn::Secs(3), Btn::Secs(5), Btn::Secs(10)]);
    for kind in [radial::Kind::One, radial::Kind::Two] {
        // a plain click on Record starts at once, as it always did
        let mut o = ring_ov(kind);
        let p = act_at(&o, Btn::Record);
        glide_to(&mut o, p);
        assert_eq!(click(&mut o, p.0, p.1), Action::Record, "{kind:?}");
        // resting on it opens its seconds
        let mut o = ring_ov(kind);
        let r = o.ring.as_ref().unwrap();
        let own = r.act_angle(r.acts.iter().position(|b| *b == Btn::Record).unwrap());
        // (a little off the command's middle, to see where "now" goes)
        let p = polar(&o, own + 5.0, 110.0);
        glide_to(&mut o, p);
        o.tick();
        let opts = o.ring.as_ref().unwrap().opts.clone().expect("the seconds are open");
        assert_eq!(opts.cmd, Some(Btn::Record));
        assert_eq!(opts.segs.iter().map(|s| s.0).collect::<Vec<_>>(), chips);
        let now_at = (opts.segs[0].1 + opts.segs[0].2) / 2.0;
        match kind {
            radial::Kind::One => assert!((now_at - (own + 5.0)).abs() < 1.5, "now lies under the pointer: {now_at} against {}", own + 5.0),
            radial::Kind::Two => assert!((now_at - own).abs() < 0.01, "now lies at the command"),
        }
        assert!(opts.segs.windows(2).all(|w| w[1].1 >= w[0].2 - 0.01), "clockwise, one after the other");
        assert_eq!(o.chips_of(), Some(Btn::Record));
        // "now" starts it at once
        let (c0, c1) = match kind {
            radial::Kind::One => (97.0, 137.0),
            radial::Kind::Two => (138.0, 182.0),
        };
        let q = polar(&o, now_at, (c0 + c1) / 2.0);
        glide_to(&mut o, q);
        o.tick();
        o.mouse_move(q.0, q.1);
        assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Opt(0)), "{kind:?}");
        assert_eq!(click(&mut o, q.0, q.1), Action::Record);
        // Delay capture: a click only opens its seconds and keeps them
        let mut o = ring_ov(kind);
        let p = act_at(&o, Btn::Delay);
        glide_to(&mut o, p);
        assert_eq!(click(&mut o, p.0, p.1), Action::None, "it never captures by itself");
        assert!(o.count.is_none() && o.ring_live());
        let opts = o.ring.as_ref().unwrap().opts.clone().expect("its seconds are open");
        assert!(opts.cmd == Some(Btn::Delay) && opts.sticky);
        // ... "now" under it takes the area again, and a number of seconds counts down
        let at = |k: usize| (opts.segs[k].1 + opts.segs[k].2) / 2.0;
        let q = polar(&o, at(0), (c0 + c1) / 2.0);
        glide_to(&mut o, q);
        o.tick();
        assert_eq!(click(&mut o, q.0, q.1), Action::Retake);
        assert!(o.ring_live(), "the menu stays for the new picture");
        let q = polar(&o, at(2), (c0 + c1) / 2.0);
        glide_to(&mut o, q);
        assert_eq!(click(&mut o, q.0, q.1), Action::Count);
        let c = o.count.as_ref().expect("it counts");
        assert_eq!((c.src, c.secs), (Btn::Delay, 5));
        // Ctrl+D does what the click does
        let mut o = ring_ov(kind);
        assert_eq!(o.key_down(Key::Letter(b'D'), true, false), Action::None);
        assert!(o.count.is_none() && o.ring.as_ref().unwrap().opts.as_ref().map(|x| x.cmd == Some(Btn::Delay) && x.sticky).unwrap_or(false));
    }
    // The toolbar: the seconds are the row below, "now" under the command.
    let mut o = ov();
    let p = spot(&o, Btn::Gif);
    o.mouse_move(p.0, p.1);
    o.mouse_move(p.0 + 1, p.1);
    assert_eq!(o.row_cmd, Some(Btn::Gif));
    let row = o.row_layout().expect("the row of seconds");
    // (a GIF has no sound: the seconds alone)
    assert_eq!(row.items.iter().map(|(b, _)| *b).collect::<Vec<_>>(), chips[..4]);
    let now = row.items[0].1;
    assert!(((now.l + now.r) / 2 - p.0).abs() <= 2, "now stands under GIF");
    let q = spot(&o, Btn::Now);
    o.mouse_move((p.0 + q.0) / 2, (p.1 + q.1) / 2);
    assert_eq!(click(&mut o, q.0, q.1), Action::Gif);
    // (a plain click on the button itself starts at once)
    let mut o = ov();
    assert_eq!(press(&mut o, Btn::Record), Action::Record);
    // Delay capture: its button and its key only open the row; a chip counts down
    for key in [false, true] {
        let mut o = ov();
        let a = if key { o.key_down(Key::Letter(b'D'), true, false) } else { press(&mut o, Btn::Delay) };
        assert_eq!(a, Action::None);
        o.refresh();
        assert!(o.count.is_none() && o.row_cmd == Some(Btn::Delay));
        let q = spot(&o, Btn::Secs(10));
        // (opened by a click or the key, it stays while the pointer is on its way)
        o.mouse_move(q.0, q.1 + 60);
        o.mouse_move(q.0, q.1);
        assert_eq!(o.row_cmd, Some(Btn::Delay));
        assert_eq!(click(&mut o, q.0, q.1), Action::Count);
        assert_eq!(o.count.as_ref().map(|c| (c.src, c.secs)), Some((Btn::Delay, 10)));
        assert!(o.row_cmd.is_none());
    }
    // A delayed recording keeps no marks: the first asking only says so.
    let mut o = ov();
    o.marks.push(Mark::Rect { l: 300.0, t: 300.0, r: 400.0, b: 380.0, color: COLORS[0], width: 4.0 });
    let p = spot(&o, Btn::Record);
    o.mouse_move(p.0, p.1);
    o.mouse_move(p.0 + 1, p.1);
    let q = spot(&o, Btn::Secs(3));
    o.mouse_move((p.0 + q.0) / 2, (p.1 + q.1) / 2);
    assert_eq!(click(&mut o, q.0, q.1), Action::None);
    assert!(o.count.is_none() && o.warned == Some(Btn::Record));
    assert_eq!(click(&mut o, q.0, q.1), Action::Count);
    assert!(o.count.is_some());
}

/// A picture of the screen that differs from `shot()` in every pixel.
fn other_shot() -> Shot {
    let mut s = shot();
    s.px.iter_mut().for_each(|v| *v = 255 - *v);
    s
}

/// At zero the same area is taken again, and the marks drawn before are on the new picture.
#[test]
fn the_picture_taken_again_keeps_the_area_and_the_marks() {
    if !DELAYS {
        return; // (the Mac has no countdown yet)
    }
    for kind in [None, Some(radial::Kind::One), Some(radial::Kind::Two)] {
        let mut o = overlay_at(1.0);
        o.ring_kind = kind;
        select(&mut o, SEL);
        o.marks.push(Mark::Rect { l: 300.0, t: 300.0, r: 500.0, b: 420.0, color: COLORS[1], width: 6.0 });
        o.marks.push(Mark::Arrow(Arrow::new(600.0, 300.0, 800.0, 500.0, COLORS[0], 5.0)));
        let (marks, before, bare) = (o.marks.clone(), o.picture(true).unwrap(), o.picture(false).unwrap());
        assert!(o.count_start(Btn::Delay, 3));
        assert_eq!(o.count_tick(), count::Step::Run);
        assert!(o.count_live());
        // (while it counts, nothing is the overlay's: no key, not Esc either, and no click)
        assert_eq!(o.key_down(Key::Esc, false, false), Action::None);
        assert_eq!(click(&mut o, 700, 400), Action::None);
        assert!(o.count.is_some() && o.sel == Some(SEL));
        o.count_at(3001.0);
        assert_eq!(o.count_tick(), count::Step::Shoot);
        assert!(o.count_shot(Some(other_shot())));
        assert!(o.sel == Some(SEL) && o.marks == marks, "{kind:?}");
        let after = o.picture(true).unwrap();
        assert_eq!((after.w, after.h), (before.w, before.h));
        // the new screen, with the same marks on it: a pixel of the page is the new page's,
        // a pixel of a mark is the mark's as before
        let at = |img: &output::Image, x: i32, y: i32| {
            let i = (((y - SEL.t) as u32 * img.w + (x - SEL.l) as u32) * 4) as usize;
            [img.px[i], img.px[i + 1], img.px[i + 2]]
        };
        assert_eq!(at(&after, 250, 200), at(&before, 250, 200).map(|v| 255 - v), "the page is the new one");
        assert_ne!(at(&before, 300, 360), at(&bare, 300, 360), "(a pixel of the rectangle's line)");
        assert_eq!(at(&after, 300, 360), at(&before, 300, 360), "the mark is still on it");
        assert_eq!(at(&o.picture(false).unwrap(), 300, 360), at(&bare, 300, 360).map(|v| 255 - v), "over the new page");
        // the menu grows back over it, and is the menu again
        assert_eq!(o.count_tick(), count::Step::Run);
        assert!(!o.count_live() && o.count_hot().is_none());
        o.count_at(900.0);
        assert_eq!(o.count_tick(), count::Step::Done);
        assert!(o.count.is_none());
        match kind {
            Some(_) => assert!(o.ring_live(), "the ring is back"),
            None => assert!(o.layout().is_some(), "the toolbar is back"),
        }
    }
    // a picture of another size (a screen came or went) is refused
    let mut o = ov();
    assert!(o.count_start(Btn::Delay, 3));
    // A retake that fails keeps everything: a picture of another size, one of the same size
    // from another place of the desktop, or none at all. The old picture, the area and the
    // marks stay, and the menu grows back over them as after a cancel.
    let bad: [Option<Shot>; 3] = [Some(Shot { x: 0, y: 0, w: 10, h: 10, px: vec![0; 400] }), Some(Shot { x: -1600, ..other_shot() }), None];
    for (k, shot) in bad.into_iter().enumerate() {
        let mut o = ov();
        o.marks.push(Mark::Rect { l: 300.0, t: 300.0, r: 500.0, b: 420.0, color: COLORS[1], width: 6.0 });
        let (old, marks) = (o.shot.px.clone(), o.marks.clone());
        assert!(o.count_start(Btn::Delay, 3));
        o.count_at(3001.0);
        assert_eq!(o.count_tick(), count::Step::Shoot);
        assert!(!o.count_shot(shot), "bad picture {k} was taken");
        assert!(o.shot.px == old && o.marks == marks && o.sel == Some(SEL), "bad picture {k}: something was lost");
        assert_eq!(o.count.as_ref().map(|c| c.phase), Some(count::Phase::Cancel), "the menu comes back as after a cancel");
        assert!(!o.count_live() && o.count_flash() == 0.0);
        o.count_at(900.0);
        assert_eq!(o.count_tick(), count::Step::Done);
        assert!(o.count.is_none() && o.layout().is_some() && o.shot.px == old);
        // ("Now" under Delay capture: the same)
        assert!(!o.retake(Shot { y: 7, ..other_shot() }) && o.shot.px == old && o.marks == marks);
    }
    assert_eq!(count::RETAKE_FAILED, ("Couldn't retake", "Kept your picture and marks."));
}

/// A click on the countdown cancels: the menu is back over the old picture. A click anywhere
/// else is not the overlay's.
#[test]
fn a_click_on_the_countdown_cancels_and_the_old_picture_stays() {
    if !DELAYS {
        return; // (the Mac has no countdown yet)
    }
    for kind in [None, Some(radial::Kind::One)] {
        let mut o = overlay_at(1.0);
        o.ring_kind = kind;
        o.animate = true;
        select(&mut o, SEL);
        o.marks.push(Mark::Rect { l: 300.0, t: 300.0, r: 500.0, b: 420.0, color: COLORS[1], width: 6.0 });
        let (old, marks) = (o.shot.px.clone(), o.marks.clone());
        assert!(o.count_start(Btn::Delay, 5));
        o.count_at(1500.0);
        let hot = o.count_hot().expect("the shape takes a click");
        assert!(hot.w() < 120 && hot.h() < 120, "only the small shape: {hot:?}");
        assert!(!o.count_click(hot.l - 40, hot.t - 40) && o.count_live(), "a click beside it is not Skyshot's");
        o.count_point((hot.l + hot.r) / 2, (hot.t + hot.b) / 2);
        assert!(o.count_click((hot.l + hot.r) / 2, (hot.t + hot.b) / 2));
        assert!(!o.count_live() && o.count_hot().is_none());
        assert_eq!(o.count.as_ref().map(|c| c.phase), Some(count::Phase::Cancel));
        // (its veil comes back from where it was: the frozen picture shows again)
        assert!(o.count_veil() < 0.2);
        o.count_at(250.0);
        assert!(o.count_veil() > 0.99);
        o.count_at(700.0);
        assert_eq!(o.count_tick(), count::Step::Done);
        assert!(o.count.is_none() && o.shot.px == old && o.marks == marks && o.sel == Some(SEL), "{kind:?}");
        match kind {
            Some(_) => assert!(o.ring_live()),
            None => assert!(o.layout().is_some()),
        }
        assert_eq!(o.count_tick(), count::Step::Idle);
    }
}

/// How many pixels of a see-through picture show at all, and how many are mostly red.
fn shown_and_red(buf: &[u8]) -> (usize, usize) {
    let (mut shown, mut red) = (0, 0);
    for p in buf.chunks_exact(4) {
        if p[3] > 0 {
            shown += 1;
            // (BGRA, premultiplied)
            if p[2] as i32 > 2 * p[1] as i32 + 20 && p[2] as i32 > 2 * p[0] as i32 + 20 {
                red += 1;
            }
        }
    }
    (shown, red)
}

fn pane_of(o: &Overlay) -> (R, Vec<u8>) {
    let r = o.count_pane().expect("the countdown's picture");
    let mut buf = vec![7u8; (r.w() * r.h() * 4) as usize];
    o.count_paint(&mut buf);
    (r, buf)
}

/// Every look, over every menu: the menu shrinks into a small shape in place, the shape counts
/// with red on it, it is gone before the shot (a recording's stays, for the recording control
/// to flow out of), and the menu grows back.
#[test]
fn every_countdown_look_draws_its_frames() {
    if !DELAYS {
        return; // (the Mac has no countdown yet)
    }
    for style in [count::Style::Bang, count::Style::Follow, count::Style::Edge] {
        for kind in [None, Some(radial::Kind::One), Some(radial::Kind::Two)] {
            for src in [Btn::Delay, Btn::Record] {
                let what = format!("{style:?} over {kind:?} for {src:?}");
                let mut o = overlay_at(1.0);
                o.ring_kind = kind;
                o.animate = true;
                select(&mut o, SEL);
                assert!(o.count_start(src, 3), "{what}");
                o.count.as_mut().unwrap().style = style;
                // the first frame: the real menu is still in the overlay's own picture, and the
                // countdown's picture of it, as large as it was, fades in over it
                assert!(o.menu_shows() && o.count_veil() > 0.9, "{what}");
                o.count_at(112.0);
                assert!(!o.menu_shows(), "{what}: the countdown's own picture has the menu now");
                let (big, buf) = pane_of(&o);
                let (shown0, _) = shown_and_red(&buf);
                assert!(shown0 > 3000, "{what}: the menu is in the countdown's picture ({shown0} pixels)");
                // on its way into its shape
                o.count_at(200.0);
                let (_, buf) = pane_of(&o);
                assert!(shown_and_red(&buf).0 > 500, "{what}");
                // counting: a small picture, with red on it, the screen live
                o.count_at(1500.0);
                let (small, buf) = pane_of(&o);
                let (shown, red) = shown_and_red(&buf);
                assert!(small.w() < big.w() && small.h() <= big.h(), "{what}: {small:?} against {big:?}");
                assert!(small.w() <= 140 && small.h() <= 130, "{what}: the shape is small ({small:?})");
                assert!(shown > 200, "{what}: the shape shows ({shown})");
                assert!(o.count_veil() < 0.01 && o.count_live(), "{what}: the frozen picture is gone");
                if style != count::Style::Edge {
                    assert!(red > 10, "{what}: a red line drains round it ({red})");
                    // (it stays where the menu was)
                    let home = match kind {
                        Some(_) => o.ring.as_ref().map(|r| (r.cx, r.cy)).unwrap(),
                        None => o.layout_target().map(|b| ((b.rect.l + b.rect.r) / 2, (b.rect.t + b.rect.b) / 2)).unwrap(),
                    };
                    assert!(((small.l + small.r) / 2 - home.0).abs() <= 1 && ((small.t + small.b) / 2 - home.1).abs() <= 1, "{what}");
                }
                // the area's edges: its outline, or the red line that drains
                let strips = o.count_strips().unwrap();
                let mut edge_red = 0;
                for (i, r) in strips.iter().enumerate() {
                    let mut sb = vec![7u8; (r.w() * r.h() * 4) as usize];
                    o.count_paint_strip(i, &mut sb);
                    let (shown, red) = shown_and_red(&sb);
                    assert!(shown > 0, "{what}: strip {i} shows the edge");
                    edge_red += red;
                }
                assert_eq!(edge_red > 0, style == count::Style::Edge, "{what}");
                // the pointer on it: the hot shape, 6 units round
                let hot = o.count_hot().unwrap();
                assert!(hot.l >= small.l && hot.r <= small.r && hot.t >= small.t && hot.b <= small.b, "{what}");
                // just before zero
                o.count_at(2900.0);
                let (_, buf) = pane_of(&o);
                let (shown, _) = shown_and_red(&buf);
                if src == Btn::Delay {
                    assert_eq!(shown, 0, "{what}: gone before the shot");
                    assert!(o.count_hot().is_none());
                    assert!(o.count.as_ref().unwrap().vals_at(3000.0 - 160.0).vis == 0.0);
                } else {
                    assert!(shown > 200, "{what}: it stays for the recording control");
                    let h = o.count_handoff().unwrap();
                    assert!(h.w >= 28.0 && h.w <= 66.0 && h.h >= 20.0 && h.h <= 48.0, "{what}: {h:?}");
                }
                o.count_at(3001.0);
                match src {
                    Btn::Delay => assert_eq!(o.count_tick(), count::Step::Shoot),
                    _ => {
                        assert_eq!(o.count_tick(), count::Step::Start(Action::Record));
                        continue;
                    }
                }
                // back over the new picture: the menu grows again
                assert!(o.count_shot(Some(other_shot())));
                o.count_at(300.0);
                let (back, buf) = pane_of(&o);
                assert!(back.w() == big.w() && shown_and_red(&buf).0 > 1000, "{what}: the menu grows back");
                assert!(o.count_veil() > 0.99);
            }
        }
    }
    // With less motion asked for, Big bang is Follows the menu.
    assert_eq!(count::style_of(0, true), count::Style::Follow);
    assert_eq!((count::style_of(0, false), count::style_of(1, false), count::style_of(2, true)), (count::Style::Bang, count::Style::Follow, count::Style::Edge));
    assert_eq!(config::Config::default().countdown, 0, "Big bang is the default");
}

/// Big bang strains harder with every second, and never past its frame.
#[test]
fn big_bang_kicks_harder_each_second_and_stays_inside_its_frame() {
    for bar in [false, true] {
        let peak = |from: f32| (0..200).map(|k| count::bang_vals(from + k as f32, 5000.0, true, bar, 42.0).bump).fold(0.0f32, f32::max);
        let kicks: Vec<f32> = [1000.0, 2000.0, 3000.0, 4000.0].iter().map(|t| peak(*t)).collect();
        assert!(kicks.windows(2).all(|w| w[1] > w[0]), "{kicks:?}");
        for t in (0..5000).step_by(7) {
            let b = count::bang_vals(t as f32, 5000.0, true, bar, 42.0);
            assert!(b.off.iter().all(|o| *o <= b.max + 0.001), "at {t}: {:?} past {}", b.off, b.max);
        }
        // (the frame is no larger than the ring's own middle, or the toolbar's own height)
        let (w, h, _) = count::target(count::Style::Bang, bar);
        let b = count::bang_vals(0.0, 5000.0, true, bar, 42.0);
        if bar {
            assert!(h + 2.0 * (b.max + 1.5) <= 46.0);
        } else {
            assert!(w / 2.0 + b.max + 1.5 <= 44.0);
        }
    }
}

/// Graduated sizes, in all three menus: on the ring with tools the tools' band is the thinnest,
/// a band that opens the second, the commands' the widest (and wider still stepped out); on
/// the compact ring each arc further out is thinner; under the toolbar the row is a step smaller.
#[test]
fn graduated_sizes_make_each_deeper_level_a_step_smaller() {
    let ring = |kind, grad: bool| {
        let mut o = overlay_at(1.0);
        o.ring_kind = Some(kind);
        o.look.grad = grad;
        select(&mut o, SEL);
        o
    };
    // ring with tools: at rest, and with a tool's options open
    let o = ring(radial::Kind::One, true);
    let (_, hub, b0, b1, a0, a1, ..) = o.ring.as_ref().unwrap().count_geo();
    assert_eq!((hub, b0, b1, a0, a1), (42.0, 47.0, 83.0, 88.0, 136.0));
    let plain = ring(radial::Kind::One, false);
    let (_, _, p0, p1, q0, q1, ..) = plain.ring.as_ref().unwrap().count_geo();
    assert_eq!((p0, p1, q0, q1), (47.0, 91.0, 96.0, 140.0), "off: as it always was");
    let mut o = ring(radial::Kind::One, true);
    let p = polar(&o, -90.0, 65.0);
    glide_to(&mut o, p);
    o.tick();
    let r = o.ring.as_ref().unwrap();
    assert!(r.opts.is_some(), "the arrow's options are open");
    let (_, _, b0, b1, a0, a1, ..) = r.count_geo();
    let (_, open, _) = r.radii_now();
    let opt = open.expect("the options are drawn") - (b1 + 6.0);
    assert!(b1 - b0 < opt && opt < a1 - a0, "tools {} < options {opt} < commands {}", b1 - b0, a1 - a0);
    assert_eq!((b1 - b0, opt, a1 - a0), (36.0, 42.0, 52.0));
    assert!(a0 >= b1 + 6.0 + opt + 5.0, "the commands stand outside the options");
    // (its seconds take the same band)
    if DELAYS {
        let mut o = ring(radial::Kind::One, true);
        let p = act_at(&o, Btn::Gif);
        glide_to(&mut o, p);
        o.tick();
        let r = o.ring.as_ref().unwrap();
        assert!(r.opts.as_ref().map(|x| x.cmd == Some(Btn::Gif)).unwrap_or(false));
        assert_eq!(r.radii_now().1, Some(83.0 + 6.0 + 42.0));
    }
    // compact ring: commands 48, tools 40, options 34
    let mut o = ring(radial::Kind::Two, true);
    let (_, _, _, _, a0, a1, ..) = o.ring.as_ref().unwrap().count_geo();
    assert_eq!(a1 - a0, 48.0);
    let p = act_at(&o, radial::MARKUP);
    glide_to(&mut o, p);
    let r = o.ring.as_ref().unwrap();
    let m = r.acts.iter().position(|b| *b == radial::MARKUP).unwrap();
    let t = polar(&o, r.act_angle(m), 162.0);
    glide_to(&mut o, t);
    o.tick();
    let r = o.ring.as_ref().unwrap();
    assert!(r.opts.is_some(), "a tool's options are open");
    assert_eq!(r.radii_now().1, Some(142.0 + 40.0 + 6.0 + 34.0), "tools 40 thick from 142, then options 34");
    // the toolbar: its row is a step smaller, and off it is as it was
    let row_of = |grad: bool| {
        let mut o = overlay_at(1.0);
        o.look.grad = grad;
        select(&mut o, SEL);
        press(&mut o, Btn::Tool(Tool::Arrow));
        o.refresh();
        (o.layout().unwrap().rect, o.row_layout().unwrap())
    };
    let ((bar, row), (bar0, row0)) = (row_of(true), row_of(false));
    assert_eq!(bar, bar0, "the toolbar itself stays");
    assert_eq!(row0.rect.h(), bar0.h());
    assert!(row.rect.h() < bar.h() && row.rect.w() < row0.rect.w(), "{:?} against {:?}", row.rect, row0.rect);
    assert_eq!(row.items.len(), row0.items.len());
    assert!(row.items.iter().all(|(_, r)| r.l >= row.rect.l && r.r <= row.rect.r));
    assert!(!config::Config::default().menu_grad, "off unless chosen");
    // the icons with a direction still lie along the ring, in every band
    assert_eq!(radial::icon_turn(Icon::Arrow, -90.0), 45.0);
}

/// The way from a countdown into a recording: the control opens out of the countdown's shape,
/// its last red becomes the dot, and the frame draws itself round the area from the countdown.
#[test]
fn a_countdown_flows_into_the_recording_control_and_the_frame_draws_itself() {
    use crate::ui::recpill::{self, PH, PM, PW};
    for s in [1.0f32, 2.0] {
        let (lw, lh) = (((PW + 2.0 * PM) * s).round() as i32, ((PH + 2.0 * PM) * s).round() as i32);
        let from = count::Handoff { x: 500, y: 500, w: 36.0, h: 36.0, r: 18.0, scale: s, red: (0.0, -18.0), red_r: 1.5, reduced: false };
        let frame = |k: f32, from: &count::Handoff| {
            let mut buf = vec![9u8; (lw * lh * 4) as usize];
            count::pill_morph(&mut buf, lw, lh, s, k, from);
            buf
        };
        let wide = |buf: &[u8]| {
            // (how wide the plate is along the picture's middle row)
            let y = lh / 2;
            (0..lw).filter(|x| buf[((y * lw + x) * 4 + 3) as usize] > 200).count() as f32 / s
        };
        let mut end = vec![0u8; (lw * lh * 4) as usize];
        recpill::render(&mut end, lw, lh, s, 0, false, true, false, None);
        let (first, mid, last) = (frame(0.0, &from), frame(0.5, &from), frame(1.0, &from));
        assert!((wide(&first) - 36.0).abs() <= 2.0, "at {s}: it starts as the countdown's shape ({})", wide(&first));
        assert!(wide(&mid) > 60.0 && wide(&mid) < PW - 20.0, "at {s}: half way it is between the two ({})", wide(&mid));
        assert!(last == end, "at {s}: it ends as the recording control at 00:00");
        assert!(shown_and_red(&first).1 > 0 && shown_and_red(&mid).1 > 0, "the red is there all the way");
        // (it only grows: no frame is narrower than the one before)
        let widths: Vec<f32> = (0..=20).map(|k| wide(&frame(k as f32 / 20.0, &from))).collect();
        assert!(widths.windows(2).all(|w| w[1] >= w[0] - 1.0), "{widths:?}");
        // less motion: a plain fade where it stands
        let calm = count::Handoff { reduced: true, ..from };
        let half = frame(0.5, &calm);
        assert!(frame(1.0, &calm).iter().zip(&end).all(|(a, b)| (*a as i32 - *b as i32).abs() <= 1));
        assert!(half.iter().zip(&end).all(|(a, b)| *a <= *b), "at {s}: half of the control, nothing else");
        // leaving: it shrinks and fades
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        let a0 = count::pill_leave(&mut buf, lw, lh, s, 0.0, false);
        let w0 = wide(&buf);
        let a1 = count::pill_leave(&mut buf, lw, lh, s, 0.6, false);
        assert!(a0 == 255 && a1 < 120 && wide(&buf) < w0 && count::pill_leave(&mut buf, lw, lh, s, 1.0, false) == 0);
    }
    // The frame: all of it is the frame as it always was; part of it runs clockwise from the
    // point nearest the countdown.
    let (w, h, s) = (300, 200, 1.0f32);
    let g = (4.0 * s).ceil() as i32;
    let (lw, lh) = (w + 2 * g, h + 2 * g);
    let mut whole = vec![0u8; (lw * lh * 4) as usize];
    recpill::render_frame(&mut whole, lw, lh, g, w, h, s);
    let run = |from: f32, len: f32| {
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        {
            let mut pm = tiny_skia::PixmapMut::from_bytes(&mut buf, lw as u32, lh as u32).unwrap();
            count::box_run(&mut pm, g as f32, g as f32, w as f32, h as f32, (2.0 * s).round().max(2.0), RED, 255, from, len);
        }
        buf
    };
    assert!(run(0.3, 1.0) == whole, "drawn all the way round, it is the frame");
    assert!(run(0.0, 1.0) == whole);
    let lit = |buf: &[u8]| buf.chunks_exact(4).filter(|p| p[3] > 0).count();
    let mut before = 0;
    for k in 1..=10 {
        let part = run(0.3, k as f32 / 10.0);
        assert!(part.iter().zip(&whole).all(|(a, b)| *a == 0 || a == b), "a part of the frame is of the frame");
        assert!(lit(&part) > before, "it grows");
        before = lit(&part);
    }
    // (from the countdown's place: below the area's middle, the bottom edge's middle)
    let u = count::box_near(100.0, 100.0, 300.0, 200.0, 250.0, 400.0);
    assert!((u - (300.0 + 200.0 + 150.0) / 1000.0).abs() < 0.001, "{u}");
    assert!((count::box_near(100.0, 100.0, 300.0, 200.0, 100.0, 100.0)).abs() < 0.001);
}

/// How long the countdown's frames take at 200 % on a 4K screen: the menu shrinking into its
/// shape, the shape counting (Big bang redraws every frame), and the area's edges. For 120
/// frames a second each must be under 8.3 ms.
/// (`cargo test --release countdown_frame_time -- --ignored --nocapture`)
#[test]
#[ignore]
fn countdown_frame_time() {
    let (w, h) = (3840, 2160);
    for style in [count::Style::Bang, count::Style::Follow, count::Style::Edge] {
        for kind in [Some(radial::Kind::One), Some(radial::Kind::Two), None] {
            for size in [1.0f32, 1.5] {
                let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() };
                let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
                o.look.size = size;
                o.ring_kind = kind;
                o.animate = true;
                select(&mut o, R { l: 600, t: 400, r: 3200, b: 1700 });
                assert!(o.count_start(Btn::Delay, 3));
                o.count.as_mut().unwrap().style = style;
                let time = |o: &mut Overlay, from: f32, to: f32| {
                    let mut times = Vec::new();
                    let mut buf: Vec<u8> = Vec::new();
                    for k in 0..40 {
                        o.count_at(from + (to - from) * k as f32 / 40.0);
                        // (the window keeps its picture's memory from frame to frame)
                        let r = o.count_pane().unwrap();
                        buf.resize((r.w() * r.h() * 4) as usize, 0);
                        if k == 0 {
                            o.count_paint(&mut buf);
                        }
                        let t0 = std::time::Instant::now();
                        let r = o.count_pane().unwrap();
                        o.count_paint(&mut buf[..(r.w() * r.h() * 4) as usize]);
                        for (i, r) in o.count_strips().unwrap().into_iter().enumerate() {
                            let n = (r.w() * r.h() * 4) as usize;
                            if buf.len() < n {
                                buf.resize(n, 0);
                            }
                            o.count_paint_strip(i, &mut buf[..n]);
                        }
                        times.push(t0.elapsed().as_secs_f64() * 1000.0);
                    }
                    times.sort_by(|a, b| a.total_cmp(b));
                    (times[times.len() / 2], times[times.len() - 1])
                };
                let (m1, w1) = time(&mut o, 0.0, 760.0);
                let (m2, w2) = time(&mut o, 800.0, 2600.0);
                // (the last second, with its kick and its tremble)
                let (m3, w3) = time(&mut o, 1960.0, 2860.0);
                // (and the return over the new picture, with Big bang's shock line)
                o.count_at(3001.0);
                assert!(o.count_shot(Some(Shot { x: 0, y: 0, w, h, px: o.shot.px.clone() })));
                let (m4, w4) = time(&mut o, 0.0, 690.0);
                eprintln!("{style:?} over {kind:?} at {size}: shrinking median {m1:.1} ms, worst {w1:.1} ms; counting median {m2:.1} ms, worst {w2:.1} ms; last second median {m3:.1} ms, worst {w3:.1} ms; return median {m4:.1} ms, worst {w4:.1} ms");
            }
        }
    }
    // The control flowing out of the countdown, and the frame drawing itself round a 4K area.
    use crate::ui::recpill::{PH, PM, PW};
    let s = 2.0f32;
    let (lw, lh) = (((PW + 2.0 * PM) * s).round() as i32, ((PH + 2.0 * PM) * s).round() as i32);
    let from = count::Handoff { x: 0, y: 0, w: 48.0, h: 48.0, r: 24.0, scale: s, red: (0.0, 0.0), red_r: 8.0, reduced: false };
    let mut buf = vec![0u8; (lw * lh * 4) as usize];
    let mut strip = vec![0u8; (3840 * 8 * 4) as usize];
    let mut times = Vec::new();
    for k in 0..=40 {
        let t0 = std::time::Instant::now();
        count::pill_morph(&mut buf, lw, lh, s, k as f32 / 40.0, &from);
        for (sw, sh) in [(3840, 8), (3840, 8), (8, 2160), (8, 2160)] {
            let b = &mut strip[..(sw * sh * 4) as usize];
            b.fill(0);
            let mut pm = tiny_skia::PixmapMut::from_bytes(b, sw as u32, sh as u32).unwrap();
            count::box_run(&mut pm, 8.0, 8.0, 3824.0, 2144.0, 4.0, RED, 255, 0.3, k as f32 / 40.0);
        }
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(|a, b| a.total_cmp(b));
    eprintln!("into the recording control at 200 %: median {:.1} ms, worst {:.1} ms", times[times.len() / 2], times[times.len() - 1]);
}

/// Pointing at Whole page opens its two ways, as the three in red open their seconds: "Auto"
/// first (under the pointer on the ring with tools), then "By hand". A plain click on Whole
/// page and Ctrl+L scroll by themselves, as they always did; only the chip "By hand" asks for
/// the page scrolled by the user. Where the system cannot do that yet, there are no chips.
// (the Mac App Store build has no Auto and no updater: tested for it below)
#[cfg(not(feature = "appstore"))]
#[test]
fn whole_page_opens_auto_and_by_hand_and_a_plain_click_scrolls_by_itself() {
    assert!(!trio(Btn::Scroll), "Whole page is none of the three in red");
    assert_eq!(chipped(Btn::Scroll), BY_HAND);
    // a plain click and the key: everywhere, on every system
    for kind in [radial::Kind::One, radial::Kind::Two] {
        let mut o = ring_ov(kind);
        let p = act_at(&o, Btn::Scroll);
        glide_to(&mut o, p);
        assert_eq!(click(&mut o, p.0, p.1), Action::Scroll, "{kind:?}");
        assert_eq!(ring_ov(kind).key_down(Key::Letter(b'L'), true, false), Action::Scroll);
    }
    assert_eq!(press(&mut ov(), Btn::Scroll), Action::Scroll);
    assert_eq!(ctrl(&mut ov(), b'L'), Action::Scroll);
    if !BY_HAND {
        // (pointed at, it opens nothing)
        let mut o = ov();
        let p = spot(&o, Btn::Scroll);
        o.mouse_move(p.0, p.1);
        o.mouse_move(p.0 + 1, p.1);
        assert!(o.row_cmd.is_none());
        return;
    }
    let both = [Btn::Auto, Btn::ByHand];
    assert_eq!(chips(Btn::Scroll), both);
    for kind in [radial::Kind::One, radial::Kind::Two] {
        let (c0, c1) = match kind {
            radial::Kind::One => (97.0, 137.0),
            radial::Kind::Two => (138.0, 182.0),
        };
        for (k, want) in [(0, Action::Scroll), (1, Action::ScrollHand)] {
            // resting on Whole page opens the two
            let mut o = ring_ov(kind);
            let r = o.ring.as_ref().unwrap();
            let own = r.act_angle(r.acts.iter().position(|b| *b == Btn::Scroll).unwrap());
            let p = polar(&o, own + 5.0, 110.0);
            glide_to(&mut o, p);
            o.tick();
            let opts = o.ring.as_ref().unwrap().opts.clone().expect("the two ways are open");
            assert_eq!(opts.cmd, Some(Btn::Scroll));
            assert_eq!(opts.segs.iter().map(|s| s.0).collect::<Vec<_>>(), both);
            let at = |k: usize| (opts.segs[k].1 + opts.segs[k].2) / 2.0;
            match kind {
                radial::Kind::One => assert!((at(0) - (own + 5.0)).abs() < 1.5, "Auto lies under the pointer"),
                radial::Kind::Two => assert!((at(0) - own).abs() < 0.01, "Auto lies at the command"),
            }
            assert!(opts.segs[1].1 >= opts.segs[0].2 - 0.01, "then By hand, clockwise");
            assert_eq!(o.chips_of(), Some(Btn::Scroll));
            // each chip asks for its own way, and the menu goes
            let q = polar(&o, at(k), (c0 + c1) / 2.0);
            glide_to(&mut o, q);
            o.tick();
            o.mouse_move(q.0, q.1);
            assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Opt(k)), "{kind:?}");
            // (the hub names it; it is not in red, as the seconds of the three are)
            let reds = |f: &[u8]| f.chunks_exact(4).filter(|p| p[2] > 200 && p[1] < 110 && p[0] < 110).count();
            let lit = reds(&frame(&o));
            assert_eq!(click(&mut o, q.0, q.1), want, "{kind:?} chip {k}");
            assert!(!o.ring_live());
            let mut plain = ring_ov(kind);
            let p = act_at(&plain, Btn::Copy);
            glide_to(&mut plain, p);
            assert!(lit <= reds(&frame(&plain)) + 40, "{kind:?}: a chip of Whole page lit up red ({lit})");
        }
        // with marks placed, the first asking only says that they are not kept
        let mut o = ring_ov(kind);
        o.marks.push(Mark::Rect { l: 300.0, t: 300.0, r: 400.0, b: 380.0, color: COLORS[0], width: 4.0 });
        let r = o.ring.as_ref().unwrap();
        let own = r.act_angle(r.acts.iter().position(|b| *b == Btn::Scroll).unwrap());
        let p = polar(&o, own, 110.0);
        glide_to(&mut o, p);
        o.tick();
        let opts = o.ring.as_ref().unwrap().opts.clone().unwrap();
        let q = polar(&o, (opts.segs[1].1 + opts.segs[1].2) / 2.0, (c0 + c1) / 2.0);
        glide_to(&mut o, q);
        o.tick();
        assert_eq!(click(&mut o, q.0, q.1), Action::None);
        assert!(o.warned == Some(Btn::Scroll) && o.ring_live());
        assert_eq!(click(&mut o, q.0, q.1), Action::ScrollHand);
    }
    // The toolbar: the two are the row below, "Auto" under Whole page.
    for (chip, want) in [(Btn::Auto, Action::Scroll), (Btn::ByHand, Action::ScrollHand)] {
        let mut o = ov();
        let p = spot(&o, Btn::Scroll);
        o.mouse_move(p.0, p.1);
        o.mouse_move(p.0 + 1, p.1);
        assert_eq!(o.row_cmd, Some(Btn::Scroll));
        let row = o.row_layout().expect("the row of the two ways");
        assert_eq!(row.items.iter().map(|(b, _)| *b).collect::<Vec<_>>(), both);
        let auto = row.items[0].1;
        assert!(((auto.l + auto.r) / 2 - p.0).abs() <= 2, "Auto stands under Whole page");
        // (each word fits its chip beside its icon)
        for (b, r) in &row.items {
            let (_, word, size) = chip_face(*b, Some(Btn::Scroll));
            // (Auto is Whole page's own icon alone, a button as any; "By hand" a hand alone)
            assert!(word.is_empty(), "{b:?} has a word");
            let tw = if word.is_empty() { 0 } else { 4 + crate::text::measure(&word, crate::text::Font::Small, o.scale).0 };
            assert!(size as i32 + tw + 8 <= r.w(), "{b:?}: {tw} in {}", r.w());
            assert!(!o.tip(*b).is_empty());
        }
        let q = spot(&o, chip);
        o.mouse_move((p.0 + q.0) / 2, (p.1 + q.1) / 2);
        assert_eq!(click(&mut o, q.0, q.1), want);
    }
    // (with "Graduated sizes" the chips are a step smaller, as the seconds are)
    let mut o = ov();
    o.look.grad = true;
    let p = spot(&o, Btn::Scroll);
    o.mouse_move(p.0, p.1);
    o.mouse_move(p.0 + 1, p.1);
    let small = o.row_layout().unwrap().items[1].1.w();
    let mut o = ov();
    o.mouse_move(p.0, p.1);
    o.mouse_move(p.0 + 1, p.1);
    assert!(small < o.row_layout().unwrap().items[1].1.w());
    // With marks placed the first asking only says so, on the toolbar too.
    let mut o = ov();
    o.marks.push(Mark::Rect { l: 300.0, t: 300.0, r: 400.0, b: 380.0, color: COLORS[0], width: 4.0 });
    let p = spot(&o, Btn::Scroll);
    o.mouse_move(p.0, p.1);
    o.mouse_move(p.0 + 1, p.1);
    let q = spot(&o, Btn::ByHand);
    o.mouse_move((p.0 + q.0) / 2, (p.1 + q.1) / 2);
    assert_eq!(click(&mut o, q.0, q.1), Action::None);
    assert!(o.warned == Some(Btn::Scroll));
    assert_eq!(click(&mut o, q.0, q.1), Action::ScrollHand);
}

// ---------------------------------------------------------------- one arc at a time

/// The compact ring has one place for an arc of choices outside its commands, and the ring
/// with tools one band inside them: only one arc is ever open there. The seconds of Record
/// used to stand open with the arc of drawing tools beside them (pointing at a seconds chip
/// opened the tools too, and so did Ctrl+D while the tools were open).
#[test]
fn only_one_arc_of_choices_is_open_at_a_time() {
    if !DELAYS {
        return;
    }
    use radial::Arc;
    // Compact ring: the pointer on a seconds chip does not open the arc of tools.
    let mut o = ring_ov(radial::Kind::Two);
    let p = act_at(&o, Btn::Record);
    glide_to(&mut o, p);
    o.tick();
    let opts = o.ring.as_ref().unwrap().opts.clone().expect("the seconds are open");
    let q = polar(&o, (opts.segs[1].1 + opts.segs[1].2) / 2.0, 160.0);
    glide_to(&mut o, q);
    o.tick();
    let r = o.ring.as_ref().unwrap();
    assert_eq!(r.hover, Some(radial::Slot::Opt(1)));
    assert_eq!(r.arc(), Arc::Chips(Btn::Record));
    assert_eq!(r.arcs_drawn(), (false, true), "the seconds alone, not the tools with them");
    // ... and from the seconds to Mark up: the tools take their place.
    let p = act_at(&o, radial::MARKUP);
    glide_to(&mut o, p);
    o.tick();
    let r = o.ring.as_ref().unwrap();
    assert_eq!((r.arc(), r.arcs_drawn()), (Arc::Tools, (true, false)));
    // Ctrl+D while the tools stand open: the seconds of Delay capture take their place.
    assert_eq!(o.key_down(Key::Letter(b'D'), true, false), Action::None);
    o.tick();
    let r = o.ring.as_ref().unwrap();
    assert_eq!((r.arc(), r.arcs_drawn()), (Arc::Chips(Btn::Delay), (false, true)));
    // With frames, at no moment are two of them drawn: the one that goes folds away first.
    for kind in [radial::Kind::Two, radial::Kind::One] {
        let mut o = ring_ov(kind);
        o.animate = true;
        let rest = |o: &mut Overlay, ms: u64| {
            for _ in 0..ms / 15 {
                std::thread::sleep(std::time::Duration::from_millis(15));
                o.tick();
                let r = o.ring.as_ref().unwrap();
                let (tools, chips) = r.arcs_drawn();
                assert!(!(tools && chips), "{kind:?}: the tools and the seconds at once");
            }
        };
        std::thread::sleep(std::time::Duration::from_millis(500));
        o.tick();
        // (a tool's options first: on the compact ring from the arc of tools)
        let first = match kind {
            radial::Kind::Two => act_at(&o, radial::MARKUP),
            radial::Kind::One => polar(&o, o.ring.as_ref().unwrap().tool_angle(0), 68.0),
        };
        glide_to(&mut o, first);
        rest(&mut o, 420);
        if kind == radial::Kind::One {
            assert!(o.ring.as_ref().unwrap().opts.as_ref().map(|x| x.cmd.is_none()).unwrap_or(false), "the Arrow's options are open");
        }
        // then the seconds of Record, by resting on it
        // (where it stands now: with a tool's options open the commands are stepped out, and
        // they stay so while the pointer crosses other tools on its way, `SWAP`)
        let p = act_at_mid(&o, Btn::Record);
        glide_to(&mut o, p);
        rest(&mut o, 700);
        assert_eq!(o.ring.as_ref().unwrap().arc(), Arc::Chips(Btn::Record), "{kind:?}");
        // and back
        glide_to(&mut o, first);
        rest(&mut o, 600);
        assert!(!matches!(o.ring.as_ref().unwrap().arc(), Arc::Chips(_)), "{kind:?}");
    }
}

// ---------------------------------------------------------------- the names under the toolbar

/// Every name the toolbar and its rows show under the pointer is one line, at every size of
/// the menu and every scaling: its pill is as wide as the words measure (wider than a button
/// where it must be), one line high, on the screen, centred on its button unless the screen's
/// edge is in the way, and clear of the toolbar, of its row and of the place where a row
/// opens. A toolbar button's name stands right beside the toolbar on the side away from the
/// row (beyond the row's place only where the screen has no room there), a row button's
/// beyond the row, and no name moves when a row opens: with the toolbar under the selection
/// (the row opens downward), low on the screen (the row opens upward), at the top of the
/// screen, and upright at the selection's left and right (the row beside it).
#[test]
fn every_name_of_the_toolbar_and_its_rows_is_one_line_at_every_size() {
    use crate::text::{measure, Font};
    let mut walked = 0;
    // (how often the row lay after the toolbar and before it, lying and upright, and how
    // often a toolbar button's name had no room on the side away from the row)
    let (mut rows, mut no_room) = ([0usize; 4], 0usize);
    let middle = R { l: 300, t: 150, r: 1100, b: 500 };
    let places: [(R, Option<Side>, bool); 6] = [
        (middle, None, true),
        // low on the screen: the toolbar under the selection, its row above it
        (R { l: 300, t: 520, r: 1100, b: SH - 70 }, None, false),
        // down to the screen's edge: the toolbar in the selection, at its bottom
        (R { l: 300, t: 400, r: 1100, b: SH - 4 }, None, false),
        // at the top of the screen
        (R { l: 300, t: 6, r: 1100, b: 420 }, Some(Side::Above), false),
        (R { l: 500, t: 150, r: 1100, b: 850 }, Some(Side::Left), false),
        (R { l: 500, t: 150, r: 1100, b: 850 }, Some(Side::Right), false),
    ];
    for (sel, side, every_scale) in places {
        for scale in [1.0f32, 1.5, 2.0] {
            if scale == 1.5 && !every_scale {
                continue;
            }
            for size in [60u16, 80, 100, 125, 150] {
                let mut o = overlay_at(scale);
                o.look.size = radial::size_of(size);
                o.bar_side = side;
                select(&mut o, sel);
                let line = measure("Ag", Font::Small, scale).1;
                let mut check = |o: &Overlay, b: Btn| {
                    let Some((txt, at)) = o.bar_tip() else {
                        assert!(o.tip(b).is_empty(), "{b:?} has a name and shows none");
                        return;
                    };
                    let what = format!("{b:?} \"{txt}\" at {size} %, scale {scale}, {sel:?} {side:?}");
                    assert!(!txt.contains('\n') && !txt.is_empty(), "{what}");
                    let (tw, th) = measure(&txt, Font::Small, scale);
                    assert_eq!(th, line, "{what}: one line high");
                    assert_eq!((at.w(), at.h()), (tw + 2 * o.px(9.0), line + 2 * o.px(5.0)), "{what}: the pill is as wide as its words");
                    assert!(at.l >= 0 && at.t >= 0 && at.r <= SW && at.b <= SH, "{what}: on the screen, {at:?}");
                    let bar = o.layout().unwrap();
                    let band = o.row_band(&bar);
                    let hit = |r: R| !(at.r <= r.l || at.l >= r.r || at.b <= r.t || at.t >= r.b);
                    assert!(!hit(bar.rect), "{what}: clear of the toolbar");
                    assert!(!hit(band), "{what}: clear of where a row opens, {at:?} {band:?}");
                    let row = o.row_layout();
                    if let Some(row) = &row {
                        assert!(!hit(row.rect), "{what}: clear of the row");
                    }
                    let in_row = row.as_ref().and_then(|rw| rw.items.iter().find(|(x, _)| *x == b).map(|(_, r)| *r));
                    let br = in_row.or_else(|| bar.items.iter().find(|(x, _)| *x == b).map(|(_, r)| *r)).unwrap();
                    // along the toolbar: centred on its button; across it: on its side
                    let (gap, e) = (o.px(8.0), o.px(4.0));
                    let (centred, edge, a0, a1, r0, r1, b0, b1, lo, hi) = if bar.vertical {
                        (((at.t + at.b) / 2 - (br.t + br.b) / 2).abs() <= 1, at.t <= e || at.b >= SH - e, at.l, at.r, bar.rect.l, bar.rect.r, band.l, band.r, e, SW - e)
                    } else {
                        (((at.l + at.r) / 2 - (br.l + br.r) / 2).abs() <= 1, at.l <= e || at.r >= SW - e, at.t, at.b, bar.rect.t, bar.rect.b, band.t, band.b, e, SH - e)
                    };
                    assert!(centred || edge, "{what}: centred on its button");
                    let after = b0 > r0;
                    let size_ = a1 - a0;
                    // (the two places a name has: beside the toolbar away from the row, and
                    // beyond the row; each with or without room on the screen)
                    let away = if after { r0 - gap - size_ } else { r1 + gap };
                    let beyond = if after { b1.max(row.as_ref().map(|x| if bar.vertical { x.rect.r } else { x.rect.b }).unwrap_or(b1)) + gap } else { b0.min(row.as_ref().map(|x| if bar.vertical { x.rect.l } else { x.rect.t }).unwrap_or(b0)) - gap - size_ };
                    let fits = |v: i32| v >= lo && v + size_ <= hi;
                    if in_row.is_none() {
                        if fits(away) {
                            assert_eq!(a0, away, "{what}: right beside the toolbar, away from the row");
                        } else {
                            assert!(fits(beyond) && a0 == beyond, "{what}: no room there, so beyond the row: {at:?}");
                            no_room += 1;
                        }
                    } else if fits(beyond) {
                        assert_eq!(a0, beyond, "{what}: beyond the row");
                    } else {
                        assert!(fits(away) && a0 == away, "{what}: no room beyond the row, so beside the toolbar: {at:?}");
                    }
                    rows[after as usize + 2 * bar.vertical as usize] += 1;
                    walked += 1;
                };
                let on_bar: Vec<Btn> = o.layout().unwrap().items.iter().map(|(b, _)| *b).collect();
                for b in on_bar {
                    let p = spot(&o, b);
                    // (from outside, so that no row of the button before is in the way)
                    o.mouse_move(p.0, 5);
                    o.mouse_move(5, 5);
                    o.mouse_move(p.0, p.1);
                    // (the name stands where it will stand once the button's row is open)
                    let before = o.bar_tip().map(|t| t.1);
                    let open_before = o.row_layout().is_some();
                    o.mouse_move(p.0 + 1, p.1);
                    let p = spot(&o, b);
                    o.mouse_move(p.0, p.1);
                    check(&o, b);
                    assert_eq!(before, o.bar_tip().map(|t| t.1), "{b:?} at {size} %, scale {scale}, {sel:?} {side:?}: the name does not move when the row opens (a row was open before: {open_before}, is now: {})", o.row_layout().is_some());
                    // every button of the row that opened for it
                    let in_row: Vec<(Btn, R)> = o.row_layout().map(|r| r.items).unwrap_or_default();
                    for (rb, rr) in in_row {
                        if rb == Btn::Slider {
                            continue;
                        }
                        o.mouse_move((rr.l + rr.r) / 2, (rr.t + rr.b) / 2);
                        if o.row_layout().map(|r| r.items.iter().any(|(x, _)| *x == rb)).unwrap_or(false) {
                            check(&o, rb);
                        }
                    }
                }
            }
        }
    }
    assert!(walked > 15 * 30 * 3, "{walked} names walked");
    assert!(rows.iter().all(|n| *n > 200), "the row after and before the toolbar, lying and upright: {rows:?}");
    assert!(no_room > 20, "{no_room} names with no room beside the toolbar");
}

// ---------------------------------------------------------------- after the first live trial of 2.5.0

/// "Now" is the command's own icon and no word (a camera under Delay capture), Auto is Whole
/// page's own icon, "By hand" a hand; the seconds keep their numbers. Each still has its name
/// under the pointer.
#[test]
fn now_and_auto_are_icons_alone_and_the_rest_keep_their_words() {
    assert!(chip_face(Btn::Now, Some(Btn::Delay)) == (Icon::Camera, String::new(), 20.0));
    assert!(chip_face(Btn::Now, Some(Btn::Record)).0 == Icon::Video);
    assert!(chip_face(Btn::Now, Some(Btn::Gif)).0 == Icon::Gif);
    assert!(chip_face(Btn::Auto, Some(Btn::Scroll)) == (Icon::Scroll, String::new(), 20.0));
    assert!(chip_face(Btn::ByHand, Some(Btn::Scroll)) == (Icon::Wheel, String::new(), 20.0));
    for n in count::SECS {
        assert!(chip_face(Btn::Secs(n), Some(Btn::Gif)) == (Icon::Stopwatch, format!("{n} s"), 13.0));
    }
    assert_eq!((Btn::Now.tip(), Btn::Auto.tip(), Btn::ByHand.tip()), ("Now", "Scroll automatically", "Scroll by hand"));
    if !DELAYS {
        return;
    }
    // (on the toolbar "Now" is a button as wide as any, under its command)
    let mut o = ov();
    let p = spot(&o, Btn::Record);
    o.mouse_move(p.0, p.1);
    o.mouse_move(p.0 + 1, p.1);
    let row = o.row_layout().expect("the seconds");
    assert_eq!(row.items[0].0, Btn::Now);
    assert_eq!(row.items[0].1.w(), o.cell());
    assert!(row.items[1].1.w() > o.cell(), "a number of seconds has its number beside its icon");
}

/// The red of a pixel against its blue, summed over a part of a frame: what is lit in red
/// has much more red than blue, what is lit in blue the other way.
fn red_and_blue(f: &[u8], w: i32, r: R) -> (i64, i64) {
    let (mut red, mut blue) = (0i64, 0i64);
    for y in r.t..r.b {
        for x in r.l..r.r {
            let i = ((y * w + x) * 4) as usize;
            red += f[i + 2] as i64;
            blue += f[i] as i64;
        }
    }
    (red, blue)
}

/// The seconds of the three in red, and their "Now", light in red under the pointer, tile,
/// icon and words alike, in every kind of menu and in every theme; the two ways to scroll a
/// whole page light in blue. (In the light theme the words under a red tile were blue.)
// (the Mac App Store build has no Auto and no updater: tested for it below)
#[cfg(not(feature = "appstore"))]
#[test]
fn the_choices_of_the_three_in_red_light_in_red_and_whole_pages_in_blue() {
    if !DELAYS {
        return;
    }
    let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let before = theme();
    let mut last = Ok(());
    for _ in 0..6 {
        last = (|| {
            for th in 0..3u8 {
                set_theme(th);
                for kind in [None, Some(radial::Kind::One), Some(radial::Kind::Two)] {
                    for (cmd, k, red) in [(Btn::Record, 1usize, true), (Btn::Delay, 0, true), (Btn::Gif, 3, true), (Btn::Scroll, 1, false)] {
                        if cmd == Btn::Scroll && !BY_HAND {
                            continue;
                        }
                        // (a plain grey page, so that only what is lit has a colour)
                        let shot = Shot { x: 0, y: 0, w: SW, h: SH, px: vec![128; (SW * SH * 4) as usize] };
                        let mut o = Overlay::new(shot, 1.0, false, None, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
                        o.ring_kind = kind;
                        select(&mut o, SEL);
                        // (the choices open, and the pointer on the kth of them)
                        let cell = match kind {
                            None => {
                                let p = spot(&o, cmd);
                                o.mouse_move(p.0, p.1);
                                o.mouse_move(p.0 + 1, p.1);
                                let r = o.row_layout().ok_or("no row")?.items[k].1;
                                o.mouse_move((r.l + r.r) / 2, (r.t + r.b) / 2);
                                o.refresh();
                                r
                            }
                            Some(_) => {
                                let p = act_at(&o, cmd);
                                glide_to(&mut o, p);
                                o.tick();
                                let opts = o.ring.as_ref().unwrap().opts.clone().ok_or("no chips")?;
                                let (c0, c1) = if kind == Some(radial::Kind::One) { (97.0, 137.0) } else { (138.0, 182.0) };
                                let q = polar(&o, (opts.segs[k].1 + opts.segs[k].2) / 2.0, (c0 + c1) / 2.0);
                                glide_to(&mut o, q);
                                o.tick();
                                if o.ring.as_ref().unwrap().hover != Some(radial::Slot::Opt(k)) {
                                    eprintln!("{kind:?} {cmd:?} chip {k}: {:?}", o.ring.as_ref().unwrap().hover);
                                    return Err("the pointer is not on the chip");
                                }
                                R { l: q.0 - 14, t: q.1 - 14, r: q.0 + 14, b: q.1 + 14 }
                            }
                        };
                        if theme() != th {
                            return Err("the theme changed meanwhile");
                        }
                        let f = frame(&o);
                        let (r, b) = red_and_blue(&f, SW, cell);
                        let n = (cell.w() * cell.h()) as i64;
                        if red && r <= b + n * 12 {
                            return Err("a choice of the three in red does not light in red");
                        }
                        if !red && b <= r + n * 6 {
                            return Err("a way to scroll a whole page does not light in blue");
                        }
                        // (and no blue ink on a red tile: the light theme's lit ink is a deep
                        // blue, which is nowhere in a lit red choice)
                        if red {
                            let mut blue_ink = 0;
                            for y in cell.t..cell.b {
                                for x in cell.l..cell.r {
                                    let i = ((y * SW + x) * 4) as usize;
                                    if f[i] as i32 > f[i + 2] as i32 + 60 {
                                        blue_ink += 1;
                                    }
                                }
                            }
                            if blue_ink > 0 {
                                return Err("blue ink on a red tile");
                            }
                        }
                    }
                }
            }
            Ok(())
        })();
        if last.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    set_theme(before);
    last.unwrap();
}

/// The words and icons of the choices keep a least size of their own: at 60 % with graduated
/// sizes they are not half of what is written, and the chips are long enough for them.
#[test]
fn the_choices_stay_readable_at_the_smallest_menu() {
    if !DELAYS {
        return;
    }
    for (scale, size) in [(1.0f32, 0.6f32), (1.5, 0.6), (2.0, 0.6), (1.0, 0.5), (2.0, 0.5)] {
        let mut o = overlay_at(scale);
        (o.look.size, o.look.grad) = (size, true);
        select(&mut o, R { l: 300, t: 150, r: 1100, b: 500 });
        let p = spot(&o, Btn::Gif);
        o.mouse_move(p.0, p.1);
        o.mouse_move(p.0 + 1, p.1);
        let row = o.row_layout().expect("the seconds");
        assert!(o.ui() * o.row_scale() < 0.5 * scale + 0.01, "(the menu's own scale there is under half)");
        let ts = (o.ui() * o.row_scale()).max(CHIP_LEAST * scale * o.row_scale());
        assert!(ts >= 0.6 * scale, "at {scale}: the words are drawn at {ts}");
        for (b, r) in &row.items {
            let (_, word, size) = chip_face(*b, Some(Btn::Gif));
            if word.is_empty() {
                continue;
            }
            let need = size * ts + 4.0 * o.ui() + crate::text::measure(&word, crate::text::Font::Small, ts).0 as f32;
            assert!(need <= r.w() as f32, "{b:?} at {scale}: its icon and words need {need} of {}", r.w());
        }
    }
    assert!(CHIP_LEAST >= 0.7);
}

/// Big bang hands the menu over without a jump: the real menu is still in the overlay's own
/// picture for the first moment and again for the last, while the countdown's picture of it
/// fades over it and away; in between the countdown's is nearly solid, as the mockup's dark
/// glass. The core swells with each second's kick, and the area flashes white as it is taken.
#[test]
fn big_bang_takes_the_menu_over_and_hands_it_back_without_a_jump() {
    if !DELAYS {
        return; // (the Mac has no countdown yet)
    }
    for kind in [Some(radial::Kind::One), Some(radial::Kind::Two), None] {
        let mut o = overlay_at(1.0);
        o.ring_kind = kind;
        o.animate = true;
        select(&mut o, SEL);
        assert!(o.count_start(Btn::Delay, 3));
        o.count.as_mut().unwrap().style = count::Style::Bang;
        let alpha = |o: &Overlay| pane_of(o).1.chunks_exact(4).map(|p| p[3] as u64).sum::<u64>();
        // (it fades in over the real menu)
        assert!(o.menu_shows());
        o.count_at(30.0);
        let early = alpha(&o);
        assert!(o.menu_shows() && early > 0);
        o.count_at(140.0);
        assert!(!o.menu_shows() && alpha(&o) > early * 2, "{kind:?}");
        // (nearly solid on its way: the middle of a band, or of the capsule, lets little through)
        let (_, buf) = pane_of(&o);
        let most = buf.chunks_exact(4).map(|p| p[3]).max().unwrap();
        assert!(most >= 225, "{kind:?}: the countdown's menu is see-through ({most})");
        // The core swells at a second's kick and is back between kicks.
        let width = |o: &Overlay| {
            let (r, buf) = pane_of(o);
            let y = r.h() / 2;
            (0..r.w()).filter(|x| buf[((y * r.w() + x) * 4 + 3) as usize] > 200).count()
        };
        o.count_at(1990.0);
        let rest = width(&o);
        o.count_at(2012.0);
        assert!(width(&o) > rest, "{kind:?}: the core does not swell at the kick ({} against {rest})", width(&o));
        // The picture is taken: a white flash over the area that fades, and the real menu is
        // back under the countdown's for the last moment.
        o.count_at(3001.0);
        assert_eq!(o.count_tick(), count::Step::Shoot);
        assert!(o.count_shot(Some(other_shot())));
        assert!((o.count_flash() - 0.28).abs() < 0.02);
        let lit = pixel(&frame(&o), SEL.l + 30, SEL.t + 30);
        o.count_at(200.0);
        assert!(o.count_flash() > 0.0 && o.count_flash() < 0.2);
        o.count_at(330.0);
        assert_eq!(o.count_flash(), 0.0);
        let plain = pixel(&frame(&o), SEL.l + 30, SEL.t + 30);
        assert_ne!(lit, plain, "{kind:?}: no flash");
        assert!(!o.menu_shows());
        let full = alpha(&o);
        o.count_at(650.0);
        assert!(o.menu_shows() && alpha(&o) < full, "{kind:?}: the real menu is under it at the end, and it fades");
        o.count_at(701.0);
        assert_eq!(o.count_tick(), count::Step::Done);
    }
}

/// Where the countdown's shape stands on the area's outline, the outline goes round it in a
/// rounded cut-out and never touches it: the strips leave the cut-out empty, and the shape's
/// own picture draws the outline's way round, inside the area. In every look, over every menu.
#[test]
fn the_frame_goes_round_the_countdown_and_never_touches_it() {
    if !DELAYS {
        return; // (the Mac has no countdown yet)
    }
    for style in [count::Style::Bang, count::Style::Follow, count::Style::Edge] {
        for kind in [Some(radial::Kind::One), Some(radial::Kind::Two), None] {
            for scale in [1.0f32, 2.0] {
                let what = format!("{style:?} over {kind:?} at {scale}");
                let mut o = overlay_at(scale);
                o.ring_kind = kind;
                o.animate = true;
                select(&mut o, SEL);
                assert!(o.count_start(Btn::Delay, 3));
                o.count.as_mut().unwrap().style = style;
                o.count_at(1500.0);
                let n = o.count_notch().expect("a cut-out");
                let hot = o.count_hot().expect("the shape");
                // (the cut-out is the shape and more: `NOTCH` units at the least all round)
                let (sw, sh) = ((hot.w() as f32 - 12.0 * o.ui()), (hot.h() as f32 - 12.0 * o.ui()));
                assert!(n.2 >= sw + 2.0 * count::NOTCH * scale - 3.0 && n.3 >= sh + 2.0 * count::NOTCH * scale - 3.0, "{what}: {n:?} round {sw} x {sh}");
                // Nothing of the strips lies in the cut-out.
                let strips = o.count_strips().unwrap();
                let mut cut = 0;
                for (i, r) in strips.iter().enumerate() {
                    let mut buf = vec![9u8; (r.w() * r.h() * 4) as usize];
                    o.count_paint_strip(i, &mut buf);
                    for y in 0..r.h() {
                        for x in 0..r.w() {
                            let (px, py) = ((r.l + x) as f32 + 0.5, (r.t + y) as f32 + 0.5);
                            let (dx, dy) = ((px - n.0).abs() - (n.2 / 2.0 - n.4), (py - n.1).abs() - (n.3 / 2.0 - n.4));
                            let within = dx <= n.4 && dy <= n.4 && (dx <= 0.0 || dy <= 0.0 || dx * dx + dy * dy <= n.4 * n.4);
                            if within {
                                cut += 1;
                                assert_eq!(buf[((y * r.w() + x) * 4 + 3) as usize], 0, "{what}: the outline runs through the cut-out at {px}, {py}");
                            }
                        }
                    }
                }
                // Where the shape stands on the outline (a ring's, at the area's corner): the
                // outline's way round is drawn at the cut-out's edge, inside the area, and a
                // clear gap lies between it and the shape.
                // (not a ring that was moved in from the screen's edge, away from the corner)
                let on_corner = (n.0 - SEL.r as f32).abs() < 2.0 && (n.1 - SEL.b as f32).abs() < 2.0;
                if kind.is_some() && style != count::Style::Edge && on_corner {
                    assert!(cut > 0, "{what}: the ring's shape stands on the corner");
                    let (r, buf) = pane_of(&o);
                    // (along the line from the shape's middle up and to the left, into the area)
                    let (cx, cy) = (n.0 - r.l as f32, n.1 - r.t as f32);
                    // (the outline is blue: how much blue there is at a pixel of the picture)
                    let a_at = |d: f32| buf[(((cy - d * 0.7071).round() as i32 * r.w() + (cx - d * 0.7071).round() as i32) * 4) as usize];
                    let edge = n.2 / 2.0;
                    assert!((-2..=2).any(|k| a_at(edge + k as f32) > 25), "{what}: no outline round the shape");
                    assert!(a_at(edge - 2.0 * scale) < 25 && a_at(edge - 3.0 * scale) < 25, "{what}: no gap between the shape and the outline");
                }
            }
        }
    }
    assert_eq!(count::NOTCH, 5.0);
}

/// The edge line's tab is whole on its screen whatever the area: a strip a few pixels wide at
/// either edge of the screen, at every size of the menu, counting from 3 and from 10. Its
/// number fits it, and all of what takes the click to cancel is on the screen too.
#[test]
fn the_edge_lines_tab_is_whole_on_the_screen_for_the_narrowest_area() {
    if !DELAYS {
        return; // (the Mac has no countdown yet)
    }
    use crate::text::measure_px;
    for scale in [1.0f32, 2.0] {
        for size in [0.6f32, 1.0, 1.5] {
            for wide in [1, 2, 5, 12, 27, 42] {
                for (side, sel) in [("left", R { l: 0, t: 200, r: wide, b: 700 }), ("right", R { l: SW - wide, t: 200, r: SW, b: 700 }), ("top", R { l: 300, t: 0, r: 900, b: wide }), ("bottom", R { l: 300, t: SH - wide, r: 900, b: SH })] {
                    for secs in [3u8, 10] {
                        let what = format!("{wide} px at the {side}, menu {size}, scale {scale}, {secs} s");
                        let mut o = overlay_at(scale);
                        o.look.size = size;
                        o.animate = true;
                        o.sel = Some(sel);
                        o.refresh();
                        assert!(o.count_start(Btn::Delay, secs), "{what}");
                        o.count.as_mut().unwrap().style = count::Style::Edge;
                        o.count_at(900.0);
                        let hot = o.count_hot().expect("the tab");
                        assert!(inside(hot, SCREEN), "{what}: the tab or its click target is off the screen: {hot:?}");
                        // (the tab itself, without the room round it; its number fits it)
                        let m = 6.0 * o.ui();
                        let (tw, th) = (hot.w() as f32 - 2.0 * m, hot.h() as f32 - 2.0 * m);
                        let (nw, nh) = measure_px(&secs.to_string(), 12.5 * o.ui().max(scale));
                        assert!(nw as f32 + 4.0 <= tw && nh as f32 <= th + 2.0, "{what}: {secs} is {nw} x {nh} in a tab of {tw} x {th}");
                        assert!(tw >= 27.0 * scale && th >= 19.0 * scale, "{what}: the tab is smaller than at the screen's scaling");
                        // (and it is drawn: its number's ink is in its picture)
                        let (_, buf) = pane_of(&o);
                        assert!(shown_and_red(&buf).0 > 100, "{what}");
                    }
                }
            }
        }
    }
}

/// The control that flows out of a countdown has one red dot all the way (the travelling one,
/// which lands where the control's own blinks), ends as the control itself, and is drawn from
/// a destination built once.
#[test]
fn the_recording_control_flows_out_with_one_red_dot() {
    use crate::ui::recpill::{PH, PM, PW};
    for s in [1.0f32, 2.0] {
        let (lw, lh) = (((PW + 2.0 * PM) * s).round() as i32, ((PH + 2.0 * PM) * s).round() as i32);
        let from = count::Handoff { x: 0, y: 0, w: 48.0, h: 48.0, r: 24.0, scale: s, red: (0.0, 0.0), red_r: 8.0, reduced: false };
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        let mut end = buf.clone();
        crate::ui::recpill::render(&mut end, lw, lh, s, 0, false, true, false, None);
        // (red blobs along the control's middle line: runs of strongly red pixels)
        let dots = |buf: &[u8]| {
            let y = lh / 2;
            let (mut n, mut on) = (0, false);
            // (left of the control's middle and a little over it: where the dot travels and
            // lands; the control's buttons at its right are not dots)
            for x in 0..lw / 2 + (10.0 * s) as i32 {
                let p = &buf[((y * lw + x) * 4) as usize..][..4];
                let red = p[3] > 200 && p[2] > 200 && p[1] < 110 && p[0] < 110;
                if red && !on {
                    n += 1;
                }
                on = red;
            }
            n
        };
        for k in 0..=40 {
            let k = k as f32 / 40.0;
            count::pill_morph(&mut buf, lw, lh, s, k, &from);
            assert_eq!(dots(&buf), 1, "at {k} of the way, scale {s}");
        }
        assert!(buf == end, "it ends as the control itself");
        // (the same picture each time, from the destination kept)
        let mut again = vec![0u8; buf.len()];
        count::pill_morph(&mut again, lw, lh, s, 0.75, &from);
        count::pill_morph(&mut buf, lw, lh, s, 0.75, &from);
        assert!(again == buf);
    }
}

/// A ring is never larger than its screen: at 1280 by 720 and 1536 by 864 at 200 % with the
/// menu at 150 % and graduated sizes, every command, every tool and every choice that can
/// open lies on the screen, where it is drawn and where it is hit; at 1920 by 1080 too. On a
/// screen with room the ring is the size chosen.
#[test]
fn a_ring_fits_its_screen_with_everything_that_opens_on_it() {
    for (w, h) in [(1280, 720), (1536, 864), (1920, 1080)] {
        let screen = R { l: 0, t: 0, r: w, b: h };
        for kind in [radial::Kind::One, radial::Kind::Two] {
            for grad in [true, false] {
                for at in [(w / 2, h / 2), (40, 40), (w - 30, h - 30), (w / 2, h - 20), (20, h / 2)] {
                    let what = format!("{kind:?} on {w} x {h}, graduated {grad}, opened at {at:?}");
                    let shot = Shot { x: 0, y: 0, w, h, px: vec![40; (w * h * 4) as usize] };
                    let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![screen], COLORS[0], 5.0);
                    o.ring_kind = Some(kind);
                    (o.look.size, o.look.grad) = (1.5, grad);
                    select(&mut o, R { l: (at.0 - 300).max(0), t: (at.1 - 200).max(0), r: at.0, b: at.1 });
                    let reach = radial::reach_units(kind, grad) * o.ui();
                    assert!(2.0 * reach <= w.min(h) as f32, "{what}: the ring is larger than its screen ({reach})");
                    let r = o.ring.as_ref().expect("the ring");
                    let (cx, cy, n) = (r.cx, r.cy, r.acts.len());
                    // (the commands' own ring is all on the screen; what opens outside it is
                    // turned to where there is room, and checked piece by piece below)
                    let own = o.ring.as_ref().unwrap().act_mid() * o.ui() + 20.0 * o.ui();
                    assert!(cx as f32 - own >= -1.0 && cy as f32 - own >= -1.0 && cx as f32 + own <= w as f32 + 1.0 && cy as f32 + own <= h as f32 + 1.0, "{what}: its commands reach off the screen from ({cx}, {cy})");
                    // every command: on the screen, and hit where it is
                    for i in 0..n {
                        let r = o.ring.as_ref().unwrap();
                        let p = polar(&o, r.act_angle(i), r.act_mid());
                        assert!(screen.has(p.0, p.1), "{what}: command {i} is at {p:?}");
                        // (from the middle each time: from "Mark up" to its neighbour the compact
                        // ring waits a moment, for a pointer that only cuts the corner)
                        o.mouse_move(cx, cy);
                        o.mouse_move(p.0 - 2, p.1 - 2);
                        o.mouse_move(p.0, p.1);
                        assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Act(i)), "{what}: command {i} is not hit where it is drawn");
                    }
                    // every tool, and its options once open (the compact ring: from Mark up)
                    if kind == radial::Kind::Two {
                        let p = act_at_mid(&o, radial::MARKUP);
                        glide_to(&mut o, p);
                    }
                    for k in 0..Tool::ALL.len() {
                        let r = o.ring.as_ref().unwrap();
                        let g_mid = if kind == radial::Kind::One { if grad { 65.0 } else { 69.0 } } else { 160.0 };
                        let p = polar(&o, r.tool_angle(k), g_mid);
                        assert!(screen.has(p.0, p.1), "{what}: tool {k} is at {p:?}");
                        glide_to(&mut o, p);
                        o.tick();
                        assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Tool(k)), "{what}: tool {k}");
                        if let Some(opts) = o.ring.as_ref().unwrap().opts.clone() {
                            let far = reach - 12.0 * o.ui();
                            for (_, a0, a1) in &opts.segs {
                                let a = ((a0 + a1) / 2.0).to_radians();
                                let q = (cx as f32 + a.cos() * far, cy as f32 + a.sin() * far);
                                assert!(q.0 >= 0.0 && q.1 >= 0.0 && q.0 <= w as f32 && q.1 <= h as f32, "{what}: an option of tool {k} is off the screen at {q:?}");
                            }
                        }
                    }
                    // (with room, the size chosen: nothing is made smaller that need not be)
                    if (w, h) == (1920, 1080) {
                        let need = (2.0 * radial::reach_units(kind, grad) + 16.0) * 3.0 + 32.0;
                        assert_eq!(o.ui() == 3.0, need <= 1080.0, "{what}: {}", o.ui());
                    }
                }
            }
        }
    }
    // (a large screen: exactly the size chosen)
    let mut o = overlay_at(1.0);
    o.ring_kind = Some(radial::Kind::One);
    o.look.size = 1.5;
    select(&mut o, SEL);
    assert_eq!(o.ui(), 1.5);
}

/// A ring is sized for the screen it opens on, under the pointer, not for the selection's: a
/// selection mostly on a 3840 by 2160 screen, let go on a 1280 by 720 one beside it (200 %,
/// menu at 150 %), opened a ring sized for the large one, five of its commands below the
/// small one's edge. Every command, tool and choice now lies on the small screen and is hit
/// where it is drawn.
#[test]
fn a_ring_fits_the_screen_it_opens_on_not_the_one_with_most_of_the_selection() {
    let (big, small) = (R { l: 0, t: 0, r: 3840, b: 2160 }, R { l: 3840, t: 0, r: 5120, b: 720 });
    let (w, h) = (5120, 2160);
    for kind in [radial::Kind::One, radial::Kind::Two] {
        for grad in [true, false] {
            let what = format!("{kind:?}, graduated {grad}");
            let shot = Shot { x: 0, y: 0, w, h, px: vec![40; (w * h * 4) as usize] };
            let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![big, small], COLORS[0], 5.0);
            o.ring_kind = Some(kind);
            (o.look.size, o.look.grad) = (1.5, grad);
            select(&mut o, R { l: 1500, t: 80, r: 4470, b: 390 });
            assert_eq!(o.monitor_of(o.sel.unwrap()), big, "(most of the selection is on the large screen)");
            assert_eq!(o.ring_monitor(), small);
            let reach = radial::reach_units(kind, grad) * o.ui();
            assert!(2.0 * reach <= small.h() as f32, "{what}: the ring ({reach}) is larger than the small screen");
            let (cx, cy, n) = { let r = o.ring.as_ref().expect("the ring"); (r.cx, r.cy, r.acts.len()) };
            assert!(small.has(cx, cy), "{what}: its middle is off the small screen");
            for i in 0..n {
                let r = o.ring.as_ref().unwrap();
                let p = polar(&o, r.act_angle(i), r.act_mid());
                assert!(small.has(p.0, p.1), "{what}: command {i} is at {p:?}, off the screen the ring is on");
                o.mouse_move(cx, cy);
                o.mouse_move(p.0 - 2, p.1 - 2);
                o.mouse_move(p.0, p.1);
                assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Act(i)), "{what}: command {i} is not hit where it is drawn");
            }
            if kind == radial::Kind::Two {
                let p = act_at_mid(&o, radial::MARKUP);
                glide_to(&mut o, p);
            }
            for k in 0..Tool::ALL.len() {
                let r = o.ring.as_ref().unwrap();
                let g_mid = if kind == radial::Kind::One { if grad { 65.0 } else { 69.0 } } else { 160.0 };
                let p = polar(&o, r.tool_angle(k), g_mid);
                assert!(small.has(p.0, p.1), "{what}: tool {k} is at {p:?}");
                glide_to(&mut o, p);
                o.tick();
                assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Tool(k)), "{what}: tool {k}");
            }
            // Delay capture's seconds: on the small screen too, each hit where it is
            if DELAYS {
                let p = act_at_mid(&o, Btn::Delay);
                glide_to(&mut o, p);
                o.tick();
                o.delay_open();
                let r = o.ring.as_ref().unwrap();
                let (segs, rm) = (r.opts.as_ref().expect("the seconds").segs.clone(), r.opts_mid().unwrap());
                for (j, (_, a0, a1)) in segs.iter().enumerate() {
                    let p = polar(&o, (a0 + a1) / 2.0, rm);
                    assert!(small.has(p.0, p.1), "{what}: choice {j} is at {p:?}");
                    glide_to(&mut o, p);
                    assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Opt(j)), "{what}: choice {j} is not hit where it is drawn at {p:?} (centre {cx},{cy}, rm {rm}, segs {segs:?}, opts {:?})", o.ring.as_ref().unwrap().opts.as_ref().map(|x| x.cmd));
                }
            }
        }
    }
}

/// The middle of command `b`'s place on the ring, at the menu's own scale.
fn act_at_mid(o: &Overlay, b: Btn) -> (i32, i32) {
    let r = o.ring.as_ref().unwrap();
    let i = r.acts.iter().position(|x| *x == b).expect("the command is on the ring");
    polar(o, r.act_angle(i), r.act_mid())
}

/// Ctrl+D opens the seconds and the keys are in them: Left and Right go through them, Enter
/// runs the one reached, Esc goes back; no arrow moves the selection while they are open. On
/// the toolbar and on both rings.
#[test]
fn the_keys_work_the_open_choices() {
    if !DELAYS {
        return;
    }
    for kind in [None, Some(radial::Kind::One), Some(radial::Kind::Two)] {
        let what = format!("{kind:?}");
        let mut o = overlay_at(1.0);
        o.ring_kind = kind;
        select(&mut o, SEL);
        // (which choice the keys are on)
        let at = |o: &Overlay| match &o.ring {
            Some(r) => match r.hover {
                Some(radial::Slot::Opt(k)) => Some(k),
                _ => None,
            },
            None => o.chip_focus,
        };
        assert_eq!(o.key_down(Key::Letter(b'D'), true, false), Action::None);
        assert_eq!(o.chips_of(), Some(Btn::Delay), "{what}");
        assert_eq!(at(&o), Some(1), "{what}: the keys are on the first number of seconds");
        // Right and Left through them, round; the selection stays where it is.
        for (k, want) in [(Key::Right, 2), (Key::Right, 3), (Key::Right, 0), (Key::Left, 3), (Key::Left, 2)] {
            assert_eq!(o.key_down(k, false, false), Action::None);
            assert_eq!(at(&o), Some(want), "{what}");
        }
        if kind.is_none() {
            for k in [Key::Down, Key::Up] {
                o.key_down(k, false, false);
                assert_eq!(at(&o), Some(2), "{what}: Up or Down leaves the choices");
            }
        }
        assert_eq!(o.sel, Some(SEL), "{what}: an arrow moved the selection");
        assert_eq!(o.chips_of(), Some(Btn::Delay));
        // Enter runs the one reached: 5 seconds, not Copy.
        assert_eq!(o.key_down(Key::Enter, false, false), Action::Count, "{what}");
        assert_eq!(o.count.as_ref().map(|c| (c.src, c.secs)), Some((Btn::Delay, 5)), "{what}");
        // Esc puts them away and the keys are on the command again.
        let mut o = overlay_at(1.0);
        o.ring_kind = kind;
        select(&mut o, SEL);
        o.key_down(Key::Letter(b'D'), true, false);
        assert_eq!(o.key_down(Key::Esc, false, false), Action::None, "{what}");
        assert_eq!(o.chips_of(), None, "{what}: Esc leaves the choices open");
        assert!(o.count.is_none() && o.sel == Some(SEL));
        match &o.ring {
            Some(r) => assert_eq!(r.hover.map(|h| matches!(h, radial::Slot::Act(i) if r.acts[i] == Btn::Delay)), Some(true), "{what}: back on Delay capture"),
            None => assert_eq!(o.chip_focus, None),
        }
        // (the pointer takes over again once it moves)
        if kind.is_none() {
            o.key_down(Key::Letter(b'D'), true, false);
            o.refresh();
            let q = spot(&o, Btn::Secs(10));
            o.mouse_move(q.0, q.1);
            assert_eq!(o.chip_focus, None);
            assert_eq!(click(&mut o, q.0, q.1), Action::Count);
        }
    }
}

/// On a short toolbar the list under "More" keeps the choices of what it holds: Whole page
/// wears a "›", and Right, or a click on that end of its row, opens Auto and By hand as the
/// toolbar's row at "More", worked by the keys or the pointer; a plain click on the row still
/// scrolls by itself, and the marks are warned of once.
// (the Mac App Store build has no Auto and no updater: tested for it below)
#[cfg(not(feature = "appstore"))]
#[test]
fn the_list_under_more_keeps_the_choices_of_whole_page() {
    if !BY_HAND {
        return;
    }
    let (w, h) = (1280, 720);
    let screen = R { l: 0, t: 0, r: w, b: h };
    let open = || {
        let shot = Shot { x: 0, y: 0, w, h, px: vec![40; (w * h * 4) as usize] };
        let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![screen], COLORS[0], 5.0);
        select(&mut o, R { l: 200, t: 100, r: 900, b: 400 });
        assert!(o.overflow().contains(&Btn::Scroll));
        press(&mut o, Btn::More);
        o
    };
    let row = |o: &Overlay| o.menu_layout().and_then(|(_, rows)| rows.into_iter().find(|(m, _)| *m == Mi::Scroll)).map(|(_, r)| r).expect("the row of Whole page");
    // only what has choices wears the mark
    let o = open();
    assert_eq!(o.more_choices(Mi::Scroll), Some(Btn::Scroll));
    assert!(o.more_choices(Mi::Pdf).is_none() && o.more_choices(Mi::Pin).is_none());
    // a plain click on the row: the command itself, at once
    let mut o = open();
    let r = row(&o);
    assert_eq!(click(&mut o, r.l + 60, (r.t + r.b) / 2), Action::Scroll);
    // a click on the "›": the two ways, as the toolbar's row at "More"
    let mut o = open();
    let r = row(&o);
    assert_eq!(click(&mut o, r.r - 12, (r.t + r.b) / 2), Action::None);
    assert!(o.menu.is_none() && o.row_cmd == Some(Btn::Scroll));
    o.refresh();
    let chips = o.row_layout().expect("the row of the two ways");
    assert_eq!(chips.items.iter().map(|(b, _)| *b).collect::<Vec<_>>(), [Btn::Auto, Btn::ByHand]);
    assert!(inside(chips.rect, screen));
    let q = mid(chips.items[1].1);
    o.mouse_move(q.0, q.1);
    assert_eq!(click(&mut o, q.0, q.1), Action::ScrollHand);
    // by the keys: Down to the row, Right into its choices, Right to By hand, Enter
    let mut o = open();
    let mut guard = 0;
    while o.menu_layout().and_then(|(_, rows)| o.menu_focus.and_then(|f| rows.get(f).map(|(m, _)| *m))) != Some(Mi::Scroll) {
        o.key_down(Key::Down, false, false);
        guard += 1;
        assert!(guard < 20, "the keys never reach Whole page");
    }
    assert_eq!(o.key_down(Key::Right, false, false), Action::None);
    assert!(o.menu.is_none() && o.row_cmd == Some(Btn::Scroll) && o.chip_focus == Some(0));
    assert_eq!(o.key_down(Key::Right, false, false), Action::None);
    assert_eq!(o.chip_focus, Some(1));
    assert_eq!(o.key_down(Key::Enter, false, false), Action::ScrollHand);
    // with marks placed: said once, then it goes on
    let mut o = open();
    o.marks.push(Mark::Rect { l: 250.0, t: 150.0, r: 400.0, b: 300.0, color: COLORS[0], width: 4.0 });
    let r = row(&o);
    click(&mut o, r.r - 12, (r.t + r.b) / 2);
    o.key_down(Key::Right, false, false);
    assert_eq!(o.key_down(Key::Enter, false, false), Action::None);
    assert_eq!(o.warned, Some(Btn::Scroll));
    assert_eq!(o.key_down(Key::Enter, false, false), Action::ScrollHand);
}

/// Copy colour has one name and one key wherever they are written, and the keys of a capture
/// in Settings list it.
#[test]
fn copy_colour_is_among_the_keys_of_a_capture() {
    assert_eq!(COPY_COLOUR, ("Copy colour", "C (with the magnifier)"));
    assert!(capture_keys().contains(&COPY_COLOUR));
}

/// On a short toolbar the three in red stay one group: all three keep their buttons, side by
/// side, or all three go under "More", side by side there, in their order; Close stays last.
/// (1280 by 720 at 200 % with the menu at 150 %: Delay capture stayed on the toolbar alone,
/// Record and GIF in the list.) From the list, Delay capture opens its seconds at "More".
#[test]
fn the_three_in_red_stay_together_on_a_short_toolbar_or_under_more() {
    if !DELAYS {
        return;
    }
    let (w, h) = (1280, 720);
    let screen = R { l: 0, t: 0, r: w, b: h };
    let red = [Btn::Delay, Btn::Record, Btn::Gif];
    let mut moved = 0;
    for size in [1.0f32, 1.25, 1.5] {
        // (lying under the area, above it, and standing beside one as high as the screen)
        for sel in [R { l: 45, t: 45, r: 640, b: 360 }, R { l: 300, t: 420, r: 1000, b: 700 }, R { l: 20, t: 10, r: 600, b: 710 }] {
            let what = format!("menu at {size}, area {sel:?}");
            let shot = Shot { x: 0, y: 0, w, h, px: vec![40; (w * h * 4) as usize] };
            let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![screen], COLORS[0], 5.0);
            o.look.size = size;
            select(&mut o, sel);
            let bar = o.layout().expect("the toolbar");
            assert!(inside(bar.rect, screen), "{what}: the toolbar is off the screen");
            let on: Vec<Btn> = bar.items.iter().map(|(b, _)| *b).collect();
            assert_eq!(on.last(), Some(&Btn::Close), "{what}: Close is last");
            let under = o.overflow();
            let at = |v: &[Btn], b: Btn| v.iter().position(|x| *x == b);
            let together = |v: &[Btn]| matches!(red.map(|b| at(v, b)), [Some(a), Some(b), Some(c)] if b == a + 1 && c == a + 2);
            if red.iter().any(|b| on.contains(b)) {
                assert!(together(&on) && red.iter().all(|b| !under.contains(b)), "{what}: the three in red are split: {on:?} and {under:?}");
                continue;
            }
            moved += 1;
            assert!(together(&under), "{what}: under More they are apart: {under:?}");
            // the list has them side by side, in red, and Delay capture's row opens its seconds
            press(&mut o, Btn::More);
            let (list, rows) = o.menu_layout().expect("the list under More");
            assert!(inside(list, screen));
            let ms: Vec<Mi> = rows.iter().map(|(m, _)| *m).collect();
            let d = ms.iter().position(|m| *m == Mi::Delay).expect("Delay capture is in the list");
            assert!(ms[d..].starts_with(&[Mi::Delay, Mi::Record, Mi::Gif]), "{what}: the three in red are apart in the list");
            assert!(o.menu_enabled(Mi::Delay));
            let row = rows[d].1;
            assert_eq!(click(&mut o, row.l + 60, (row.t + row.b) / 2), Action::None, "{what}");
            assert!(o.menu.is_none() && o.row_cmd == Some(Btn::Delay), "{what}: the seconds did not open");
            o.refresh();
            let chips = o.row_layout().expect("the seconds, at More");
            assert!(inside(chips.rect, screen), "{what}: the seconds are off the screen");
            let q = spot(&o, Btn::Secs(3));
            o.mouse_move(q.0, q.1);
            assert_eq!(click(&mut o, q.0, q.1), Action::Count, "{what}");
            assert_eq!(o.count.as_ref().map(|c| (c.src, c.secs)), Some((Btn::Delay, 3)));
        }
    }
    assert!(moved > 0, "(at 150 % the three go under More)");
}

/// "Now" says what it does: under Delay capture it takes the area again at once, under
/// Record and GIF the recording begins at once.
#[test]
fn now_says_retake_or_start() {
    if !DELAYS {
        return;
    }
    assert_eq!((NOW_RETAKE, NOW_START), ("Capture now", "Start now"));
    for (cmd, want) in [(Btn::Delay, NOW_RETAKE), (Btn::Record, NOW_START), (Btn::Gif, NOW_START)] {
        let mut o = ov();
        let p = spot(&o, cmd);
        o.mouse_move(p.0, p.1);
        o.mouse_move(p.0 + 1, p.1);
        if cmd == Btn::Delay {
            o.delay_open();
        }
        o.refresh();
        assert_eq!(o.chips_of(), Some(cmd));
        assert_eq!(o.tip(Btn::Now), want, "{cmd:?}");
        // (the pill that shows over the toolbar says it)
        let q = spot(&o, Btn::Now);
        o.mouse_move(q.0, q.1);
        assert_eq!(o.bar_tip().map(|t| t.0), Some(want.to_string()), "{cmd:?}");
    }
    // with nothing open it is still "Now"
    assert_eq!(ov().tip(Btn::Now), "Now");
}
/// At the smallest menu the words of the choices on a ring stay inside their tiles: "By hand",
/// "Medium" and the seconds under the stopwatch ran over the edges at 50 % (their words keep
/// a least size of their own, `CHIP_LEAST`, the tiles did not). Each icon and word lies inside
/// its tile with room to the band's edges and to its neighbours, graduated sizes on and off,
/// at 100 % and 200 %, on both rings; where the words are drawn at the menu's own size the
/// tiles are as they always were.
#[test]
fn the_words_of_the_choices_fit_their_tiles_at_the_smallest_menu() {
    let cmds: Vec<Btn> = [Btn::Scroll, Btn::Backdrop, Btn::Delay, Btn::Record, Btn::Gif].into_iter().filter(|b| chipped(*b)).collect();
    for scale in [1.0f32, 2.0] {
        for kind in [radial::Kind::One, radial::Kind::Two] {
            for grad in [false, true] {
                for size in [0.5f32, 0.6, 1.0] {
                    let what = format!("{kind:?} at {scale}, menu at {size}, graduated {grad}");
                    let mut o = overlay_at(scale);
                    o.ring_kind = Some(kind);
                    (o.look.size, o.look.grad) = (size, grad);
                    select(&mut o, R { l: 300, t: 150, r: 1100, b: 500 });
                    if size >= 1.0 {
                        assert_eq!(o.chip_least(kind, grad), 0.0, "{what}: the tiles changed where the words are at the menu's size");
                        continue;
                    }
                    for cmd in &cmds {
                        o.close_ring();
                        o.ring = None;
                        o.open_ring(700, 330);
                        o.ring_secs(*cmd, true);
                        let laid = o.chip_layout();
                        // (Whole page's two are icons alone: no word to fit)
                        assert!(laid.is_empty() || *cmd != Btn::Scroll, "{what}: a word under {cmd:?}");
                        for (b, (a0, a1, c0, c1), pts) in laid {
                            for (x, y) in pts {
                                let d = x.hypot(y);
                                let ang = y.atan2(x).to_degrees();
                                // (the angle on the same turn as the tile's)
                                let mid = (a0 + a1) / 2.0;
                                let ang = mid + (ang - mid + 540.0).rem_euclid(360.0) - 180.0;
                                // 1.5 units clear of the band's edges, and of the tile's sides
                                // (where its tile meets the next one)
                                let side = (1.5 / d).to_degrees();
                                assert!(d >= c0 + 1.5 - 0.01 && d <= c1 - 1.5 + 0.01, "{what}: {b:?} under {cmd:?} reaches {d} out of its band {c0}..{c1}");
                                assert!(ang >= a0 + side - 0.01 && ang <= a1 - side + 0.01, "{what}: {b:?} under {cmd:?} at {ang} reaches past its tile {a0}..{a1}");
                            }
                        }
                    }
                }
            }
        }
    }
    // drawn in every theme, the choices open, without trouble
    let _lock = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let was = crate::draw::theme();
    for th in [0u8, 1, 2] {
        crate::draw::set_theme(th);
        for kind in [radial::Kind::One, radial::Kind::Two] {
            let mut o = overlay_at(1.0);
            o.ring_kind = Some(kind);
            o.look.size = 0.5;
            select(&mut o, R { l: 300, t: 150, r: 1100, b: 500 });
            for cmd in &cmds {
                o.ring_secs(*cmd, true);
                frame(&o);
            }
        }
    }
    crate::draw::set_theme(was);
}

/// Each frame of the compact ring's fold (a tool's options and the arc of tools going at
/// once) at 150 % menu size on a 4K screen at 200 %, with the far side fading and without:
/// the quickest of eight runs for every frame, which leaves out what else the computer was
/// doing. Each is to be under 8.3 ms. (`cargo test --release fold_frame_time -- --ignored --nocapture`)
#[test]
#[ignore]
fn fold_frame_time() {
    let (w, h) = (3840, 2160);
    for (size, focus) in [(1.5f32, 1u8), (1.5, 0)] {
        let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() };
        let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
        o.look.size = size;
        o.look.focus = focus;
        o.ring_kind = Some(radial::Kind::Two);
        o.animate = true;
        select(&mut o, R { l: 600, t: 400, r: 2000, b: 1300 });
        let mut frame = vec![0u8; (w * h * 4) as usize];
        let mut best = [f64::MAX; 20];
        for _ in 0..8 {
            o.ring = None;
            o.tool = Tool::Shape;
            o.rbutton_up(1800, 1100);
            o.compose(&mut frame, o.bounds());
            std::thread::sleep(std::time::Duration::from_millis(700));
            o.compose(&mut frame, o.bounds());
            o.compose(&mut frame, o.bounds());
            for k in 0..20 {
                o.mouse_move(1800 + 300 + k * 3, 1100 - 100 + k);
                let e = o.ring_extent().unwrap();
                let t0 = std::time::Instant::now();
                o.compose(&mut frame, e);
                best[k as usize] = best[k as usize].min(t0.elapsed().as_secs_f64() * 1000.0);
                std::thread::sleep(std::time::Duration::from_millis(3));
            }
        }
        eprintln!("menu size {size}, see-through {focus}: worst {:.1} ms; {:?}", best.iter().cloned().fold(0.0, f64::max), best.map(|t| (t * 10.0).round() / 10.0));
    }
}

// ---------------------------------------------------------------- a cancelled capture leaves

/// An overlay that gives frames, with `SEL` selected and its menu (the toolbar, or the ring
/// of `kind`) all the way open.
fn open_with_frames(kind: Option<radial::Kind>) -> Overlay {
    let mut o = overlay_at(1.0);
    o.animate = true;
    o.ring_kind = kind;
    select(&mut o, SEL);
    std::thread::sleep(std::time::Duration::from_millis(560));
    o.tick();
    assert_eq!(o.ring.is_some(), kind.is_some());
    o
}

/// How many pixels of two frames differ.
fn differing(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(p, q)| p != q).count()
}

/// Close, Esc, a right-click on nothing and Cancel all ask for the same thing, and that is
/// what leaves: with every kind of menu the menu goes back the way it came (less and less of
/// it is drawn, never more), the window shows less and less, and after about a fifth of a
/// second it has left. Whatever does something (Copy) is no cancelling.
#[test]
fn a_cancelled_capture_leaves_the_way_it_came() {
    for kind in [None, Some(radial::Kind::One), Some(radial::Kind::Two)] {
        let mut o = open_with_frames(kind);
        // (on the ring with tools, a tool's options stand open too: they fold away with it)
        if kind == Some(radial::Kind::One) {
            let p = polar(&o, o.ring.as_ref().unwrap().tool_angle(0), 69.0);
            glide_to(&mut o, p);
            for _ in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(15));
                o.tick();
            }
            assert!(o.ring.as_ref().unwrap().opts.is_some(), "the Arrow's options are open");
        }
        assert!(!o.leaving() && o.leave_veil() == 1.0 && !o.left());
        // (the toolbar's Close and Esc ask for it; so does Close on a ring, with the ring open)
        match kind {
            None => {
                assert_eq!(press(&mut o, Btn::Close), Action::Close);
                assert_eq!(o.key_down(Key::Esc, false, false), Action::Close);
            }
            Some(_) => {
                let p = act_at_mid(&o, Btn::Close);
                glide_to(&mut o, p);
                assert_eq!(click(&mut o, p.0, p.1), Action::Close);
                assert!(o.ring.is_some());
            }
        }
        let whole = frame(&o);
        let t0 = std::time::Instant::now();
        assert!(o.leave(), "{kind:?}: it leaves");
        assert!(o.leaving() && o.animating());
        let (mut veils, mut frames) = (vec![o.leave_veil()], Vec::new());
        while !o.left() {
            assert!(t0.elapsed().as_secs_f32() < 1.0, "{kind:?}: it never left");
            std::thread::sleep(std::time::Duration::from_millis(12));
            o.tick();
            veils.push(o.leave_veil());
            frames.push(frame(&o));
        }
        let took = t0.elapsed().as_secs_f32();
        veils.push(o.leave_veil());
        assert!((LEAVE..LEAVE + 0.1).contains(&took), "{kind:?}: it took {took} s");
        assert!(veils[0] > 0.99 && *veils.last().unwrap() == 0.0 && veils.windows(2).all(|v| v[1] <= v[0]), "{kind:?}: the window shows less and less: {veils:?}");
        // (how much of the menu is still drawn: what differs from the last frame, where it
        // is gone; it only ever gets less, and at first all of it was there)
        let last = frames.last().unwrap().clone();
        let left: Vec<usize> = std::iter::once(&whole).chain(&frames).map(|f| differing(f, &last)).collect();
        assert!(left[0] > 4000, "{kind:?}: the menu was there: {left:?}");
        assert!(left.windows(2).all(|v| v[1] <= v[0] + v[0] / 12 + 40), "{kind:?}: it only goes: {left:?}");
        assert!(left[left.len() / 2] < left[0], "{kind:?}: half of the way it is on its way: {left:?}");
        assert!(o.animating(), "frames go on until the window is closed");
    }
    // Copy is no cancelling: nothing of the above is asked of it (the window closes at once).
    let mut o = open_with_frames(None);
    assert_eq!(o.key_down(Key::Enter, false, false), Action::Copy);
    assert!(!o.leaving());
}

/// Leaving, the overlay hears nothing: no key, no button, no wheel, and the pointer stays
/// where it was; asked to leave again, it goes on leaving from where it is.
#[test]
fn a_capture_that_leaves_hears_nothing() {
    for kind in [None, Some(radial::Kind::One), Some(radial::Kind::Two)] {
        let mut o = open_with_frames(kind);
        let (sel, mouse, tool, marks) = (o.sel, o.mouse, o.tool, o.marks.len());
        assert!(o.leave());
        std::thread::sleep(std::time::Duration::from_millis(40));
        o.tick();
        let veil = o.leave_veil();
        assert!(veil < 1.0);
        for k in [Key::Esc, Key::Enter, Key::Delete, Key::Left, Key::Letter(b'A')] {
            assert_eq!(o.key_down(k, false, false), Action::None);
            assert_eq!(o.key_down(k, true, false), Action::None);
        }
        o.mouse_move(300, 300);
        o.lbutton_down(300, 300);
        o.mouse_move(700, 500);
        assert_eq!(o.lbutton_up(700, 500), Action::None);
        assert_eq!(o.rbutton_up(400, 400), Action::None);
        o.mbutton_down(250, 250);
        assert_eq!(o.mbutton_up(400, 400), Action::None);
        o.wheel(true);
        o.type_char('x' as u32);
        assert_eq!((o.sel, o.mouse, o.tool, o.marks.len()), (sel, mouse, tool, marks), "{kind:?}");
        assert!(o.menu.is_none() && o.typing.is_none());
        // (and a second asking starts nothing anew)
        assert!(o.leave());
        assert!(o.leave_veil() <= veil);
    }
}

/// Where nothing moves, nothing leaves: a window that gives no frames (and so one that was
/// asked for less motion) closes at once, as it always did; so does one in a countdown.
#[test]
fn without_frames_a_cancelled_capture_is_gone_at_once() {
    for kind in [None, Some(radial::Kind::One), Some(radial::Kind::Two)] {
        let mut o = overlay_at(1.0);
        o.ring_kind = kind;
        select(&mut o, SEL);
        assert!(!o.animate);
        assert!(!o.leave(), "{kind:?}");
        assert!(!o.leaving() && !o.left() && o.leave_veil() == 1.0);
        // (and it is as it was: the next key is heard)
        assert_eq!(o.key_down(Key::Letter(b'C'), true, false), Action::Copy);
    }
    // (with no area chosen there is only the dimming to lift: it leaves all the same)
    let mut o = overlay_at(1.0);
    o.animate = true;
    assert_eq!(o.key_down(Key::Esc, false, false), Action::Close);
    assert!(o.leave() && o.leaving());
}

/// How long a frame of leaving takes on a 4K screen at 200 %, with each kind of menu at 100
/// and 150 % menu size, drawn as the window draws it (only what changed): under 8.3 ms.
/// (`cargo test --release exit_frame_time -- --ignored --nocapture`)
#[test]
#[ignore]
fn exit_frame_time() {
    let (w, h) = (3840, 2160);
    for size in [1.0f32, 1.5] {
        for kind in [None, Some(radial::Kind::One), Some(radial::Kind::Two)] {
            let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() };
            let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
            o.look.size = size;
            o.ring_kind = kind;
            o.animate = true;
            let mut frame = vec![0u8; (w * h * 4) as usize];
            let mut best = vec![f64::MAX; 40];
            for _ in 0..5 {
                o.leaving = None;
                o.ring = None;
                o.sel = None;
                select(&mut o, R { l: 600, t: 400, r: 2000, b: 1300 });
                if kind.is_some() && o.ring.is_none() {
                    o.rbutton_up(1800, 1100);
                }
                o.compose(&mut frame, o.bounds());
                std::thread::sleep(std::time::Duration::from_millis(600));
                o.tick();
                o.update_frame(&mut frame);
                o.take_inval();
                assert!(o.leave());
                let mut k = 0;
                while !o.left() {
                    o.tick();
                    let t0 = std::time::Instant::now();
                    o.update_frame(&mut frame);
                    let t = t0.elapsed().as_secs_f64() * 1000.0;
                    if k < best.len() {
                        best[k] = best[k].min(t);
                    }
                    k += 1;
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            }
            let seen: Vec<f64> = best.into_iter().filter(|t| *t < f64::MAX).collect();
            eprintln!("{kind:?} at {size}: {} frames, worst {:.1} ms; {:?}", seen.len(), seen.iter().cloned().fold(0.0, f64::max), seen.iter().map(|t| (t * 10.0).round() / 10.0).collect::<Vec<_>>());
        }
    }
}

// ---------------------------------------------------------------- from one tool's options to the next

/// On the ring with tools, the pointer going from one tool to the next with a tool's options
/// open: the band of options stays open and the commands stay stepped out the whole way (the
/// ring does not shrink and grow at every tool), the options become those of the tool
/// pointed at, at once, and a command or the middle afterwards leaves them as they are.
#[test]
fn across_the_tools_the_band_of_options_stays_open() {
    for kind in [radial::Kind::One, radial::Kind::Two] {
        let mut o = open_with_frames(Some(kind));
        let at = |o: &Overlay, k: usize| {
            let r = o.ring.as_ref().unwrap();
            polar(o, r.tool_angle(k), if kind == radial::Kind::One { 69.0 } else { 160.0 })
        };
        let rest = |o: &mut Overlay, ms: u64, mut each: Box<dyn FnMut(&Overlay)>| {
            for _ in 0..ms / 10 {
                std::thread::sleep(std::time::Duration::from_millis(10));
                o.tick();
                each(o);
            }
        };
        if kind == radial::Kind::Two {
            // (the compact ring's tools stand on an arc beside "Mark up")
            let p = act_at(&o, radial::MARKUP);
            glide_to(&mut o, p);
            rest(&mut o, 400, Box::new(|_| {}));
        }
        let p = at(&o, 0);
        glide_to(&mut o, p);
        rest(&mut o, 700, Box::new(|_| {}));
        let r = o.ring.as_ref().unwrap();
        assert_eq!(r.opts.as_ref().and_then(|x| x.parent), Some(0), "{kind:?}: the Arrow's options are open");
        let reach = o.ring_reach().unwrap();
        let (inner, _, _) = r.radii_now();
        // across the tools, a moment on each: at every frame the band is open and the ring as wide
        for k in [1usize, 2, 3, 4, 3, 1] {
            let p = at(&o, k);
            glide_to(&mut o, p);
            let r = o.ring.as_ref().unwrap();
            assert_eq!(r.hover, Some(radial::Slot::Tool(k)), "{kind:?}");
            assert_eq!(r.opts.as_ref().and_then(|x| x.parent), Some(k), "{kind:?}: its options at once, tool {k}");
            rest(
                &mut o,
                120,
                Box::new(move |o| {
                    let r = o.ring.as_ref().unwrap();
                    assert!(r.opts.is_some(), "{kind:?}: the band stays open at tool {k}");
                    assert_eq!(o.ring_reach().unwrap(), reach, "{kind:?}: the ring stays as wide at tool {k}");
                    let (a0, open, folding) = r.radii_now();
                    assert_eq!(a0, inner, "{kind:?}: the commands stay where they are at tool {k}");
                    assert!(open.is_some() && folding.is_none(), "{kind:?}: one band, open, at tool {k}");
                }),
            );
        }
        // (a quick sweep, no rest at all between the tools)
        for k in [2usize, 3, 4, 5, 6] {
            let p = at(&o, k);
            glide_to(&mut o, p);
            o.tick();
            assert!(o.ring.as_ref().unwrap().opts.is_some());
            assert_eq!(o.ring_reach().unwrap(), reach, "{kind:?}");
        }
        rest(&mut o, 300, Box::new(|_| {}));
        let r = o.ring.as_ref().unwrap();
        assert_eq!(r.opts.as_ref().and_then(|x| x.parent), Some(6));
        // the choices under the pointer are the new tool's: a click on its first one takes it
        let seg = r.opts.as_ref().unwrap().segs[0];
        assert_eq!(seg.0, Btn::Var(0));
        let p = polar(&o, (seg.1 + seg.2) / 2.0, r.opts_mid().unwrap());
        glide_to(&mut o, p);
        assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Opt(0)), "{kind:?}");
    }
}

/// The lit tile is kept and put back while nothing about it changes: the frame with it put
/// back is, to the last pixel, the frame with everything drawn afresh.
#[test]
fn a_lit_tile_put_back_is_the_tile_drawn() {
    // (the theme is everyone's: no test changes it meanwhile)
    let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for kind in [radial::Kind::One, radial::Kind::Two] {
        let mut o = ring_ov(kind);
        let p = act_at(&o, Btn::Save);
        glide_to(&mut o, p);
        assert!(matches!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Act(_))));
        let mut f = vec![0u8; (SW * SH * 4) as usize];
        o.compose(&mut f, SCREEN);
        o.compose(&mut f, SCREEN);
        o.compose(&mut f, SCREEN);
        o.ring.as_ref().unwrap().forget_kept();
        let fresh = frame(&o);
        assert!(f == fresh, "{kind:?}");
    }
}

/// The ring's box grows with what opens on it and stays so while the ring is open: once a
/// tool's options have folded away again, the ring is drawn as it was before they opened, to
/// within a trace of its glass (the blurred picture under it is that of the larger box), and
/// nothing of the options is left behind.
#[test]
fn after_a_fold_the_ring_is_as_it_was_before() {
    // (the theme is everyone's: no test changes it meanwhile)
    let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // (the ring with tools: Esc shuts its options and leaves the ring open)
    for kind in [radial::Kind::One] {
        let mut o = ring_ov(kind);
        let p = act_at(&o, Btn::Save);
        glide_to(&mut o, p);
        let (before, small) = (frame(&o), o.ring_extent().unwrap());
        // a tool's options open (without frames: at once) and shut again
        o.tool = Tool::Arrow;
        let (x, y) = o.ring.as_ref().map(|r| (r.cx, r.cy)).unwrap();
        o.ring = None;
        o.reopen_ring(x, y);
        assert!(o.ring.as_ref().unwrap().opts.is_some(), "{kind:?}");
        // (straight onto the options: across the commands, which stand outside them, they
        // would fold away)
        o.mouse_move(p.0, p.1);
        assert!(o.ring.as_ref().unwrap().opts.is_some(), "{kind:?}");
        let _ = frame(&o);
        let large = o.ring_extent().unwrap();
        assert!(large.w() > small.w());
        o.key_down(Key::Esc, false, false);
        o.tool = Tool::None;
        glide_to(&mut o, (p.0 + 1, p.1));
        glide_to(&mut o, p);
        o.tick();
        let r = o.ring.as_ref().expect("the ring is still open");
        assert!(r.opts.is_none(), "{kind:?}");
        assert_eq!(o.ring_extent().unwrap(), large, "{kind:?}: the box stays");
        let after = frame(&o);
        let worst = before.iter().zip(&after).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
        let n = differing(&before, &after);
        // (a few of 255 in each theme; some tests go through the themes meanwhile)
        assert!(worst <= 12, "{kind:?}: {n} pixels differ, by {worst} at the most");
    }
}


// ---------------------------------------------------------------- the round menus, refined

/// Moves the pointer round the ring's middle, `d` units out, from `a0` the short way to `a1`
/// (degrees), two degrees a step: along a band, as a hand goes from one tool to the next.
fn sweep(o: &mut Overlay, d: f32, a0: f32, a1: f32) {
    let by = (a1 - a0 + 540.0).rem_euclid(360.0) - 180.0;
    let n = (by.abs() / 2.0).ceil().max(1.0) as i32;
    for k in 1..=n {
        let p = polar(o, a0 + by * k as f32 / n as f32, d);
        o.mouse_move(p.0, p.1);
    }
}

/// Frames for `ms`, each looked at by `each`.
fn frames_for(o: &mut Overlay, ms: u64, mut each: impl FnMut(&Overlay)) {
    for _ in 0..ms / 10 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        o.tick();
        each(o);
    }
}

/// How far apart two angles are (degrees, the short way).
fn degrees_apart(a: f32, b: f32) -> f32 {
    ((b - a + 540.0).rem_euclid(360.0) - 180.0).abs()
}

/// What stands open on the ring took the place of `old` (an arc, from and to): it begins as
/// that arc where that arc was, and from there its middle only ever comes nearer its own
/// place, the short way, while the band stays open and the ring as it is. `what` names it.
fn follows_from(o: &mut Overlay, old: (f32, f32), what: &str) {
    let r = o.ring.as_ref().unwrap();
    let first = r.arc_now().unwrap_or_else(|| panic!("{what}: nothing is open"));
    assert!(degrees_apart((old.0 + old.1) / 2.0, (first.0 + first.1) / 2.0) < 4.0 && ((old.1 - old.0) - (first.1 - first.0)).abs() < 5.0, "{what}: it begins where the last one was: {old:?}, {first:?}");
    let own = r.opts.as_ref().map(|x| x.mid).unwrap();
    assert!(degrees_apart((old.0 + old.1) / 2.0, own) < 180.0);
    let (reach, inner) = (o.ring_reach().unwrap(), r.radii_now().0);
    let mut gap = degrees_apart((first.0 + first.1) / 2.0, own);
    let what = what.to_string();
    frames_for(o, 180, |o| {
        let r = o.ring.as_ref().unwrap();
        let (a0, open, folding) = r.radii_now();
        assert!(r.opts.is_some() && open.is_some() && folding.is_none(), "{what}: one band, open");
        assert_eq!((o.ring_reach().unwrap(), a0), (reach, inner), "{what}: the ring stays as it is");
        let now = r.arc_now().unwrap();
        let g = degrees_apart((now.0 + now.1) / 2.0, own);
        assert!(g <= gap + 0.6, "{what}: its arc only comes nearer: {g} after {gap}");
        gap = g;
    });
    assert!(gap < 1.0, "{what}: it is in its own place: {gap}");
}

/// Every tool takes the band of options over from the tool before it and from the tool after
/// it alike, wherever on the band of tools the pointer goes along (its inner half, its
/// middle, its outer half): the band stays open, and the new options begin as the arc of the
/// old ones and move over from there, the short way. On the outer half, where the pointer
/// may be on its way out to the open options, a tool takes over once the pointer stays on it
/// (it used to take over only beyond the reach of the open options: with wide options before
/// it and narrow ones after it, Blur took over only from the tool after it). And from the
/// last tool of the ring with tools to the first the arc no longer goes all the way round.
fn every_tool_takes_over_from_both_sides(kind: radial::Kind) {
    let mut o = open_with_frames(Some(kind));
    let one = kind == radial::Kind::One;
    if !one {
        let p = act_at(&o, radial::MARKUP);
        glide_to(&mut o, p);
        frames_for(&mut o, 400, |_| {});
    }
    let order: &[usize] = if one { &[1, 2, 3, 4, 5, 6, 0, 1, 0, 6, 5, 4, 3, 2, 1, 0] } else { &[1, 2, 3, 4, 5, 6, 5, 4, 3, 2, 1, 0] };
    let mut seen = [[false; 2]; 7];
    for (d, inner) in if one { [(58.0, true), (69.0, true), (80.0, false)] } else { [(148.0, true), (160.0, true), (172.0, false)] } {
        let p = polar(&o, o.ring.as_ref().unwrap().tool_angle(0), d);
        glide_to(&mut o, p);
        frames_for(&mut o, 750, |_| {});
        assert_eq!(o.ring.as_ref().unwrap().opts.as_ref().and_then(|x| x.parent), Some(0), "{kind:?}: the Arrow's options are open");
        let mut cur = 0usize;
        for &k in order {
            let what = format!("{kind:?}, {d} units out, from {} to {}", Tool::ALL[cur].name(), Tool::ALL[k].name());
            let r = o.ring.as_ref().unwrap();
            let (from, to, old) = (r.tool_angle(cur), r.tool_angle(k), r.arc_now().unwrap());
            sweep(&mut o, d, from, to);
            let parent = |o: &Overlay| o.ring.as_ref().unwrap().opts.as_ref().and_then(|x| x.parent);
            if inner {
                assert_eq!(parent(&o), Some(k), "{what}: at once");
            }
            let t0 = std::time::Instant::now();
            while parent(&o) != Some(k) {
                assert!(t0.elapsed().as_secs_f32() < 0.3, "{what}: it never took over");
                assert_eq!(parent(&o), Some(cur), "{what}: one or the other");
                std::thread::sleep(std::time::Duration::from_millis(4));
                o.tick();
            }
            assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Tool(k)), "{what}");
            follows_from(&mut o, old, &what);
            seen[k][(((to - from + 540.0).rem_euclid(360.0) - 180.0) > 0.0) as usize] = true;
            cur = k;
        }
    }
    // (each from both sides: but the two at the ends of the compact ring's arc)
    for (k, s) in seen.iter().enumerate() {
        assert!((s[0] || (!one && k == 6)) && (s[1] || (!one && k == 0)), "{kind:?}: {} from both sides", Tool::ALL[k].name());
    }
}

#[test]
fn on_the_ring_with_tools_every_tool_takes_the_options_over_from_both_sides() {
    every_tool_takes_over_from_both_sides(radial::Kind::One);
}

#[test]
fn on_the_compact_ring_every_tool_takes_the_options_over_from_both_sides() {
    every_tool_takes_over_from_both_sides(radial::Kind::Two);
}

/// From a tool steeply out to one of its own options, across the corner of the tool beside
/// it, nothing changes: the options are still that tool's when the pointer is on them.
#[test]
fn on_the_way_out_to_its_options_a_tool_keeps_them() {
    for (kind, d, out, by) in [(radial::Kind::One, 69.0, 117.0, 34.0), (radial::Kind::Two, 160.0, 208.0, 13.0)] {
        let mut o = open_with_frames(Some(kind));
        if kind == radial::Kind::Two {
            let p = act_at(&o, radial::MARKUP);
            glide_to(&mut o, p);
            frames_for(&mut o, 400, |_| {});
        }
        let a = o.ring.as_ref().unwrap().tool_angle(2);
        let p = polar(&o, a, d);
        glide_to(&mut o, p);
        frames_for(&mut o, 600, |_| {});
        let q = polar(&o, a + by, out);
        for k in 1..=24 {
            o.mouse_move(p.0 + (q.0 - p.0) * k / 24, p.1 + (q.1 - p.1) * k / 24);
            std::thread::sleep(std::time::Duration::from_millis(6));
            o.tick();
            assert_eq!(o.ring.as_ref().unwrap().opts.as_ref().and_then(|x| x.parent), Some(2), "{kind:?}: step {k}");
        }
        assert!(matches!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Opt(_))), "{kind:?}");
    }
}

/// The five commands that open a band of choices (Whole page, Backdrop, Delay capture,
/// Record, GIF) stand side by side on both rings, and from one to the next the band stays
/// open: the choices become those of the command pointed at, from either side, their arc
/// moving over from the last one's, and the commands of the ring with tools stay stepped
/// out. From a command without choices a band opens where its command is.
#[test]
fn from_one_command_with_choices_to_the_next_the_band_stays_open() {
    use radial::Arc;
    for kind in [radial::Kind::One, radial::Kind::Two] {
        let mut o = open_with_frames(Some(kind));
        let one = kind == radial::Kind::One;
        let acts = o.ring.as_ref().unwrap().acts.clone();
        let cmds: Vec<Btn> = [Btn::Scroll, Btn::Backdrop, Btn::Delay, Btn::Record, Btn::Gif].into_iter().filter(|b| chipped(*b)).collect();
        if cmds.len() < 2 {
            continue;
        }
        let first = acts.iter().position(|b| *b == cmds[0]).unwrap();
        assert_eq!(acts[first..first + cmds.len()], cmds[..], "{kind:?}: side by side");
        let ang = |o: &Overlay, b: Btn| o.ring.as_ref().unwrap().act_angle(acts.iter().position(|x| *x == b).unwrap());
        let sec = 360.0 / acts.len() as f32;
        // from nothing open: after a rest, at its own command
        let opens_at_its_command = |o: &mut Overlay, b: Btn| {
            frames_for(o, 600, |_| {});
            let r = o.ring.as_ref().unwrap();
            assert_eq!(r.arc(), Arc::Chips(b), "{kind:?}");
            let x = r.opts.as_ref().unwrap();
            assert!(degrees_apart(ang(o, b), x.from) <= sec / 2.0 + 0.5 && degrees_apart(ang(o, b), x.segs[0].1) <= sec + 1.0, "{kind:?}: {b:?} opens at its command");
        };
        let p = act_at_mid(&o, cmds[0]);
        glide_to(&mut o, p);
        opens_at_its_command(&mut o, cmds[0]);
        let n = cmds.len();
        let order: Vec<usize> = (1..n).chain((0..n - 1).rev()).collect();
        for (k, off) in [-9.0f32, 0.0, 13.0].into_iter().enumerate() {
            // (where the commands stand now: stepped out on the ring with tools)
            let d = o.ring.as_ref().unwrap().act_mid() + off;
            let p = polar(&o, ang(&o, cmds[0]), d);
            o.mouse_move(p.0, p.1);
            frames_for(&mut o, 300, |_| {});
            assert_eq!(o.ring.as_ref().unwrap().arc(), Arc::Chips(cmds[0]), "{kind:?}, round {k}");
            let mut cur = 0usize;
            for &j in &order {
                let what = format!("{kind:?}, {d} units out, from {:?} to {:?}", cmds[cur], cmds[j]);
                let old = o.ring.as_ref().unwrap().arc_now().unwrap();
                let (from, to) = (ang(&o, cmds[cur]), ang(&o, cmds[j]));
                sweep(&mut o, d, from, to);
                // (on the outer edge of the compact ring's commands the pointer may be on
                // its way out to a choice: there a command takes over once it stays)
                if one || off <= 0.0 {
                    assert_eq!(o.ring.as_ref().unwrap().arc(), Arc::Chips(cmds[j]), "{what}: at once");
                }
                let t0 = std::time::Instant::now();
                while o.ring.as_ref().unwrap().arc() != Arc::Chips(cmds[j]) {
                    assert!(t0.elapsed().as_secs_f32() < 0.3, "{what}: it never took over");
                    assert_eq!(o.ring.as_ref().unwrap().arc(), Arc::Chips(cmds[cur]), "{what}: one or the other");
                    std::thread::sleep(std::time::Duration::from_millis(4));
                    o.tick();
                }
                follows_from(&mut o, old, &what);
                cur = j;
            }
        }
        // from Close, which has no choices, to GIF beside it: a band of its own, after a rest
        if let (Some(i), true) = (acts.iter().position(|b| *b == Btn::Close), cmds.contains(&Btn::Gif)) {
            let c = polar(&o, o.ring.as_ref().unwrap().act_angle(i), o.ring.as_ref().unwrap().act_mid());
            o.mouse_move(c.0, c.1);
            o.mouse_move(c.0 + 1, c.1);
            assert_eq!(o.ring.as_ref().unwrap().arc(), Arc::None, "{kind:?}: Close has none, and they go");
            frames_for(&mut o, 500, |_| {});
            let p = act_at_mid(&o, Btn::Gif);
            glide_to(&mut o, p);
            opens_at_its_command(&mut o, Btn::Gif);
        }
    }
}

/// The band does not carry over from the tools to the commands on the ring with tools: out
/// on a command, a tool's options stay for a moment, then fold away, and the commands step
/// back in once the pointer no longer lies on the part of them that is further out (they
/// never step back from under it); a band opens there again only for a command with choices
/// of its own. And from such a command back to a tool, its choices go at once.
#[test]
fn the_band_of_options_does_not_carry_over_from_the_tools_to_the_commands() {
    use radial::Arc;
    let mut o = open_with_frames(Some(radial::Kind::One));
    let rest_inner = o.ring.as_ref().unwrap().radii_now().0;
    let tool = polar(&o, o.ring.as_ref().unwrap().tool_angle(2), 69.0);
    glide_to(&mut o, tool);
    frames_for(&mut o, 700, |_| {});
    let r = o.ring.as_ref().unwrap();
    assert_eq!(r.opts.as_ref().and_then(|x| x.parent), Some(2));
    let out_inner = r.radii_now().0;
    assert!(out_inner > rest_inner + 30.0);
    // out to Save, where it stands now
    let p = act_at_mid(&o, Btn::Save);
    o.mouse_move(p.0, p.1);
    let r = o.ring.as_ref().unwrap();
    assert!(matches!(r.hover, Some(radial::Slot::Act(_))) && r.opts.is_some(), "they stay for a moment");
    // (judged by the clock: fifteen sleeps of 10 ms and the frames between them can take longer
    // than the 0.2 s they stay, on a Mac they did)
    let t0 = std::time::Instant::now();
    frames_for(&mut o, 150, |o| {
        if t0.elapsed().as_millis() < 150 {
            assert!(o.ring.as_ref().unwrap().opts.is_some(), "for a fifth of a second");
        }
    });
    frames_for(&mut o, 450, |_| {});
    let r = o.ring.as_ref().unwrap();
    assert!(r.opts.is_none() && r.radii_now().2.is_none(), "then they have folded away");
    assert_eq!(r.radii_now().0, out_inner, "the commands stay under the pointer");
    assert!(o.on_ring(p.0, p.1));
    // further in, where Save rests, they step back
    let q = polar(&o, o.ring.as_ref().unwrap().act_angle(1), rest_inner + 20.0);
    o.mouse_move(q.0, q.1);
    frames_for(&mut o, 450, |_| {});
    let r = o.ring.as_ref().unwrap();
    assert_eq!((r.radii_now().0, r.hover), (rest_inner, Some(radial::Slot::Act(1))), "the commands are back in, Save under the pointer");
    assert!(r.opts.is_none(), "and no band opens for a command without choices");
    if !DELAYS {
        return;
    }
    // straight from a tool's options to Delay capture: its seconds take the band
    glide_to(&mut o, tool);
    frames_for(&mut o, 700, |_| {});
    assert_eq!(o.ring.as_ref().unwrap().arc(), Arc::Tools);
    let p = act_at_mid(&o, Btn::Delay);
    o.mouse_move(p.0, p.1);
    frames_for(&mut o, 800, |_| {});
    assert_eq!(o.ring.as_ref().unwrap().arc(), Arc::Chips(Btn::Delay));
    // and back on a tool they go at once; the tool's own open after the usual rest
    o.mouse_move(tool.0, tool.1);
    let r = o.ring.as_ref().unwrap();
    assert!(r.hover == Some(radial::Slot::Tool(2)) && r.opts.is_none(), "the seconds do not stay for a tool");
    frames_for(&mut o, 700, |_| {});
    assert_eq!(o.ring.as_ref().unwrap().opts.as_ref().and_then(|x| x.parent), Some(2));
}

/// The pixels of a frame within `half` of (x, y) that are the red of the "now" dot, their
/// middle, and how many are the pink of the icons of the three in red.
fn now_dot(f: &[u8], at: (i32, i32), half: i32) -> (usize, f32, f32, usize) {
    let (mut n, mut sx, mut sy, mut pink) = (0usize, 0.0f32, 0.0f32, 0usize);
    for y in at.1 - half..=at.1 + half {
        for x in at.0 - half..=at.0 + half {
            let i = ((y * SW + x) * 4) as usize;
            let (b, g, r) = (f[i] as i32, f[i + 1] as i32, f[i + 2] as i32);
            if r > 235 && (55..90).contains(&g) && (45..80).contains(&b) {
                n += 1;
                sx += x as f32;
                sy += y as f32;
            } else if r > 225 && (95..125).contains(&g) && (115..145).contains(&b) {
                pink += 1;
            }
        }
    }
    (n, sx / n.max(1) as f32, sy / n.max(1) as f32, pink)
}

/// "Now" is one mark under Delay capture, Record and GIF on both rings: a solid red dot in
/// the middle of its chip, the same under all three, with no icon of its command and no
/// word. The chip is as wide as it was, the seconds after it keep their stopwatch and their
/// number, and its name and what the middle says of it are as they were.
#[test]
fn now_is_a_red_dot_in_the_middle_of_its_chip() {
    if !DELAYS {
        return;
    }
    let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (before, mut last) = (theme(), Ok(()));
    for _ in 0..6 {
        set_theme(0);
        last = (|| {
            for kind in [radial::Kind::One, radial::Kind::Two] {
                for scale in [1.0f32, 2.0] {
                    let mut sizes = Vec::new();
                    for cmd in [Btn::Delay, Btn::Record, Btn::Gif] {
                        let shot = Shot { x: 0, y: 0, w: SW, h: SH, px: vec![128; (SW * SH * 4) as usize] };
                        let mut o = Overlay::new(shot, scale, false, None, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
                        o.ring_kind = Some(kind);
                        select(&mut o, R { l: 300, t: 150, r: 800, b: 500 });
                        let p = act_at_mid(&o, cmd);
                        glide_to(&mut o, p);
                        o.tick();
                        // (the pointer on its command, where that stands now)
                        let p = act_at_mid(&o, cmd);
                        o.mouse_move(p.0, p.1);
                        let r = o.ring.as_ref().unwrap();
                        let x = r.opts.clone().ok_or("no seconds")?;
                        if x.segs[0].0 != Btn::Now || !matches!(r.hover, Some(radial::Slot::Act(_))) {
                            return Err("now is not the first, or the pointer is not on the command");
                        }
                        let rm = r.opts_mid().unwrap();
                        if ((x.segs[0].2 - x.segs[0].1) - (chip_units(Btn::Now) / rm).to_degrees()).abs() > 0.01 {
                            return Err("the chip is not as wide as it was");
                        }
                        let at = polar(&o, (x.segs[0].1 + x.segs[0].2) / 2.0, rm);
                        let half = (13.0 * o.ui()) as i32;
                        let f = frame(&o);
                        if theme() != 0 {
                            return Err("the theme changed meanwhile");
                        }
                        let (n, cx, cy, pink) = now_dot(&f, at, half);
                        let full = std::f32::consts::PI * (6.0 * o.ui()).powi(2);
                        if (n as f32) < full * 0.8 || n as f32 > full * 1.1 {
                            eprintln!("{kind:?} {cmd:?} at {scale}: {n} of {full}");
                            return Err("the dot is not a whole dot of six units");
                        }
                        if (cx - at.0 as f32).abs() > 1.0 || (cy - at.1 as f32).abs() > 1.0 {
                            return Err("the dot is not in the middle of its chip");
                        }
                        if pink > 0 {
                            return Err("an icon is drawn with the dot");
                        }
                        // (the seconds beside it keep their stopwatch, in the icons' pink)
                        let next = polar(&o, (x.segs[1].1 + x.segs[1].2) / 2.0, rm);
                        if now_dot(&f, next, half).3 == 0 || now_dot(&f, next, half).0 > 0 {
                            return Err("the seconds are not as they were");
                        }
                        sizes.push(n as i32);
                        if o.tip(Btn::Now) != if cmd == Btn::Delay { NOW_RETAKE } else { NOW_START } {
                            return Err("its name");
                        }
                    }
                    // (the same dot under all three: but for the pixels on its edge)
                    if sizes.iter().max().unwrap() - sizes.iter().min().unwrap() > (sizes[0] / 8).max(6) {
                        return Err("not the same dot under all three");
                    }
                }
            }
            Ok(())
        })();
        if last.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    set_theme(before);
    last.unwrap();
}

/// Pointed at, the dot of "now" breathes: frames go on for as long as the pointer is on it,
/// a glow round the dot swells and fades about once a second, and it is gone when the
/// pointer leaves. Where nothing moves (no frames; less motion asked for) there is no glow.
#[test]
fn the_dot_of_now_breathes_only_while_it_is_pointed_at() {
    if !DELAYS {
        return;
    }
    // (the theme is everyone's: what was seen while another test changed it is looked at
    // again)
    for kind in [radial::Kind::One, radial::Kind::Two] {
        for frames in [true, false] {
            let mut last = Ok(());
            for _ in 0..8 {
                last = now_breathes(kind, frames);
                if last.is_ok() {
                    break;
                }
            }
            last.unwrap();
        }
    }
}

fn now_breathes(kind: radial::Kind, frames: bool) -> Result<(), String> {
    let th = theme();
    let shot = Shot { x: 0, y: 0, w: SW, h: SH, px: vec![128; (SW * SH * 4) as usize] };
    let mut o = Overlay::new(shot, 1.0, false, None, Vec::new(), vec![SCREEN], COLORS[0], 5.0);
    o.ring_kind = Some(kind);
    o.animate = frames;
    select(&mut o, SEL);
    frames_for(&mut o, 560, |_| {});
    let p = act_at_mid(&o, Btn::Record);
    glide_to(&mut o, p);
    frames_for(&mut o, 900, |_| {});
    let r = o.ring.as_ref().unwrap();
    let x = r.opts.clone().expect("the seconds");
    let at = polar(&o, (x.segs[0].1 + x.segs[0].2) / 2.0, r.opts_mid().unwrap());
    o.mouse_move(at.0, at.1);
    assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Opt(0)), "{kind:?}");
    // (how much light there is round the dot: the red of the pixels near it)
    let light = |o: &Overlay| {
        let f = frame(o);
        let mut sum = 0i64;
        for y in at.1 - 11..=at.1 + 11 {
            for x in at.0 - 11..=at.0 + 11 {
                let d = (((x - at.0).pow(2) + (y - at.1).pow(2)) as f32).sqrt();
                if d > 7.5 && d < 11.0 {
                    sum += f[((y * SW + x) * 4 + 2) as usize] as i64;
                }
            }
        }
        sum
    };
    frames_for(&mut o, 250, |_| {});
    let mut seen = Vec::new();
    // (by the clock, not by the count: on a slow machine 24 looks of 50 ms take much longer)
    let start = std::time::Instant::now();
    for _ in 0..24 {
        seen.push(light(&o));
        assert_eq!(o.animating(), frames, "{kind:?}: frames go on while it breathes, and only then");
        std::thread::sleep(std::time::Duration::from_millis(50));
        o.tick();
    }
    let secs = start.elapsed().as_secs_f32();
    let (lo, hi) = (*seen.iter().min().unwrap(), *seen.iter().max().unwrap());
    // (about once a second: it turns from swelling to fading, or back, about twice a second,
    // not at every frame; counted against the time the looks really took. Looks further apart
    // than a fifth of a second cannot follow it, and only its swing is judged then)
    let turns = seen.windows(3).filter(|w| (w[1] - w[0]).signum() * (w[2] - w[1]).signum() < 0).count();
    let most = (secs * 2.0).ceil() as usize + 2;
    let followed = secs / seen.len() as f32 <= 0.2;
    // off it, on the next chip but one: no glow is left round the dot (it breathes round
    // that chip now), and off the seconds the frames end
    let off = polar(&o, (x.segs[2].1 + x.segs[2].2) / 2.0, o.ring.as_ref().unwrap().opts_mid().unwrap());
    o.mouse_move(off.0, off.1);
    assert_eq!(o.ring.as_ref().unwrap().hover, Some(radial::Slot::Opt(2)));
    frames_for(&mut o, 400, |_| {});
    assert_eq!(o.animating(), frames, "{kind:?}: 5 s breathes now");
    let (a, b) = (light(&o), light(&o));
    let c = act_at_mid(&o, Btn::Copy);
    glide_to(&mut o, c);
    frames_for(&mut o, 700, |_| {});
    assert!(!o.animating(), "{kind:?}: at rest again");
    if theme() != th {
        return Err("the theme changed meanwhile".into());
    }
    if frames && !(hi > lo + 800 && (!followed || (1..=most).contains(&turns))) {
        return Err(format!("{kind:?}: the glow swells and fades about once a second: {turns} turns in {secs:.2} s, {seen:?}"));
    }
    if !frames && lo != hi {
        return Err(format!("{kind:?}: nothing moves: {seen:?}"));
    }
    if a != b || (frames && a >= lo) {
        return Err(format!("{kind:?}: off it, its tile is no longer lit and nothing moves: {a}, {b}, {lo}"));
    }
    Ok(())
}

/// A cancelled capture takes a little longer to leave than it did, about 0.28 s, going slowly
/// at first and then faster (the window shows three quarters at half the time).
#[test]
fn a_cancelled_capture_leaves_in_about_a_quarter_of_a_second() {
    assert!((LEAVE - 0.28).abs() < 1e-6);
    let mut o = open_with_frames(Some(radial::Kind::One));
    // (judged by the clock, not by how long a sleep was meant to be: on a slow machine 140 ms
    // of sleep took twice that. The leaving began between t0 and t1, so at any look its
    // place is between what t1 and t0 say)
    let t0 = std::time::Instant::now();
    assert!(o.leave());
    let t1 = std::time::Instant::now();
    std::thread::sleep(std::time::Duration::from_millis(140));
    let q_least = (t1.elapsed().as_secs_f32() / LEAVE).min(1.0);
    let veil = o.leave_veil();
    let q_most = (t0.elapsed().as_secs_f32() / LEAVE).min(1.0);
    let (hi, lo) = (1.0 - q_least * q_least, 1.0 - q_most * q_most);
    assert!(veil <= hi + 0.02 && veil >= lo - 0.02, "{veil} between {lo} and {hi}");
    // (well before its end it has not left)
    if q_most < 0.9 {
        assert!(!o.left(), "left at {q_most}");
    }
    while t0.elapsed().as_secs_f32() <= LEAVE + 0.01 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    o.tick();
    assert!(o.left() && o.leave_veil() == 0.0);
}

/// How long a frame takes on a 4K screen at 200 % while the band of choices goes from one
/// command to the next (Backdrop, Delay capture, Record, GIF and back) and while the dot of
/// "now" breathes, on both rings at 100 and 150 % menu size, drawn as the window draws it:
/// under 8.3 ms. (`cargo test --release band_frame_time -- --ignored --nocapture`)
#[test]
#[ignore]
fn band_frame_time() {
    let (w, h) = (3840, 2160);
    for size in [1.0f32, 1.5] {
        for kind in [radial::Kind::One, radial::Kind::Two] {
            let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() };
            let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
            o.look.size = size;
            o.ring_kind = Some(kind);
            o.animate = true;
            select(&mut o, R { l: 600, t: 400, r: 2000, b: 1300 });
            let mut frame = vec![0u8; (w * h * 4) as usize];
            o.compose(&mut frame, o.bounds());
            let mut times = Vec::new();
            let mut run = |o: &mut Overlay, ms: u64, times: &mut Vec<f64>| {
                let t0 = std::time::Instant::now();
                while t0.elapsed().as_millis() < ms as u128 {
                    o.tick();
                    let t = std::time::Instant::now();
                    o.update_frame(&mut frame);
                    times.push(t.elapsed().as_secs_f64() * 1000.0);
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            };
            run(&mut o, 700, &mut Vec::new());
            let cmds: Vec<Btn> = [Btn::Backdrop, Btn::Delay, Btn::Record, Btn::Gif].into_iter().filter(|b| chipped(*b)).collect();
            let p = act_at_mid(&o, cmds[0]);
            o.mouse_move(p.0, p.1);
            run(&mut o, 800, &mut Vec::new());
            for b in cmds.iter().skip(1).chain(cmds.iter().rev().skip(1)) {
                let p = act_at_mid(&o, *b);
                o.mouse_move(p.0, p.1);
                run(&mut o, 220, &mut times);
            }
            times.sort_by(|a, b| a.total_cmp(b));
            eprintln!("{kind:?} at {size}: from one command's choices to the next: {} frames, median {:.1} ms, 90th {:.1} ms, worst {:.1} ms", times.len(), times[times.len() / 2], times[times.len() * 9 / 10], times[times.len() - 1]);
            if cmds.contains(&Btn::Record) {
                let p = act_at_mid(&o, Btn::Record);
                o.mouse_move(p.0, p.1);
                run(&mut o, 300, &mut Vec::new());
            }
            // (and the glow round 5 s, as round the dot)
            for j in [0usize, 2] {
                if let Some(x) = o.ring.as_ref().and_then(|r| r.opts.clone()).filter(|x| x.segs[0].0 == Btn::Now) {
                    let at = polar(&o, (x.segs[j].1 + x.segs[j].2) / 2.0, o.ring.as_ref().unwrap().opts_mid().unwrap());
                    o.mouse_move(at.0, at.1);
                    run(&mut o, 300, &mut Vec::new());
                    let mut times = Vec::new();
                    run(&mut o, 1100, &mut times);
                    times.sort_by(|a, b| a.total_cmp(b));
                    eprintln!("    {:?} breathing: {} frames, median {:.1} ms, worst {:.1} ms", x.segs[j].0, times.len(), times[times.len() / 2], times[times.len() - 1]);
                }
            }
        }
    }
}

// ---------------------------------------------------------------- the calm band, without a tremble

/// A frame of the red commands' chips as drawn (`radial::CHIPS_DRAWN`): each with its middle,
/// size and how much it shows, and whose chips stand open then.
type ChipFrame = (Option<Btn>, Vec<(Btn, f32, f32, f32, f32, bool)>, f32);

/// Opens the ring of `kind` at `scale`, menu size `size`, graduated sizes `grad`, on a screen
/// large enough for it, rests on Delay capture till its seconds are open, then sweeps the
/// pointer along the commands' middle to Record, to GIF and back, at about 60 frames a
/// second, resting a moment on each, and gives every frame's chips.
fn red_chips_film(kind: radial::Kind, scale: f32, size: f32, grad: bool) -> (Overlay, Vec<ChipFrame>) {
    let (w, h) = ((SW as f32 * scale) as i32, (SH as f32 * scale) as i32);
    let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() };
    let mut o = Overlay::new(shot, scale, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
    o.animate = true;
    o.look.size = size;
    o.look.grad = grad;
    o.ring_kind = Some(kind);
    let k = |v: i32| (v as f32 * scale) as i32;
    select(&mut o, R { l: k(SEL.l), t: k(SEL.t), r: k(SEL.r), b: k(SEL.b) });
    std::thread::sleep(std::time::Duration::from_millis(560));
    o.tick();
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let p = act_at_mid(&o, Btn::Delay);
    glide_to(&mut o, p);
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(16));
        o.tick();
    }
    assert_eq!(o.ring.as_ref().unwrap().arc(), radial::Arc::Chips(Btn::Delay), "{kind:?}: the seconds are open");
    let ang = |o: &Overlay, b: Btn| {
        let r = o.ring.as_ref().unwrap();
        r.act_angle(r.acts.iter().position(|x| *x == b).unwrap())
    };
    let mut film = Vec::new();
    let mut words: std::collections::HashMap<String, [f32; 2]> = std::collections::HashMap::new();
    let t0 = std::time::Instant::now();
    let mut n = 0u32;
    let mut frame_at = |o: &mut Overlay, film: &mut Vec<ChipFrame>, to: Option<(i32, i32)>| {
        n += 1;
        let due = std::time::Duration::from_micros(16_667 * n as u64);
        if let Some(d) = due.checked_sub(t0.elapsed()) {
            std::thread::sleep(d);
        }
        if let Some(p) = to {
            o.mouse_move(p.0, p.1);
        }
        o.tick();
        radial::CHIPS_DRAWN.with(|d| d.borrow_mut().clear());
        radial::WORDS_DRAWN.with(|d| d.borrow_mut().clear());
        o.compose(&mut buf, o.bounds());
        let cmd = o.ring.as_ref().unwrap().opts.as_ref().and_then(|x| x.cmd);
        let mid = radial::ARC_DRAWN.with(|d| d.get());
        film.push((cmd, radial::CHIPS_DRAWN.with(|d| d.borrow_mut().drain(..).collect()), mid));
        // (each icon where its word is, wherever the word's whole pixels fall)
        radial::WORDS_DRAWN.with(|d| {
            for (b, ix, iy, wx, wy) in d.borrow().iter() {
                let k = [ix - wx, iy - wy];
                let first = *words.entry(format!("{b:?}")).or_insert(k);
                assert!((first[0] - k[0]).abs() < 0.01 && (first[1] - k[1]).abs() < 0.01, "{b:?}: its icon wobbles against its word: {first:?}, then {k:?}");
            }
        });
    };
    for (a, b) in [(Btn::Delay, Btn::Record), (Btn::Record, Btn::Gif), (Btn::Gif, Btn::Record), (Btn::Record, Btn::Delay)] {
        let (a0, a1) = (ang(&o, a), ang(&o, b));
        let d = o.ring.as_ref().unwrap().act_mid();
        // (a hand going from one command to the next: about a fifth of a second, then resting)
        for i in 1..=12 {
            let p = polar(&o, a0 + (a1 - a0) * i as f32 / 12.0, d);
            frame_at(&mut o, &mut film, Some(p));
        }
        for _ in 0..24 {
            frame_at(&mut o, &mut film, None);
        }
        assert_eq!(o.ring.as_ref().unwrap().arc(), radial::Arc::Chips(b), "{kind:?}: {b:?} took the band over");
    }
    (o, film)
}

/// From one red command to the next the band of seconds stays open and only moves over: the
/// "now" dot and the seconds chips never tremble. Every chip is drawn once where it is (never
/// two copies of it a little apart, cross-fading), at its own size and distance from the
/// middle the whole way, its angle only ever going one way at a step no larger than the
/// arc's own, and the chips that stand open never go back and forth between two commands.
/// At 100 % and 200 %, menu sizes 60, 100 and 150 %, graduated sizes on and off, both rings.
#[test]
fn from_one_red_command_to_the_next_the_seconds_do_not_tremble() {
    if !DELAYS {
        return;
    }
    let _cfg = config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for kind in [radial::Kind::One, radial::Kind::Two] {
        for (scale, size, grad) in [(1.0f32, 1.0f32, false), (2.0, 1.0, true), (2.0, 0.6, false), (1.0, 1.5, true), (2.0, 1.5, false), (1.0, 0.6, true)] {
            let what = format!("{kind:?} at {}%, menu {}%, graduated {grad}", scale * 100.0, size * 100.0);
            let (o, film) = red_chips_film(kind, scale, size, grad);
            let r = o.ring.as_ref().unwrap();
            let (cx, cy) = (r.cx as f32, r.cy as f32);
            // (whose chips stand open: in order, never back to one just left)
            let mut seq: Vec<Btn> = Vec::new();
            for (c, _, _) in &film {
                if let Some(c) = c {
                    if seq.last() != Some(c) {
                        seq.push(*c);
                    }
                }
            }
            assert_eq!(seq, vec![Btn::Delay, Btn::Record, Btn::Gif, Btn::Record, Btn::Delay], "{what}: the chips went back and forth");
            // every frame: each chip drawn once, wholly, where (angle, distance) and how large
            let chips = [Btn::Now, Btn::Secs(3), Btn::Secs(5), Btn::Secs(10)];
            let mut at: Vec<Vec<(f32, f32, f32)>> = Vec::new();
            for (f, (_, drawn, _)) in film.iter().enumerate() {
                at.push(chips.iter().map(|b| {
                    let seen: Vec<_> = drawn.iter().filter(|d| d.0 == *b && d.4 > 0.02).collect();
                    assert!(!seen.is_empty(), "{what}, frame {f}: {b:?} is not drawn");
                    // one picture of it, not two a little apart
                    for p in &seen {
                        for q in &seen {
                            assert!((p.1 - q.1).hypot(p.2 - q.2) < 0.25 && (p.3 - q.3).abs() < 0.05, "{what}, frame {f}: {b:?} drawn twice, apart: {seen:?}");
                        }
                    }
                    let al: f32 = seen.iter().map(|d| d.4).sum::<f32>().min(1.0);
                    assert!(al > 0.98, "{what}, frame {f}: {b:?} shows only {al}");
                    let (x, y) = (seen[0].1 - cx, seen[0].2 - cy);
                    (y.atan2(x).to_degrees(), x.hypot(y), seen[0].3)
                }).collect());
            }
            // from one command to the next: each chip goes one way, at the same pace as its
            // arc (no step out of turn), never in or out, never larger or smaller
            let turn = |a: f32, b: f32| (b - a + 540.0).rem_euclid(360.0) - 180.0;
            let starts: Vec<usize> = (1..film.len()).filter(|f| film[*f].0 != film[f - 1].0).chain([film.len()]).collect();
            for w in starts.windows(2) {
                let (f0, f1) = (w[0], w[1]);
                let arc_all: f32 = (f0..f1).map(|f| turn(film[f - 1].2, film[f].2).abs()).sum();
                for (j, b) in chips.iter().enumerate() {
                    let all: f32 = (f0..f1).map(|f| turn(at[f - 1][j].0, at[f][j].0).abs()).sum();
                    let way = turn(at[f0 - 1][j].0, at[f1 - 1][j].0);
                    assert!((all - way.abs()).abs() < 0.05, "{what}, frames {f0}..{f1}: {b:?} went back and forth: {all} for {way}");
                    for f in f0..f1 {
                        let (step, arc) = (turn(at[f - 1][j].0, at[f][j].0).abs(), turn(film[f - 1].2, film[f].2).abs());
                        let pace = if arc_all > 0.01 { arc * all / arc_all } else { 0.0 };
                        assert!((step - pace).abs() < 0.1 + 0.1 * pace, "{what}, frame {f}: {b:?} steps {step} degrees, its arc's pace {pace}");
                        let ((_, d0, s0), (_, d, s)) = (at[f - 1][j], at[f][j]);
                        assert!((d - d0).abs() < 0.3 * scale, "{what}, frame {f}: {b:?} moves {} px in or out", d - d0);
                        assert!((s - s0).abs() < 0.02 * s0, "{what}, frame {f}: {b:?} changes size {s0} to {s}");
                    }
                }
            }
        }
    }
}

/// Pointed at, each of the seconds on the rings has the soft red glow that breathes round the
/// "now" dot: only the one pointed at, anew for each, also reached by the keys; none without
/// motion. It breathes: the pixels round it change from one moment to the next.
#[test]
fn the_seconds_on_the_rings_breathe_as_the_now_dot_does() {
    if !DELAYS {
        return;
    }
    let _cfg = config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for kind in [radial::Kind::One, radial::Kind::Two] {
        let mut o = open_with_frames(Some(kind));
        let p = act_at_mid(&o, Btn::Delay);
        glide_to(&mut o, p);
        frames_for(&mut o, 700, |_| {});
        let x = o.ring.as_ref().unwrap().opts.clone().expect("the seconds are open");
        let rm = o.ring.as_ref().unwrap().opts_mid().unwrap();
        let mut was = None;
        for (j, (b, a0, a1)) in x.segs.iter().enumerate() {
            let at = polar(&o, (a0 + a1) / 2.0, rm);
            glide_to(&mut o, at);
            o.tick();
            let beat = o.ring.as_ref().unwrap().beat();
            assert_eq!(beat.map(|p| p.0), Some(j), "{kind:?}: {b:?} breathes");
            assert!(beat.map(|p| p.1) != was, "{kind:?}: {b:?} breathes from its own moment");
            was = beat.map(|p| p.1);
            if j == 2 {
                // (the pixels round it, now and half a breath later)
                let near = |f: &[u8]| -> Vec<u8> {
                    (at.1 - 30..at.1 + 30).flat_map(|y| (at.0 - 30..at.0 + 30).flat_map(move |x| f[((y * SW + x) * 4) as usize..][..3].to_vec())).collect()
                };
                let f0 = frame(&o);
                frames_for(&mut o, 550, |_| {});
                let f1 = frame(&o);
                assert!(near(&f0) != near(&f1), "{kind:?}: the glow round 5 s does not breathe");
                assert_eq!(o.ring.as_ref().unwrap().beat().map(|p| p.0), Some(j));
            }
        }
        // the keys: the glow goes with them
        o.chips_focus(1);
        assert_eq!(o.ring.as_ref().unwrap().beat().map(|p| p.0), Some(1), "{kind:?}: reached by the keys");
        // without motion: none
        let mut o = open_with_frames(Some(kind));
        o.animate = false;
        let p = act_at_mid(&o, Btn::Delay);
        glide_to(&mut o, p);
        frames_for(&mut o, 700, |_| {});
        let x = o.ring.as_ref().unwrap().opts.clone().expect("the seconds are open");
        let rm = o.ring.as_ref().unwrap().opts_mid().unwrap();
        let at = polar(&o, (x.segs[1].1 + x.segs[1].2) / 2.0, rm);
        glide_to(&mut o, at);
        o.tick();
        assert_eq!(o.ring.as_ref().unwrap().beat(), None, "{kind:?}: no glow without motion");
    }
}

/// The toolbar's row of seconds matches the rings: "now" is the same solid red dot (no camera,
/// film or GIF icon), and the dot and the seconds have the same breathing glow when pointed
/// at or reached by the keys, none without motion. Lying and standing, the row opening below,
/// above and to either side, at 100 % and 200 %.
#[test]
fn the_toolbars_seconds_match_the_rings() {
    if !DELAYS {
        return;
    }
    let _cfg = config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for scale in [1.0f32, 2.0] {
        for side in [Side::Below, Side::Above, Side::Right, Side::Left] {
            let what = format!("{side:?} at {}%", scale * 100.0);
            let (w, h) = ((SW as f32 * scale) as i32, (SH as f32 * scale) as i32);
            let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() };
            let mut o = Overlay::new(shot, scale, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
            o.animate = true;
            o.bar_side = Some(side);
            let k = |v: i32| (v as f32 * scale) as i32;
            select(&mut o, R { l: k(500), t: k(250), r: k(1100), b: k(750) });
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let mut draw = |o: &Overlay| {
                o.compose(&mut buf, o.bounds());
                buf.clone()
            };
            let ticks = |o: &mut Overlay, n: usize| {
                for _ in 0..n {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    o.tick();
                }
            };
            let _ = o.key_down(Key::Letter(b'D'), true, false);
            ticks(&mut o, 30);
            assert_eq!(o.row_cmd, Some(Btn::Delay), "{what}");
            let row = o.row_layout().expect("the row of seconds");
            assert_eq!(row.vertical, matches!(side, Side::Right | Side::Left), "{what}");
            // "now": the red dot, wholly red in its middle (the camera was lines on glass)
            let p = spot(&o, Btn::Now);
            let f = draw(&o);
            let px = f[((p.1 * w + p.0) * 4) as usize..][..3].to_vec();
            assert_eq!(px, vec![(RED & 255) as u8, (RED >> 8 & 255) as u8, (RED >> 16) as u8], "{what}: now is the red dot");
            // pointed at, each breathes from its own moment
            for (j, b) in [Btn::Now, Btn::Secs(3), Btn::Secs(5), Btn::Secs(10)].into_iter().enumerate() {
                let q = spot(&o, b);
                o.mouse_move(q.0, q.1);
                o.mouse_move(q.0 + 1, q.1);
                ticks(&mut o, 12);
                draw(&o);
                assert_eq!(o.row_beat.get().map(|p| p.0), Some(j), "{what}: {b:?} breathes");
                assert!(o.animating(), "{what}: frames come while it breathes");
                if j == 2 {
                    let r = (24.0 * scale) as i32;
                    let near = |f: &[u8]| -> Vec<u8> { (q.1 - r..q.1 + r).flat_map(|y| (q.0 - r * 2..q.0 + r * 2).flat_map(move |x| f[((y * w + x) * 4) as usize..][..3].to_vec())).collect() };
                    let f0 = draw(&o);
                    ticks(&mut o, 55);
                    let f1 = draw(&o);
                    assert!(near(&f0) != near(&f1), "{what}: the glow round 5 s does not breathe");
                }
            }
            // the keys: the one they reach
            o.chips_focus(3);
            draw(&o);
            assert_eq!(o.row_beat.get().map(|p| p.0), Some(3), "{what}: reached by the keys");
            // without motion: none
            o.animate = false;
            draw(&o);
            assert_eq!(o.row_beat.get(), None, "{what}: no glow without motion");
        }
    }
}

/// Frames of the red commands' seconds at 60 a second, on the film's clock, for a filmstrip
/// (run alone: `SKYSHOT_STRIP_DIR=folder cargo test --release calm_band_strip -- --ignored
/// --exact`): on both rings at 200 % the pointer goes from Delay capture to Record to GIF,
/// then rests on 5 s; on the toolbar it rests on "now", then on 5 s. Made-up screen only.
#[test]
#[ignore]
fn calm_band_strip() {
    let Ok(dir) = std::env::var("SKYSHOT_STRIP_DIR") else { return };
    use crate::ui::anim::test_clock as set_film_time;
    let (w, h) = (3840, 2160);
    let mut t = 0u64;
    let mut step = |o: &mut Overlay, to: Option<(i32, i32)>| {
        t += 16_667;
        set_film_time(Some(t));
        if let Some(p) = to {
            o.mouse_move(p.0, p.1);
        }
        o.tick();
    };
    let save = |o: &Overlay, name: &str, k: usize, b: R| {
        let mut f = vec![0u8; (w * h * 4) as usize];
        o.compose(&mut f, o.bounds());
        let full = Shot { x: 0, y: 0, w, h, px: f };
        if let Some(d) = output::crop(&full, b.l, b.t, b.r, b.b, &[]).as_ref().and_then(output::encode_png) {
            let _ = std::fs::write(format!("{dir}/{name}-{k:03}.png"), d);
        }
    };
    let new = || {
        let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| { let (x, y) = (i % w, i / w); [(60 + x / 40 % 2 * 40) as u8, (70 + y / 40 % 2 * 30) as u8, (90 + (x / 40 + y / 40) % 2 * 50) as u8, 255] }).collect() };
        let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
        o.animate = true;
        o
    };
    set_film_time(Some(0));
    for kind in [radial::Kind::One, radial::Kind::Two] {
        let name = if kind == radial::Kind::One { "ring1" } else { "ring2" };
        let mut o = new();
        o.ring_kind = Some(kind);
        select(&mut o, R { l: 1000, t: 500, r: 2000, b: 1200 });
        for _ in 0..40 {
            step(&mut o, None);
        }
        let p = act_at_mid(&o, Btn::Delay);
        let from = o.mouse;
        for k in 1..=6 {
            step(&mut o, Some((from.0 + (p.0 - from.0) * k / 6, from.1 + (p.1 - from.1) * k / 6)));
        }
        for _ in 0..50 {
            step(&mut o, None);
        }
        let ext = o.ring_extent().unwrap();
        let b = R { l: ext.l - 20, t: ext.t - 20, r: ext.r + 20, b: ext.b + 20 };
        let ang = |o: &Overlay, c: Btn| {
            let r = o.ring.as_ref().unwrap();
            r.act_angle(r.acts.iter().position(|x| *x == c).unwrap())
        };
        let mut k = 0;
        for (a, c) in [(Btn::Delay, Btn::Record), (Btn::Record, Btn::Gif)] {
            let (a0, a1, d) = (ang(&o, a), ang(&o, c), o.ring.as_ref().unwrap().act_mid());
            for i in 1..=12 {
                let q = polar(&o, a0 + (a1 - a0) * i as f32 / 12.0, d);
                step(&mut o, Some(q));
                save(&o, &format!("{name}-move"), k, b);
                k += 1;
            }
            for _ in 0..18 {
                step(&mut o, None);
                save(&o, &format!("{name}-move"), k, b);
                k += 1;
            }
        }
        // resting on 5 s: its glow breathes (every 6th frame, 1.1 s)
        let x = o.ring.as_ref().unwrap().opts.clone().unwrap();
        let q = polar(&o, (x.segs[2].1 + x.segs[2].2) / 2.0, o.ring.as_ref().unwrap().opts_mid().unwrap());
        step(&mut o, Some(q));
        for k in 0..66 {
            step(&mut o, None);
            if k % 6 == 0 {
                save(&o, &format!("{name}-glow5"), k / 6, b);
            }
        }
    }
    // the toolbar at 200 %: its row of seconds, "now" and 5 s pointed at
    for side in [Side::Below, Side::Right] {
        let name = if side == Side::Below { "bar-below" } else { "bar-right" };
        let mut o = new();
        o.bar_side = Some(side);
        select(&mut o, R { l: 1000, t: 500, r: 2000, b: 1200 });
        let _ = o.key_down(Key::Letter(b'D'), true, false);
        for _ in 0..30 {
            step(&mut o, None);
        }
        let (bar, row) = (o.layout().unwrap().rect, o.row_layout().unwrap().rect);
        let b = R { l: bar.l.min(row.l) - 40, t: bar.t.min(row.t) - 40, r: bar.r.max(row.r) + 40, b: bar.b.max(row.b) + 40 };
        for (c, tag) in [(Btn::Now, "now"), (Btn::Secs(5), "5s")] {
            let q = spot(&o, c);
            step(&mut o, Some(q));
            step(&mut o, Some((q.0 + 1, q.1)));
            for k in 0..66 {
                step(&mut o, None);
                if k % 6 == 0 {
                    save(&o, &format!("{name}-{tag}"), k / 6, b);
                }
            }
        }
    }
    set_film_time(None);
}

/// The Mac App Store build has no Auto (scrolling for the user needs Accessibility): Whole
/// page opens no choices, and a plain click and Cmd+L ask for Whole page, which that build
/// takes by hand (mac/overlay.rs `perform`).
#[cfg(feature = "appstore")]
#[test]
fn the_store_build_offers_no_auto_whole_page() {
    assert!(!AUTO_PAGE);
    assert!(!chipped(Btn::Scroll), "no Auto / By hand choices");
    for kind in [radial::Kind::One, radial::Kind::Two] {
        let mut o = ring_ov(kind);
        let p = act_at(&o, Btn::Scroll);
        glide_to(&mut o, p);
        assert_eq!(click(&mut o, p.0, p.1), Action::Scroll, "{kind:?}");
        assert_eq!(ring_ov(kind).key_down(Key::Letter(b'L'), true, false), Action::Scroll);
    }
}

/// How long each frame takes while the menu comes in after an area is chosen, as the window
/// draws them (`update_frame`: only what changed), on a 4K screen at 100 and 200 %: the
/// toolbar and both rings, a small area and the whole screen. For 120 frames a second each
/// must be under 8.3 ms. (`cargo test --release menu_open_frame_time -- --ignored --nocapture`)
#[test]
#[ignore]
fn menu_open_frame_time() {
    let (w, h) = (3840, 2160);
    for scale in [1.0f32, 2.0] {
        for kind in [None, Some(radial::Kind::One), Some(radial::Kind::Two)] {
            for area in [R { l: 600, t: 400, r: 2000, b: 1300 }, R { l: 0, t: 0, r: w, b: h }] {
                let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() };
                let mut o = Overlay::new(shot, scale, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
                o.ring_kind = kind;
                o.animate = true;
                let mut frame = vec![0u8; (w * h * 4) as usize];
                o.compose(&mut frame, o.bounds());
                o.prev_ext = o.extent();
                select(&mut o, area);
                let t = std::time::Instant::now();
                let mut times = Vec::new();
                while t.elapsed().as_secs_f32() < 0.6 {
                    o.tick();
                    let t0 = std::time::Instant::now();
                    o.update_frame(&mut frame);
                    times.push(t0.elapsed().as_secs_f64() * 1000.0);
                }
                let first = times[0];
                times.sort_by(|a, b| a.total_cmp(b));
                eprintln!(
                    "{kind:?} at {scale}, {}: {} frames, first {first:.1} ms, median {:.1} ms, 90th {:.1} ms, worst {:.1} ms",
                    if area.l == 0 { "whole screen" } else { "an area" },
                    times.len(),
                    times[times.len() / 2],
                    times[times.len() * 9 / 10],
                    times[times.len() - 1]
                );
            }
        }
    }
}

/// How long the first frame takes after Skyshot rested (the helpers that draw rows end after
/// 30 s without work, glass.rs, and the next frame starts them again): the whole 4K screen at
/// 200 %, a frame, 31 s of rest, the screen taken (the helpers woken meanwhile), then frames again.
/// (`cargo test --release a_frame_after_rest -- --ignored --nocapture`)
#[test]
#[ignore]
fn a_frame_after_rest() {
    let (w, h) = (3840, 2160);
    let shot = Shot { x: 0, y: 0, w, h, px: (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect() };
    let mut o = Overlay::new(shot, 2.0, false, None, Vec::new(), vec![R { l: 0, t: 0, r: w, b: h }], COLORS[0], 5.0);
    let mut frame = vec![0u8; (w * h * 4) as usize];
    let whole = |o: &Overlay, frame: &mut Vec<u8>| {
        let t0 = std::time::Instant::now();
        o.compose(frame, o.bounds());
        t0.elapsed().as_secs_f64() * 1000.0
    };
    let warm: Vec<f64> = (0..5).map(|_| whole(&o, &mut frame)).collect();
    std::thread::sleep(std::time::Duration::from_secs(31));
    // (as the overlay opens: the screen is taken first, 20 ms or so, and the helpers start
    // meanwhile)
    crate::glass::wake_helpers();
    std::thread::sleep(std::time::Duration::from_millis(15));
    let after = whole(&o, &mut frame);
    let again = whole(&o, &mut frame);
    select(&mut o, R { l: 600, t: 400, r: 2000, b: 1300 });
    eprintln!("the whole 4K frame: warm {:.1} ms, the first after 31 s of rest {after:.1} ms, the next {again:.1} ms", warm[4]);
}


/// Record's sound after its seconds: a click on the speaker or the microphone turns that sound
/// on or off (the same setting as Settings > Capture), starts nothing and leaves the choices
/// open; GIF and Delay capture have no such chips.
#[test]
fn the_sound_chips_turn_the_sound_on_and_off_and_stay_open() {
    if !crate::ui::settings::REC_SOUND {
        return;
    }
    let before = (crate::config::get().rec_sound, crate::config::get().rec_mic);
    assert!(!chips(Btn::Gif).iter().chain(&chips(Btn::Delay)).any(|b| matches!(b, Btn::Sound(_))));
    let mut o = overlay_at(1.0);
    select(&mut o, SEL);
    (o.row_cmd, o.cmd_sticky, o.cmd_dwell) = (Some(Btn::Record), true, None);
    o.row_open = crate::ui::anim::Glide::at(1.0);
    for _ in 0..40 {
        o.tick();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    for i in 0..2u8 {
        let was = sound_on(i);
        let r = o.row_layout().unwrap().items.iter().find(|(b, _)| *b == Btn::Sound(i)).unwrap().1;
        let (x, y) = ((r.l + r.r) / 2, (r.t + r.b) / 2);
        o.mouse_move(x, y);
        assert_eq!(click(&mut o, x, y), Action::None, "the sound starts nothing");
        assert_eq!(sound_on(i), !was, "sound {i} turned");
        assert_eq!(o.row_cmd, Some(Btn::Record), "the choices stay open");
        assert!(chip_face(Btn::Sound(i), None).0 == match (i, !was) {
            (0, true) => Icon::Speaker,
            (0, false) => Icon::SpeakerOff,
            (_, true) => Icon::Mic,
            _ => Icon::MicOff,
        }, "its icon says whether it is on");
    }
    crate::config::update(|c| (c.rec_sound, c.rec_mic) = before);
}

#[test]
fn single_key_tool_shortcuts_select_and_toggle_tools_like_macshot() {
    let mut o = ov();
    // Each tool/variant shortcut activates the matching tool and variant.
    let cases = [
        (Key::Letter(b'A'), Tool::Arrow, Some(0)),
        (Key::Letter(b'L'), Tool::Arrow, Some(2)),
        (Key::Letter(b'R'), Tool::Shape, Some(0)),
        (Key::Letter(b'O'), Tool::Shape, Some(1)),
        (Key::Letter(b'P'), Tool::Pen, Some(0)),
        (Key::Letter(b'M'), Tool::Pen, Some(1)),
        (Key::Letter(b'T'), Tool::Text, None),
        (Key::Letter(b'N'), Tool::Step, Some(0)),
        (Key::Letter(b'B'), Tool::Hide, None),
        (Key::Letter(b'H'), Tool::Focus, Some(0)),
    ];
    for (k, want_tool, want_var) in cases {
        assert_eq!(o.key_down(k, false, false), Action::None);
        assert_eq!(o.tool, want_tool, "key pressed for {want_tool:?}");
        if let Some(v) = want_var {
            assert_eq!(o.vars[want_tool.idx()], v, "variant for {want_tool:?}");
        }
        // Pressing the exact same key again toggles back to Tool::None.
        assert_eq!(o.key_down(k, false, false), Action::None);
        assert_eq!(o.tool, Tool::None);
    }

    // V and Space deselect the active tool.
    o.key_down(Key::Letter(b'R'), false, false);
    assert_eq!(o.tool, Tool::Shape);
    o.key_down(Key::Letter(b'V'), false, false);
    assert_eq!(o.tool, Tool::None);

    o.key_down(Key::Letter(b'P'), false, false);
    assert_eq!(o.tool, Tool::Pen);
    o.key_down(Key::Space, false, false);
    assert_eq!(o.tool, Tool::None);

    // I toggles eyedropper on and off.
    o.key_down(Key::Letter(b'I'), false, false);
    assert!(o.dropper);
    o.key_down(Key::Letter(b'I'), false, false);
    assert!(!o.dropper);
}

#[test]
fn custom_tool_shortcuts_remap_and_clear_bindings() {
    let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let before = crate::config::tool_shortcuts();
    // Remap Rectangle (slot 2) to Q, and clear Arrow (slot 0) to 0.
    crate::config::set_tool_shortcut(2, b'Q');
    crate::config::set_tool_shortcut(0, 0);

    let mut o = ov();
    assert_eq!(o.key_down(Key::Letter(b'R'), false, false), Action::None);
    assert_eq!(o.tool, Tool::None);
    assert_eq!(o.key_down(Key::Letter(b'A'), false, false), Action::None);
    assert_eq!(o.tool, Tool::None);
    assert_eq!(o.key_down(Key::Letter(b'Q'), false, false), Action::None);
    assert_eq!(o.tool, Tool::Shape);
    assert_eq!(o.vars[Tool::Shape.idx()], 0);
    assert_eq!(Tool::Shape.shortcut(0).as_deref(), Some("Q"));
    assert_eq!(Tool::Arrow.shortcut(0), None);

    crate::config::reset_tool_shortcuts();
    for (i, k) in before.into_iter().enumerate() {
        crate::config::set_tool_shortcut(i, k);
    }
}

#[test]
fn tool_shortcuts_do_not_hijack_typing_or_preselection_guides() {
    // Before selection: guides color-copy C still works and tool shortcuts do not activate.
    let mut o = overlay_at(1.0);
    o.mouse_move(100, 100);
    assert_eq!(o.key_down(Key::Letter(b'R'), false, false), Action::None);
    assert_eq!(o.tool, Tool::None);
    if o.guides() {
        assert_eq!(o.key_down(Key::Letter(b'C'), false, false), Action::CopyColor);
    }

    // While typing in a text mark: unmodified letters and Space must not switch tools.
    let mut o = ov();
    o.key_down(Key::Letter(b'T'), false, false);
    assert_eq!(o.tool, Tool::Text);
    o.typing = Some((300, 300, "hello".into()));
    o.key_down(Key::Letter(b'R'), false, false);
    o.key_down(Key::Space, false, false);
    assert_eq!(o.tool, Tool::Text);
    o.type_char(' ' as u32);
    o.type_char('r' as u32);
    assert_eq!(o.typing.as_ref().map(|t| t.2.as_str()), Some("hello r"));
}

#[test]
fn tool_shortcut_closes_open_ring_and_activates_tool() {
    let mut o = overlay_at(1.0);
    o.ring_kind = Some(radial::Kind::One);
    select(&mut o, SEL);
    assert!(o.ring.is_some());
    o.key_down(Key::Letter(b'B'), false, false);
    assert!(o.ring.is_none());
    assert_eq!(o.tool, Tool::Hide);
}
