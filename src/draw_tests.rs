//! Tests of the marks: what each one is (its box, where it is hit, its handles), and how it
//! is drawn (only where it is, the same wherever the picture is cut, never a crash).

use super::*;

const W: i32 = 400;
const H: i32 = 300;

/// A picture with something different in every pixel, so that any drawing shows.
fn canvas() -> Vec<u8> {
    (0..W * H).flat_map(|i| [((i % W) * 7 + (i / W) * 3) as u8, (((i % W) * 5) ^ ((i / W) * 11)) as u8, ((i % W) + (i / W) * 2) as u8, 255]).collect()
}

/// The picture after `f` drew on it.
fn after(f: impl FnOnce(&mut PixmapMut)) -> Vec<u8> {
    let mut buf = canvas();
    {
        let mut pm = PixmapMut::from_bytes(&mut buf, W as u32, H as u32).unwrap();
        f(&mut pm);
    }
    buf
}

fn drawn(m: &Mark) -> Vec<u8> {
    after(|pm| draw_mark(pm, m, 0.0, 0.0))
}

/// The pixels that differ between two pictures.
fn changed(a: &[u8], b: &[u8]) -> Vec<(i32, i32)> {
    (0..(W * H) as usize).filter(|i| a[i * 4..i * 4 + 4] != b[i * 4..i * 4 + 4]).map(|i| (i as i32 % W, i as i32 / W)).collect()
}

/// Everything a mark may draw on: its box, and for a lens also the place it shows.
fn reach(m: &Mark) -> (f32, f32, f32, f32) {
    let (mut l, mut t, mut r, mut b) = m.bbox();
    if let Mark::Lens { sx, sy, .. } = m {
        let rad = lens_circle(l, t, r, b).2 / LENS_ZOOM;
        (l, t, r, b) = (l.min(sx - rad), t.min(sy - rad), r.max(sx + rad), b.max(sy + rad));
    }
    (l, t, r, b)
}

fn close(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01 && (a.2 - b.2).abs() < 0.01 && (a.3 - b.3).abs() < 0.01
}

fn arrow(heads: u8, bx: f32, by: f32) -> Mark {
    Mark::Arrow(Arrow { x1: 100.0, y1: 100.0, x2: 260.0, y2: 180.0, color: 0xff3b30, width: 6.0, heads, bx, by })
}

fn shape(kind: ShapeKind) -> Mark {
    Mark::Shape { l: 120.0, t: 90.0, r: 280.0, b: 210.0, color: 0x34c759, width: 5.0, kind }
}

fn pen(marker: bool) -> Mark {
    Mark::Pen { pts: vec![(100.0, 120.0), (140.0, 100.0), (180.0, 130.0), (220.0, 105.0), (260.0, 125.0)], color: 0xffcc00, width: 5.0, marker }
}

// Every kind of mark, with a point that lies on it. The numbers are quarters, so that moving
// a mark by whole pixels gives exactly the same numbers again.
macro_rules! mark_tests {
    ($($name:ident: $mark:expr, on $on:expr;)*) => {
        $(mod $name {
            use super::*;

            fn m() -> Mark {
                $mark
            }

            #[test]
            fn its_box_is_the_right_way_round() {
                let (l, t, r, b) = m().bbox();
                assert!(l <= r && t <= b, "{l} {t} {r} {b}");
            }

            #[test]
            fn moving_it_moves_its_box() {
                let mut a = m();
                let (l, t, r, b) = a.bbox();
                // (by whole pixels, as the mouse moves it: a bubble keeps to whole pixels)
                a.translate(13.0, -7.0);
                assert!(close(a.bbox(), (l + 13.0, t - 7.0, r + 13.0, b - 7.0)), "{:?}", a.bbox());
            }

            #[test]
            fn moving_it_back_puts_it_where_it_was() {
                let mut a = m();
                let before = a.bbox();
                a.translate(40.0, 25.0);
                a.translate(-40.0, -25.0);
                assert!(close(a.bbox(), before));
            }

            #[test]
            fn a_click_far_away_misses_it() {
                assert!(!m().hit(-500.0, -500.0, 7.0));
                assert!(!m().hit(5000.0, 5000.0, 7.0));
            }

            #[test]
            fn a_click_on_it_hits_it() {
                let (x, y): (f32, f32) = $on;
                assert!(m().hit(x, y, 7.0));
            }

            #[test]
            fn a_click_on_it_still_hits_after_a_move() {
                let (x, y): (f32, f32) = $on;
                let mut a = m();
                a.translate(21.0, 9.0);
                assert!(a.hit(x + 21.0, y + 9.0, 7.0));
                assert!(!a.hit(x + 21.0 + 900.0, y + 9.0, 7.0));
            }

            #[test]
            fn its_handles_move_with_it() {
                let mut a = m();
                let before = a.handles();
                a.translate(11.0, 17.0);
                let now = a.handles();
                assert_eq!(before.len(), now.len());
                for (p, q) in before.iter().zip(&now) {
                    assert!((p.0 + 11.0 - q.0).abs() < 0.01 && (p.1 + 17.0 - q.1).abs() < 0.01);
                }
            }

            #[test]
            fn a_handle_goes_where_it_is_put() {
                for i in 0..m().handles().len() {
                    let mut a = m();
                    // (far from the mark: an arrow's middle snaps back only near its line)
                    a.set_handle(i, 333.0, 44.0);
                    let h = a.handles()[i];
                    assert!((h.0 - 333.0).abs() < 0.01 && (h.1 - 44.0).abs() < 0.01, "handle {i}: {h:?}");
                }
            }

            #[test]
            fn it_draws_only_where_it_is() {
                let a = m();
                let (l, t, r, b) = reach(&a);
                for (x, y) in changed(&canvas(), &drawn(&a)) {
                    let (x, y) = (x as f32, y as f32);
                    assert!(x >= l - 40.0 && x <= r + 40.0 && y >= t - 40.0 && y <= b + 40.0, "drew at {x}, {y}; its box is {l} {t} {r} {b}");
                }
            }

            #[test]
            fn it_draws_something() {
                // (a spotlight alone draws nothing: `draw_spots` dims around it)
                if !matches!(m(), Mark::Spot { .. }) {
                    assert!(!changed(&canvas(), &drawn(&m())).is_empty());
                }
            }

            #[test]
            fn it_draws_the_same_wherever_the_picture_is_cut() {
                // What the overlay shows (the mark at its place on the screen) and what is
                // copied (the mark drawn into the cut-out, shifted): the same pixels.
                let a = m();
                let mut moved = m();
                moved.translate(50.0, 30.0);
                let shifted = after(|pm| draw_mark(pm, &moved, 50.0, 30.0));
                assert!(drawn(&a) == shifted);
            }

            #[test]
            fn it_draws_at_every_stage_of_settling() {
                for pop in [0.0, 0.3, 0.7, 1.0, 1.1] {
                    let a = m();
                    after(|pm| draw_mark_pop(pm, &a, 0.0, 0.0, pop));
                }
            }

            #[test]
            fn it_draws_off_the_picture_without_a_crash() {
                for (dx, dy) in [(10000.0, 0.0), (-10000.0, 0.0), (0.0, 10000.0), (0.0, -10000.0), (-10000.0, -10000.0)] {
                    let mut a = m();
                    a.translate(dx, dy);
                    assert!(changed(&canvas(), &drawn(&a)).is_empty() || matches!(a, Mark::Lens { .. }));
                }
            }

            #[test]
            fn it_draws_across_every_edge_without_a_crash() {
                let (l, t, r, b) = m().bbox();
                for (dx, dy) in [(-(l + r) / 2.0, 0.0), (W as f32 - (l + r) / 2.0, 0.0), (0.0, -(t + b) / 2.0), (0.0, H as f32 - (t + b) / 2.0), (-(l + r) / 2.0, -(t + b) / 2.0), (W as f32 - (l + r) / 2.0, H as f32 - (t + b) / 2.0)] {
                    let mut a = m();
                    a.translate(dx.round(), dy.round());
                    drawn(&a);
                }
            }

            #[test]
            fn a_new_colour_shows_when_it_has_one() {
                let mut a = m();
                let before = drawn(&a);
                a.set_color(0x1166ee);
                assert_eq!(a.styled(), drawn(&a) != before);
            }

            #[test]
            fn every_size_can_be_set_and_drawn() {
                for size in 1..=30 {
                    for scale in [1.0, 1.5, 2.0] {
                        let mut a = m();
                        a.set_size(size as f32, scale);
                        drawn(&a);
                    }
                }
            }

            #[test]
            fn a_new_size_shows_when_it_has_one() {
                let mut a = m();
                a.set_size(3.0, 1.0);
                let small = drawn(&a);
                a.set_size(24.0, 1.0);
                assert_eq!(a.sized(), drawn(&a) != small);
            }

            #[test]
            fn a_copy_of_it_draws_the_same() {
                let a = m();
                assert!(drawn(&a) == drawn(&a.clone()));
            }

            #[test]
            fn squeezed_to_a_point_it_still_draws_without_a_crash() {
                let mut a = m();
                for i in 0..a.handles().len() {
                    a.set_handle(i, 200.0, 150.0);
                }
                drawn(&a);
                let (l, t, r, b) = a.bbox();
                assert!(l <= r && t <= b);
            }

            #[test]
            fn turned_inside_out_it_still_draws() {
                // (a corner dragged past the opposite one)
                let mut a = m();
                if a.handles().len() >= 4 {
                    a.set_handle(0, 300.0, 250.0);
                    a.set_handle(3, 60.0, 40.0);
                    let (l, t, r, b) = a.bbox();
                    assert!(l <= r && t <= b);
                    drawn(&a);
                }
            }
        })*
    };
}

mark_tests! {
    an_arrow: arrow(1, 0.0, 0.0), on (180.0, 140.0);
    a_bent_arrow: arrow(1, 30.0, -40.0), on (210.0, 100.0);
    a_double_arrow: arrow(2, 0.0, 0.0), on (180.0, 140.0);
    a_bent_double_arrow: arrow(2, -20.0, 50.0), on (160.0, 190.0);
    a_line: arrow(0, 0.0, 0.0), on (180.0, 140.0);
    a_bent_line: arrow(0, 40.0, 40.0), on (220.0, 180.0);
    a_rectangle: Mark::Rect { l: 120.0, t: 90.0, r: 280.0, b: 210.0, color: 0x0a84ff, width: 5.0 }, on (120.0, 150.0);
    an_ellipse: shape(ShapeKind::Ellipse), on (120.0, 150.0);
    a_filled_box: shape(ShapeKind::Filled), on (200.0, 150.0);
    a_triangle: shape(ShapeKind::Triangle), on (200.0, 210.0);
    a_star: shape(ShapeKind::Star), on (200.0, 90.0);
    a_check_mark: shape(ShapeKind::Check), on (181.0, 200.0);
    a_pen_line: pen(false), on (140.0, 100.0);
    a_highlighter_line: pen(true), on (180.0, 130.0);
    a_step: Mark::Step { x: 200.0, y: 150.0, n: 3, color: 0xff3b30, r: 16.0 }, on (200.0, 150.0);
    a_step_with_two_digits: Mark::Step { x: 200.0, y: 150.0, n: 12, color: 0xffcc00, r: 20.0 }, on (205.0, 150.0);
    a_text: Mark::Text { x: 120.0, y: 120.0, text: "Fails after step 2".to_string(), color: 0xff3b30, px: 24.0 }, on (140.0, 130.0);
    a_callout: Mark::Callout { x: 120.0, y: 200.0, text: "Look here".to_string(), color: 0x0a84ff, px: 22.0, dx: 0.0, dy: 0.0 }, on (150.0, 165.0);
    a_callout_with_its_bubble_moved: Mark::Callout { x: 120.0, y: 200.0, text: "Look here".to_string(), color: 0xffcc00, px: 22.0, dx: 60.0, dy: -40.0 }, on (215.0, 125.0);
    a_text_on_a_plate: Mark::Label { x: 120.0, y: 120.0, text: "Total".to_string(), color: 0x111111, px: 26.0 }, on (130.0, 130.0);
    a_blur: Mark::Blur { l: 120.0, t: 90.0, r: 280.0, b: 210.0, k: 1.0 }, on (200.0, 150.0);
    a_strong_blur: Mark::Blur { l: 120.0, t: 90.0, r: 280.0, b: 210.0, k: 6.0 }, on (200.0, 150.0);
    pixels: Mark::Pixel { l: 120.0, t: 90.0, r: 280.0, b: 210.0, k: 1.0 }, on (200.0, 150.0);
    large_pixels: Mark::Pixel { l: 120.0, t: 90.0, r: 280.0, b: 210.0, k: 5.0 }, on (200.0, 150.0);
    a_spotlight: Mark::Spot { l: 120.0, t: 90.0, r: 280.0, b: 210.0 }, on (120.0, 150.0);
    a_lens_over_its_place: Mark::Lens { l: 150.0, t: 100.0, r: 250.0, b: 200.0, sx: 200.0, sy: 150.0 }, on (200.0, 150.0);
    a_lens_beside_its_place: Mark::Lens { l: 220.0, t: 100.0, r: 320.0, b: 200.0, sx: 110.0, sy: 150.0 }, on (270.0, 150.0);
}

// ---------------------------------------------------------------- the spotlight

fn spots(marks: &[Mark], k: f32) -> Vec<u8> {
    after(|pm| draw_spots(pm, marks, (0.0, 0.0, W as f32, H as f32), 0.0, 0.0, k))
}

#[test]
fn without_a_spotlight_nothing_is_dimmed() {
    assert!(changed(&canvas(), &spots(&[arrow(1, 0.0, 0.0), shape(ShapeKind::Star)], 1.0)).is_empty());
}

#[test]
fn a_spotlight_dims_everything_but_itself() {
    let dimmed = changed(&canvas(), &spots(&[Mark::Spot { l: 120.0, t: 90.0, r: 280.0, b: 210.0 }], 1.0));
    assert!(dimmed.contains(&(10, 10)) && dimmed.contains(&(390, 290)));
    assert!(!dimmed.contains(&(200, 150)));
}

#[test]
fn two_spotlights_each_stay_lit() {
    let dimmed = changed(&canvas(), &spots(&[Mark::Spot { l: 20.0, t: 20.0, r: 120.0, b: 120.0 }, Mark::Spot { l: 250.0, t: 160.0, r: 380.0, b: 280.0 }], 1.0));
    assert!(!dimmed.contains(&(70, 70)) && !dimmed.contains(&(310, 220)));
    assert!(dimmed.contains(&(200, 140)));
}

#[test]
fn where_two_spotlights_overlap_the_place_is_lit() {
    // (it was dark there: the second one undid the first)
    let dimmed = changed(&canvas(), &spots(&[Mark::Spot { l: 50.0, t: 40.0, r: 220.0, b: 200.0 }, Mark::Spot { l: 140.0, t: 80.0, r: 300.0, b: 180.0 }], 1.0));
    for p in [(100, 100), (260, 130), (180, 130), (150, 90), (215, 175)] {
        assert!(!dimmed.contains(&p), "{p:?} is dark");
    }
    assert!(dimmed.contains(&(30, 30)) && dimmed.contains(&(260, 60)) && dimmed.contains(&(350, 250)));
}

#[test]
fn a_spotlight_partly_off_the_picture_dims_without_a_crash() {
    for s in [(-50.0, -50.0, 60.0, 60.0), (350.0, 250.0, 900.0, 900.0), (-500.0, 100.0, 5000.0, 120.0), (100.0, 100.0, 100.0, 100.0)] {
        spots(&[Mark::Spot { l: s.0, t: s.1, r: s.2, b: s.3 }], 1.0);
    }
}

#[test]
fn a_blur_one_pixel_wide_or_high_still_changes_what_is_under_it() {
    for m in [
        Mark::Blur { l: 200.0, t: 60.0, r: 201.0, b: 240.0, k: 1.0 },
        Mark::Blur { l: 60.0, t: 150.0, r: 340.0, b: 151.0, k: 1.0 },
        Mark::Pixel { l: 200.0, t: 60.0, r: 201.0, b: 240.0, k: 1.0 },
        Mark::Pixel { l: 60.0, t: 150.0, r: 340.0, b: 151.0, k: 1.0 },
    ] {
        let px = changed(&canvas(), &drawn(&m));
        assert!(px.len() > 100, "only {} pixels of a one-pixel strip changed", px.len());
    }
}

#[test]
fn a_blur_reads_and_changes_only_what_lies_inside_its_clip() {
    // (the selection, in the overlay: then it gives the pixels of the picture cut out)
    for m in [Mark::Blur { l: 100.0, t: 80.0, r: 300.0, b: 220.0, k: 2.0 }, Mark::Pixel { l: 100.0, t: 80.0, r: 300.0, b: 220.0, k: 2.0 }, Mark::Lens { l: 150.0, t: 100.0, r: 250.0, b: 200.0, sx: 152.0, sy: 150.0 }] {
        let clip = (150, 100, 400, 300);
        let whole_picture = after(|pm| draw_mark_in(pm, &m, 0.0, 0.0, 1.0, Some(clip)));
        if !matches!(m, Mark::Lens { .. }) {
            assert!(changed(&canvas(), &whole_picture).iter().all(|(x, y)| *x >= 150 && *y >= 100), "it changed pixels outside its clip");
        }
        // The same mark drawn into the part cut out at the clip's corner: the same pixels.
        let mut part = vec![0u8; (250 * 200 * 4) as usize];
        let full = canvas();
        for y in 0..200 {
            let (a, b) = ((((y + 100) * W + 150) * 4) as usize, (y * 250 * 4) as usize);
            part[b..b + 1000].copy_from_slice(&full[a..a + 1000]);
        }
        {
            let mut pm = PixmapMut::from_bytes(&mut part, 250, 200).unwrap();
            draw_mark(&mut pm, &m, 150.0, 100.0);
        }
        let mut off = 0;
        for y in 0..200 {
            for x in 0..250 {
                let (a, b) = ((((y + 100) * W + 150 + x) * 4) as usize, ((y * 250 + x) * 4) as usize);
                // (a lens has a smooth ring, which may differ by a shade from one place to
                // another; what a blur and pixels give is the same to the last bit)
                let shade = if matches!(m, Mark::Lens { .. }) { 12 } else { 0 };
                if (0..3).any(|k| (whole_picture[a + k] as i32 - part[b + k] as i32).abs() > shade) {
                    off += 1;
                }
            }
        }
        // (a few pixels of a lens's ring may fall the other way)
        assert!(off <= if matches!(m, Mark::Lens { .. }) { 24 } else { 0 }, "{off} pixels differ between the screen and the cut-out");
    }
}

#[test]
fn a_spotlight_that_has_not_come_yet_dims_nothing() {
    assert!(changed(&canvas(), &spots(&[Mark::Spot { l: 120.0, t: 90.0, r: 280.0, b: 210.0 }], 0.0)).is_empty());
}

#[test]
fn a_spotlight_dims_the_cut_out_as_it_does_the_screen() {
    let s = [Mark::Spot { l: 170.0, t: 120.0, r: 330.0, b: 240.0 }];
    let shifted = after(|pm| draw_spots(pm, &s, (0.0, 0.0, W as f32, H as f32), 50.0, 30.0, 1.0));
    assert!(shifted == spots(&[Mark::Spot { l: 120.0, t: 90.0, r: 280.0, b: 210.0 }], 1.0));
}

// ---------------------------------------------------------------- what the marks are made of

#[test]
fn a_new_arrow_is_straight_with_one_head() {
    let a = Arrow::new(1.0, 2.0, 3.0, 4.0, 0xff0000, 5.0);
    assert!(!a.bent() && a.heads == 1);
    assert_eq!(a.mid(), (2.0, 3.0));
    assert_eq!(a.ctrl(), (2.0, 3.0));
}

#[test]
fn an_arrow_runs_from_its_start_to_its_end() {
    let a = Arrow { x1: 10.0, y1: 20.0, x2: 110.0, y2: 60.0, color: 0, width: 4.0, heads: 1, bx: 25.0, by: -30.0 };
    assert_eq!(a.at(0.0), (10.0, 20.0));
    assert_eq!(a.at(1.0), (110.0, 60.0));
}

#[test]
fn a_bent_arrow_passes_through_its_middle_handle() {
    let a = Arrow { x1: 10.0, y1: 20.0, x2: 110.0, y2: 60.0, color: 0, width: 4.0, heads: 1, bx: 25.0, by: -30.0 };
    let (mx, my) = a.mid();
    let (hx, hy) = a.at(0.5);
    assert!((mx - hx).abs() < 0.01 && (my - hy).abs() < 0.01);
}

#[test]
fn an_arrows_middle_snaps_back_to_straight_near_its_line() {
    let mut m = arrow(1, 0.0, 0.0);
    m.set_handle(2, 182.0, 141.0);
    assert!(matches!(m, Mark::Arrow(a) if !a.bent()));
    m.set_handle(2, 180.0, 60.0);
    assert!(matches!(m, Mark::Arrow(a) if a.bent()));
}

#[test]
fn an_arrow_has_two_ends_and_a_middle() {
    assert_eq!(arrow(1, 0.0, 0.0).handles().len(), 3);
}

#[test]
fn a_box_has_four_corners() {
    assert_eq!(Mark::Rect { l: 0.0, t: 0.0, r: 9.0, b: 9.0, color: 0, width: 1.0 }.handles().len(), 4);
    assert_eq!(Mark::Blur { l: 0.0, t: 0.0, r: 9.0, b: 9.0, k: 1.0 }.handles().len(), 4);
    assert_eq!(Mark::Spot { l: 0.0, t: 0.0, r: 9.0, b: 9.0 }.handles().len(), 4);
    assert_eq!(shape(ShapeKind::Star).handles().len(), 4);
}

#[test]
fn a_lens_has_four_corners_and_the_place_it_shows() {
    let m = Mark::Lens { l: 0.0, t: 0.0, r: 40.0, b: 40.0, sx: 90.0, sy: 70.0 };
    assert_eq!(m.handles().len(), 5);
    assert_eq!(m.handles()[4], (90.0, 70.0));
}

#[test]
fn a_callout_has_its_tip_as_a_handle() {
    let m = Mark::Callout { x: 30.0, y: 40.0, text: "a".into(), color: 0, px: 20.0, dx: 0.0, dy: 0.0 };
    assert_eq!(m.handles(), vec![(30.0, 40.0)]);
}

#[test]
fn moving_a_callouts_tip_leaves_its_bubble_where_it_is() {
    let mut m = Mark::Callout { x: 120.0, y: 200.0, text: "Look here".into(), color: 0, px: 22.0, dx: 0.0, dy: 0.0 };
    let (l, t, w, h, _) = callout_box(120.0, 200.0, "Look here", 22.0);
    m.set_handle(0, 60.0, 260.0);
    let Mark::Callout { x, y, dx, dy, .. } = &m else { unreachable!() };
    let (l2, t2, w2, h2, _) = callout_box(*x, *y, "Look here", 22.0);
    assert!((l2 + dx - l).abs() < 0.01 && (t2 + dy - t).abs() < 0.01 && w == w2 && h == h2);
}

#[test]
fn text_steps_and_pen_lines_have_no_handles() {
    assert!(Mark::Text { x: 0.0, y: 0.0, text: "a".into(), color: 0, px: 20.0 }.handles().is_empty());
    assert!(Mark::Label { x: 0.0, y: 0.0, text: "a".into(), color: 0, px: 20.0 }.handles().is_empty());
    assert!(Mark::Step { x: 0.0, y: 0.0, n: 1, color: 0, r: 9.0 }.handles().is_empty());
    assert!(pen(false).handles().is_empty());
}

#[test]
fn an_outline_is_not_hit_in_its_empty_middle() {
    for m in [Mark::Rect { l: 120.0, t: 90.0, r: 280.0, b: 210.0, color: 0, width: 5.0 }, shape(ShapeKind::Ellipse), shape(ShapeKind::Triangle), Mark::Spot { l: 120.0, t: 90.0, r: 280.0, b: 210.0 }] {
        assert!(!m.hit(200.0, 160.0, 7.0));
    }
}

#[test]
fn a_star_is_hit_on_its_lines_not_at_the_corner_of_its_box() {
    let m = shape(ShapeKind::Star);
    assert!(m.hit(200.0, 90.0, 7.0));
    assert!(!m.hit(122.0, 92.0, 7.0));
}

#[test]
fn a_small_shape_is_hit_anywhere_in_its_box() {
    for kind in [ShapeKind::Ellipse, ShapeKind::Triangle, ShapeKind::Star, ShapeKind::Check] {
        let m = Mark::Shape { l: 100.0, t: 100.0, r: 120.0, b: 118.0, color: 0, width: 3.0, kind };
        assert!(m.hit(110.0, 109.0, 7.0));
    }
}

#[test]
fn a_filled_box_and_a_blur_are_hit_in_the_middle() {
    assert!(shape(ShapeKind::Filled).hit(200.0, 150.0, 7.0));
    assert!(Mark::Blur { l: 120.0, t: 90.0, r: 280.0, b: 210.0, k: 1.0 }.hit(200.0, 150.0, 7.0));
    assert!(Mark::Pixel { l: 120.0, t: 90.0, r: 280.0, b: 210.0, k: 1.0 }.hit(200.0, 150.0, 7.0));
}

#[test]
fn a_lens_is_hit_inside_its_circle_only() {
    let m = Mark::Lens { l: 150.0, t: 100.0, r: 250.0, b: 200.0, sx: 50.0, sy: 50.0 };
    assert!(m.hit(200.0, 150.0, 7.0));
    assert!(!m.hit(152.0, 102.0, 7.0));
}

#[test]
fn a_thin_line_is_hit_a_little_beside_it() {
    let m = Mark::Arrow(Arrow { x1: 50.0, y1: 100.0, x2: 350.0, y2: 100.0, color: 0, width: 1.0, heads: 0, bx: 0.0, by: 0.0 });
    assert!(m.hit(200.0, 109.0, 11.0));
    assert!(!m.hit(200.0, 125.0, 11.0));
}

#[test]
fn a_blur_and_pixels_have_a_strength_but_no_colour() {
    for m in [Mark::Blur { l: 0.0, t: 0.0, r: 9.0, b: 9.0, k: 1.0 }, Mark::Pixel { l: 0.0, t: 0.0, r: 9.0, b: 9.0, k: 1.0 }] {
        assert!(!m.styled() && m.sized());
    }
}

#[test]
fn a_spotlight_and_a_lens_have_neither_colour_nor_size() {
    for m in [Mark::Spot { l: 0.0, t: 0.0, r: 9.0, b: 9.0 }, Mark::Lens { l: 0.0, t: 0.0, r: 9.0, b: 9.0, sx: 0.0, sy: 0.0 }] {
        assert!(!m.styled() && !m.sized());
    }
}

#[test]
fn the_size_slider_sets_the_strength_of_a_blur() {
    let mut m = Mark::Blur { l: 0.0, t: 0.0, r: 9.0, b: 9.0, k: 1.0 };
    m.set_size(15.0, 1.0);
    assert!(matches!(m, Mark::Blur { k, .. } if (k - 3.0).abs() < 0.001));
}

#[test]
fn a_stronger_blur_blurs_more() {
    // (how far the picture is from its neighbours: less after a stronger blur)
    let rough = |buf: &[u8]| -> u64 { (125..275).flat_map(|x| (95..205).map(move |y| (x, y))).map(|(x, y): (i32, i32)| (buf[((y * W + x) * 4) as usize] as i64 - buf[((y * W + x + 1) * 4) as usize] as i64).unsigned_abs()).sum() };
    let weak = rough(&drawn(&Mark::Blur { l: 120.0, t: 90.0, r: 280.0, b: 210.0, k: 0.3 }));
    let strong = rough(&drawn(&Mark::Blur { l: 120.0, t: 90.0, r: 280.0, b: 210.0, k: 4.0 }));
    assert!(strong < weak && weak < rough(&canvas()));
}

#[test]
fn larger_pixels_leave_fewer_colours() {
    let colours = |buf: &[u8]| -> usize { (125..275).flat_map(|x| (95..205).map(move |y| (x, y))).map(|(x, y): (i32, i32)| buf[((y * W + x) * 4) as usize..((y * W + x) * 4 + 3) as usize].to_vec()).collect::<std::collections::HashSet<_>>().len() };
    let small = colours(&drawn(&Mark::Pixel { l: 120.0, t: 90.0, r: 280.0, b: 210.0, k: 0.5 }));
    let large = colours(&drawn(&Mark::Pixel { l: 120.0, t: 90.0, r: 280.0, b: 210.0, k: 4.0 }));
    assert!(large < small);
}

#[test]
fn the_usual_size_gives_the_usual_strength() {
    assert_eq!(strength(5.0, 1.0), 1.0);
    assert_eq!(strength(5.0, 2.0), 2.0);
    assert!(strength(1.0, 1.0) < strength(30.0, 1.0));
}

#[test]
fn a_larger_size_gives_a_larger_step_and_larger_text() {
    for size in 1..30 {
        assert!(step_r(size as f32, 1.0) <= step_r(size as f32 + 1.0, 1.0));
        assert!(text_px(size as f32, 1.0) < text_px(size as f32 + 1.0, 1.0));
    }
    assert!(step_r(5.0, 2.0) > step_r(5.0, 1.0));
}

#[test]
fn a_highlighter_is_broader_than_a_pen() {
    for w in 1..=30 {
        assert!(pen_width(w as f32, true) > pen_width(w as f32, false));
    }
}

#[test]
fn smoothing_keeps_the_ends_of_a_line() {
    let mut pts = vec![(0.0, 0.0), (10.0, 30.0), (20.0, -10.0), (30.0, 25.0), (40.0, 0.0)];
    smooth(&mut pts);
    assert_eq!(pts[0], (0.0, 0.0));
    assert_eq!(pts[4], (40.0, 0.0));
    assert!(pts[1].1 < 30.0 && pts[2].1 > -10.0);
}

#[test]
fn smoothing_a_short_or_empty_line_is_harmless() {
    for n in 0..3 {
        let mut pts: Vec<(f32, f32)> = (0..n).map(|i| (i as f32, 1.0)).collect();
        smooth(&mut pts);
        assert_eq!(pts.len(), n);
    }
}

#[test]
fn a_pen_line_with_too_few_points_draws_nothing() {
    for pts in [vec![], vec![(100.0, 100.0)]] {
        let m = Mark::Pen { pts, color: 0xff0000, width: 5.0, marker: false };
        assert!(changed(&canvas(), &drawn(&m)).is_empty());
        let (l, t, r, b) = m.bbox();
        assert!(l <= r && t <= b);
    }
}

#[test]
fn text_with_nothing_in_it_draws_without_a_crash() {
    for m in [
        Mark::Text { x: 100.0, y: 100.0, text: String::new(), color: 0, px: 22.0 },
        Mark::Label { x: 100.0, y: 100.0, text: String::new(), color: 0, px: 22.0 },
        Mark::Callout { x: 100.0, y: 100.0, text: String::new(), color: 0, px: 22.0, dx: 0.0, dy: 0.0 },
    ] {
        drawn(&m);
    }
}

#[test]
fn very_long_text_draws_without_a_crash() {
    let text = "Skyshot ".repeat(60);
    for m in [
        Mark::Text { x: 10.0, y: 100.0, text: text.clone(), color: 0xff0000, px: 22.0 },
        Mark::Label { x: 10.0, y: 100.0, text: text.clone(), color: 0xff0000, px: 22.0 },
        Mark::Callout { x: 10.0, y: 200.0, text: text.clone(), color: 0xff0000, px: 22.0, dx: 0.0, dy: 0.0 },
    ] {
        drawn(&m);
    }
}

#[test]
fn letters_of_many_languages_draw_without_a_crash() {
    for text in ["čćžšđ ČĆŽŠĐ", "Größe über Ärger", "日本語のテキスト", "😀 🚀", "العربية", "a\tb"] {
        drawn(&Mark::Text { x: 20.0, y: 100.0, text: text.to_string(), color: 0xff0000, px: 24.0 });
        drawn(&Mark::Callout { x: 20.0, y: 200.0, text: text.to_string(), color: 0xff0000, px: 24.0, dx: 0.0, dy: 0.0 });
    }
}

#[test]
fn a_callouts_bubble_is_large_enough_for_its_text() {
    for text in ["a", "Look here", "A much longer line of text in it"] {
        let (tw, th) = crate::text::measure_px(text, 22.0);
        let (w, h, pad) = label_size(text, 22.0);
        assert!(w >= tw as f32 + 2.0 * pad - 1.0 && h >= th as f32);
    }
}

#[test]
fn a_callouts_box_includes_its_tip_and_its_bubble() {
    let m = Mark::Callout { x: 120.0, y: 200.0, text: "Look".into(), color: 0, px: 22.0, dx: 80.0, dy: 60.0 };
    let (l, t, r, b) = m.bbox();
    assert!(l <= 120.0 && t <= 200.0 && r >= 120.0 && b >= 200.0);
    let (bl, bt, bw, bh, _) = callout_box(120.0, 200.0, "Look", 22.0);
    assert!(l <= bl + 80.0 && r >= bl + 80.0 + bw && t <= bt + 60.0 && b >= bt + 60.0 + bh);
}

#[test]
fn text_on_a_dark_colour_is_light_and_on_a_light_colour_dark() {
    assert_eq!(on_color(0x111111), 0xffffff);
    assert_eq!(on_color(0xff3b30), 0xffffff);
    assert_eq!(on_color(0xffcc00), 0x15181d);
    assert_eq!(on_color(0xffffff), 0x15181d);
}

#[test]
fn a_lens_is_the_circle_in_its_box() {
    assert_eq!(lens_circle(0.0, 0.0, 100.0, 60.0), (50.0, 30.0, 30.0));
    assert_eq!(lens_circle(100.0, 60.0, 0.0, 0.0), (50.0, 30.0, 30.0));
    assert!(lens_circle(5.0, 5.0, 5.0, 5.0).2 >= 1.0);
}

#[test]
fn a_lens_shows_its_place_larger() {
    // A picture that is black but for one white square: the lens beside it shows the square
    // twice as large.
    let mut buf = vec![0u8; (W * H * 4) as usize];
    for p in buf.chunks_mut(4) {
        p[3] = 255;
    }
    for y in 140..160 {
        for x in 90..110 {
            buf[((y * W + x) * 4) as usize..((y * W + x) * 4 + 3) as usize].fill(255);
        }
    }
    {
        let mut pm = PixmapMut::from_bytes(&mut buf, W as u32, H as u32).unwrap();
        draw_mark(&mut pm, &Mark::Lens { l: 220.0, t: 90.0, r: 340.0, b: 210.0, sx: 100.0, sy: 150.0 }, 0.0, 0.0);
    }
    let white = |x: i32, y: i32| buf[((y * W + x) * 4) as usize] > 200;
    assert!(white(280, 150) && white(265, 135) && white(295, 165));
    assert!(!white(250, 150) && !white(280, 120));
}

#[test]
fn every_shape_has_an_outline() {
    for (kind, n, closed) in [(ShapeKind::Ellipse, 40, true), (ShapeKind::Triangle, 3, true), (ShapeKind::Star, 10, true), (ShapeKind::Check, 3, false), (ShapeKind::Filled, 4, true)] {
        let (pts, c) = shape_points(kind, 10.0, 20.0, 110.0, 80.0);
        assert_eq!((pts.len(), c), (n, closed));
        for (x, y) in pts {
            assert!((9.9..=110.1).contains(&x) && (19.9..=80.1).contains(&y));
        }
    }
}

#[test]
fn the_distance_to_a_stretch_is_to_its_nearest_point() {
    assert_eq!(seg_dist(5.0, 3.0, (0.0, 0.0), (10.0, 0.0)), 3.0);
    assert_eq!(seg_dist(-4.0, 0.0, (0.0, 0.0), (10.0, 0.0)), 4.0);
    assert_eq!(seg_dist(13.0, 4.0, (0.0, 0.0), (10.0, 0.0)), 5.0);
    assert_eq!(seg_dist(3.0, 4.0, (0.0, 0.0), (0.0, 0.0)), 5.0);
}

// ---------------------------------------------------------------- icons and small parts

const ICONS: [Icon; 55] = [
    Icon::Speaker, Icon::SpeakerOff, Icon::Mic, Icon::MicOff,
    Icon::Backdrop, Icon::Margin,
    Icon::Wheel, Icon::Stopwatch, Icon::Camera,
    Icon::Arrow, Icon::Undo, Icon::Copy, Icon::Save, Icon::Close, Icon::Area, Icon::Monitor, Icon::Video, Icon::Folder, Icon::Power, Icon::Stop, Icon::Blur,
    Icon::Install, Icon::Rect, Icon::Text, Icon::Pause, Icon::Play, Icon::Trash, Icon::Check, Icon::Info, Icon::Step, Icon::Scroll, Icon::Move, Icon::Pdf,
    Icon::Gear, Icon::Keys, Icon::Pin, Icon::Ellipse, Icon::Line, Icon::Filled, Icon::Double, Icon::Triangle, Icon::Star, Icon::Pen, Icon::Marker, Icon::Callout,
    Icon::Pixel, Icon::Spot, Icon::Lens, Icon::Label, Icon::Ocr, Icon::Arrow, Icon::Undo, Icon::Copy, Icon::Save, Icon::Close,
];

#[test]
fn every_icon_draws_inside_its_square() {
    for icon in ICONS {
        for size in [14.0, 16.0, 20.0, 25.0, 30.0, 40.0] {
            let px = changed(&canvas(), &after(|pm| draw_icon(pm, icon, 200.0, 150.0, size, 0xffffff)));
            assert!(!px.is_empty());
            for (x, y) in px {
                let far = (x as f32 - 200.0).abs().max((y as f32 - 150.0).abs());
                assert!(far <= size / 2.0 + 2.0, "an icon drew {far} from its middle at size {size}");
            }
        }
    }
}

#[test]
fn an_icon_at_the_edge_of_the_picture_draws_without_a_crash() {
    for icon in ICONS {
        for (x, y) in [(0.0, 0.0), (W as f32, H as f32), (-30.0, 150.0), (200.0, H as f32 + 30.0)] {
            after(|pm| draw_icon(pm, icon, x, y, 20.0, 0xffffff));
        }
    }
}

#[test]
fn a_rounded_box_is_made_for_every_size() {
    for (w, h, r) in [(100.0, 50.0, 8.0), (10.0, 10.0, 50.0), (1.0, 1.0, 0.0), (300.0, 2.0, 4.0)] {
        assert!(rrect(10.0, 10.0, w, h, r).is_some());
    }
}

#[test]
fn a_filled_box_fills_exactly_its_pixels() {
    let px = changed(&canvas(), &after(|pm| fill_rect(pm, 50.0, 60.0, 30.0, 20.0, 0x123456, 255)));
    assert_eq!(px.len(), 600);
    assert!(px.iter().all(|(x, y)| (50..80).contains(x) && (60..80).contains(y)));
}

#[test]
fn the_spectrum_dot_and_the_spinner_draw() {
    // The dot keeps to its circle, and has red at the top and the hues clockwise from it.
    let px = changed(&canvas(), &after(|pm| draw_spectrum_dot(pm, 200.0, 150.0, 8.0)));
    assert!(!px.is_empty());
    assert!(px.iter().all(|(x, y)| ((*x as f32 + 0.5 - 200.0).powi(2) + (*y as f32 + 0.5 - 150.0).powi(2)).sqrt() < 9.6), "the dot spills over its rim");
    assert!(hue_at(0.0, -1.0) < 1.0 && (hue_at(1.0, 0.0) - 90.0).abs() < 0.01 && (hue_at(-1.0, 0.0) - 270.0).abs() < 0.01);
    // A colour taken apart and put together is itself.
    for c in [0xff3b30u32, 0x34c759, 0x0a84ff, 0x8e8e93, 0x111111, 0xffffff, 0xa2845e] {
        let (h, s, l) = to_hsl(c);
        let back = hsl(h, s, l);
        let far = (0..3).map(|i| ((c >> (8 * i)) & 0xff).abs_diff((back >> (8 * i)) & 0xff)).max().unwrap();
        assert!(far <= 1, "{c:06x} came back as {back:06x}");
    }
    assert!(!changed(&canvas(), &after(|pm| draw_spinner(pm, 200.0, 150.0, 6.0, 1.0, 2.0, 0xffffff))).is_empty());
}

#[test]
fn every_theme_has_its_own_colours() {
    // (the theme is one for the whole program: no other test may switch it meanwhile)
    let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let before = theme();
    let mut seen = Vec::new();
    for t in 0..3 {
        set_theme(t);
        assert_eq!(theme(), t);
        seen.push((ink(), glass_rgb(), solid_rgb()));
        for c in [ink(), soft(), muted(), muted_hot(), faint(), dimmed(), tool_ink(), layer()] {
            assert!(c <= 0xffffff);
        }
        assert!(la(20) > 0);
    }
    set_theme(9);
    assert_eq!(theme(), 2);
    set_theme(before);
    assert!(seen[0] != seen[1] && seen[1] != seen[2]);
}

#[test]
fn a_blur_over_a_whole_4k_screen_is_drawn_quickly_enough() {
    let (w, h) = (3840u32, 2160u32);
    let mut px: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 241) as u8, ((i * 7) % 239) as u8, 255]).collect();
    let m = Mark::Blur { l: 0.0, t: 0.0, r: w as f32, b: h as f32, k: strength(20.0, 1.0) };
    let mut pm = PixmapMut::from_bytes(&mut px, w, h).unwrap();
    let t = std::time::Instant::now();
    for _ in 0..3 {
        draw_mark_in(&mut pm, &m, 0.0, 0.0, 1.0, None);
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0 / 3.0;
    println!("a blur over a whole 4K screen: {ms:.1} ms");
    assert!(ms < 150.0, "{ms:.1} ms");
}

/// White words on a filled blue (a chosen chip, the chosen tab, a main button) read at 4.5 to
/// 1 or better, also while the button is pointed at and a little lighter; on the accent itself
/// they did not, which is why those fills have a colour of their own. Its hue is the accent's.
#[test]
fn white_words_on_a_filled_blue_read_well() {
    assert!(contrast(0xffffff, ACCENT) < 4.5, "the accent alone is too light for white words");
    assert!(contrast(0xffffff, ACCENT_FILL) >= 4.5, "{}", contrast(0xffffff, ACCENT_FILL));
    // (pointed at: FILL_LIT parts of white in 255 over the fill)
    let k = FILL_LIT as u32;
    let mix = |sh: u32| ((ACCENT_FILL >> sh) & 0xff) + (255 - ((ACCENT_FILL >> sh) & 0xff)) * k / 255;
    let lit = (mix(16) << 16) | (mix(8) << 8) | mix(0);
    assert!(contrast(0xffffff, lit) >= 4.5, "{}", contrast(0xffffff, lit));
    let (h0, _, _) = to_hsl(ACCENT);
    let (h1, _, _) = to_hsl(ACCENT_FILL);
    assert!((h0 - h1).abs() < 4.0, "the fill's hue {h1} is not the accent's {h0}");
    // (black on white, and a colour on itself, as the measure has them)
    assert!((contrast(0x000000, 0xffffff) - 21.0).abs() < 0.01);
    assert!((contrast(0x4a90ff, 0x4a90ff) - 1.0).abs() < 0.001);
}

/// The colour in use wears one outline everywhere: blue, 2 units thick, with 1 unit of the
/// ground showing between it and the dot.
#[test]
fn the_chosen_colour_has_a_blue_outline_with_a_gap() {
    let (cx, cy, r, sc) = (200.0, 150.0, 16.0, 2.0);
    let before = canvas();
    let buf = after(|pm| chosen_ring(pm, cx, cy, r, sc, false));
    let px = |b: &[u8], x: f32, y: f32| {
        let i = ((y as i32 * W + x as i32) * 4) as usize;
        [b[i], b[i + 1], b[i + 2], b[i + 3]]
    };
    // in the middle of the outline: the accent (BGRA)
    assert_eq!(px(&buf, cx + r + 0.5 + 2.0 + 2.0, cy), [0xff, 0x90, 0x4a, 0xff]);
    assert_eq!(px(&buf, cx, cy - (r + 0.5 + 2.0 + 2.0)), [0xff, 0x90, 0x4a, 0xff]);
    // the gap between the dot and the outline, the dot itself and beyond the outline: untouched
    for d in [0.0, r - 1.0, r + 1.2, r + 8.0] {
        assert_eq!(px(&buf, cx + d, cy), px(&before, cx + d, cy), "{d} from the middle");
    }
    // the outline is 2 units thick: gone 3 units from its middle
    let changed_at = |d: f32| px(&buf, cx + d, cy) != px(&before, cx + d, cy);
    assert!(changed_at(r + 3.0) && changed_at(r + 6.0) && !changed_at(r + 7.6));
}

/// "More colours" with a colour of the palette's own in use: that colour in the dot's middle,
/// every hue round it.
#[test]
fn the_spectrum_dot_shows_a_custom_colour_in_its_middle() {
    let buf = after(|pm| draw_spectrum_dot_of(pm, 200.0, 150.0, 12.0, 0x1ab8a0, 4.0));
    let px = |x: i32, y: i32| {
        let i = ((y * W + x) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2]]
    };
    for (x, y) in [(200, 150), (204, 150), (200, 145), (196, 153)] {
        assert_eq!(px(x, y), [0xa0, 0xb8, 0x1a], "the middle at {x}, {y}");
    }
    // (the rim: different hues round it, none of them the colour in the middle)
    let rim = [px(210, 150), px(200, 160), px(190, 150), px(200, 140)];
    assert!(rim.iter().all(|p| *p != [0xa0, 0xb8, 0x1a]) && rim[0] != rim[2] && rim[1] != rim[3]);
}

/// White words on the red of a button that removes, and the words of a failure on each theme's
/// glass and plain surface, read at 4.5 to 1 or more; the panel's action icons stand at 3 to 1
/// or more on the light theme's glass. (The colours of the glass are `glass_rgb` and
/// `solid_rgb` in the dark, the light and the OLED theme.)
#[test]
fn the_red_fill_the_failure_colour_and_the_light_tints_are_readable() {
    assert!(contrast(RED_FILL, 0xffffff) >= 4.5, "white on the red fill: {}", contrast(RED_FILL, 0xffffff));
    assert!(contrast(RED, 0xffffff) < 4.5, "the bright red is still not for words");
    let (glass, solid) = ([0x1e2127, 0xf3f4f7, 0x000000], [0x2a2e35, 0xf8f9fb, 0x0b0b0c]);
    for t in 0..3 {
        for under in [glass[t], solid[t]] {
            assert!(contrast(WARN[t], under) >= 4.5, "theme {t}: {:06x} on {under:06x} is {}", WARN[t], contrast(WARN[t], under));
        }
    }
    for (name, _, _, rgb) in crate::ui::panel::shortcut_acts() {
        let c = tinted_light(*rgb);
        assert!(contrast(c, glass[1]) >= 3.0, "{name}: {c:06x} on light glass is {}", contrast(c, glass[1]));
        assert!(contrast(*rgb, glass[1]) < 3.0, "{name}: the pastel itself was too pale there");
    }
}

/// The new icons draw something, inside their square.
#[test]
fn the_new_icons_draw() {
    for icon in [Icon::Warn, Icon::Look, Icon::Tiles] {
        let mut pix = tiny_skia::Pixmap::new(40, 40).unwrap();
        draw_icon(&mut pix.as_mut(), icon, 20.0, 20.0, 20.0, 0xffffff);
        let inked = |x: u32, y: u32| pix.pixel(x, y).map(|p| p.alpha() > 0).unwrap_or(false);
        assert!((0..40).any(|y| (0..40).any(|x| inked(x, y))));
        assert!((0..40).all(|i| !inked(i, 0) && !inked(i, 39) && !inked(0, i) && !inked(39, i)));
    }
}

/// The X that closes a window looks the same in every header (audit V13): 14 units, `quiet` at
/// rest, reading at 4.5 to 1 on every theme's glass, and the red tile's ink under the pointer.
#[test]
fn every_window_closes_with_the_same_quiet_x() {
    let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let before = theme();
    // (the headers' glass as the audit measured it, darkest light case included)
    let under = [[0x2d3445, 0x363d4b], [0xb6bccc, 0xb0b5c4], [0x050507, 0x141518]];
    for t in 0..3u8 {
        set_theme(t);
        assert_eq!(close_ink(false), quiet());
        assert_eq!(close_ink(true), lit_ink(true));
        for bg in under[t as usize] {
            let c = contrast(close_ink(false), bg);
            assert!(c >= 4.5, "theme {t} on {bg:06x}: {c:.2}");
        }
    }
    set_theme(before);
    assert_eq!(CLOSE_GLYPH, 14.0);
}

/// The words the animation audit of 15 Dec 2026 found under 4.5 to 1 read at 4.5 or more now,
/// on the very backgrounds it measured under them (ideas/audit-anim/contrast.csv: the colour
/// most often under the words, at 100 %, in the dark, the light and the OLED theme): the
/// secondary words (`quiet`), the lit row's words (`soft`), counts and errors (`ink`) and the
/// link and busy words (`tool_ink`).
#[test]
fn the_words_the_audit_measured_read_at_4_5_to_1() {
    let _one = crate::config::PRESET_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let before = theme();
    // (what, its colour by theme, the backgrounds measured in the dark, light and OLED theme)
    type Role = fn() -> u32;
    let cases: [(&str, Role, [u32; 3]); 15] = [
        ("history count", ink, [0x344665, 0xbfd0ee, 0x122036]),
        ("history search hint", quiet, [0x363d4b, 0xd3d7e5, 0x141518]),
        ("history lit row's source and age", soft, [0x3b4f72, 0xbdcce8, 0x22314a]),
        ("history footer", quiet, [0x252a35, 0xc4c8d3, 0x050507]),
        ("pairing error", ink, [0x40495e, 0xc0c9dc, 0x17181b]),
        ("rename hint", soft, [0x525a6e, 0xb7bfd2, 0x333436]),
        ("pairing expiry", quiet, [0x40495e, 0xc0c9dc, 0x17181b]),
        ("Devices footer", quiet, [0x282e3e, 0xb0b5c4, 0x040506]),
        ("sharing help", quiet, [0x3f485c, 0xbfc7d9, 0x17181a]),
        ("Settings version", quiet, [0x2d3445, 0xb6bccc, 0x050507]),
        ("panel version", quiet, [0x262b39, 0xaeb2bf, 0x040405]),
        ("installed version", quiet, [0x474951, 0xe8e8f0, 0x080809]),
        ("Printer settings", tool_ink, [0x2a2e35, 0xf8f9fb, 0x0b0b0c]),
        // (Setup's version and its permission note, `faint` before: 2.3 to 1 on light glass.
        // On the hardest glass measured above, the brightest dark and OLED and the darkest
        // light; the note on that light glass under the footer's shade, 20 of 255 black)
        ("Setup version", quiet, [0x474951, 0xaeb2bf, 0x17181b]),
        ("Setup permission note", quiet, [0x474951, 0xa0a4b0, 0x17181b]),
    ];
    let mut low = Vec::new();
    for t in 0..3u8 {
        set_theme(t);
        for (what, role, under) in cases {
            let c = contrast(role(), under[t as usize]);
            if c < 4.5 {
                low.push(format!("{what}, theme {t}: {c:.2}"));
            }
        }
        // (the print hint on the print window's plain surface)
        let c = contrast(muted(), solid_rgb());
        if c < 4.5 {
            low.push(format!("print hint, theme {t}: {c:.2}"));
        }
    }
    set_theme(before);
    assert!(low.is_empty(), "{low:?}");
}
