//! `Interp::clip_coverage` (#1726): the current clip's coverage, read without
//! painting, must be exactly what painting through the clip gives.
//!
//! The reference: a transparent layer swapped in for the canvas, opaque black
//! painted over the whole page through the clip, and the layer's alpha
//! channel read back. Every case is compared byte for byte, for `rectfill`
//! and for a path `fill`, which reach the clip by different code.

use pscat::Interp;
use pscat::Page;
use pscat::host::{ClipCoverage, ClipMask, PixelBox};

const W: u32 = 120;
const H: u32 = 80;

fn interp() -> Interp {
    Interp::with_page(W, H).expect("valid page size")
}

/// The coverage `clip_coverage` reports, one byte a pixel over the canvas.
fn expanded(interp: &Interp) -> Vec<u8> {
    let (w, h) = interp.canvas_size();
    match interp.clip_coverage() {
        None => vec![255; (w * h) as usize],
        Some(ClipCoverage::Rect(b)) => {
            let mut v = vec![0; (w * h) as usize];
            for y in b.y0..b.y1 {
                for x in b.x0..b.x1 {
                    v[(y * w + x) as usize] = 255;
                }
            }
            v
        }
        Some(ClipCoverage::Mask(m)) => {
            assert_eq!((m.width(), m.height()), (w, h));
            check_bounds(&m);
            m.data().to_vec()
        }
    }
}

/// The mask's bounds hold every covered pixel and are tight.
fn check_bounds(m: &ClipMask) {
    let b = m.bounds();
    assert!(!b.is_empty(), "a mask with no coverage is an empty Rect");
    let w = m.width();
    let mut tight = [u32::MAX, u32::MAX, 0, 0];
    for (i, &c) in m.data().iter().enumerate() {
        if c != 0 {
            let (x, y) = (i as u32 % w, i as u32 / w);
            tight = [
                tight[0].min(x),
                tight[1].min(y),
                tight[2].max(x + 1),
                tight[3].max(y + 1),
            ];
        }
    }
    assert_eq!([b.x0, b.y0, b.x1, b.y1], tight, "bounds");
}

/// Opaque black painted over the whole page by `paint` on a transparent
/// layer, under the clip in force: the layer's alpha.
fn painted(interp: &mut Interp, paint: &str) -> Vec<u8> {
    let (w, h) = interp.canvas_size();
    let page = interp
        .swap_canvas(Page::transparent(w, h).expect("valid size"))
        .expect("same size");
    interp
        .run_str(&format!("gsave initmatrix 0 setgray {paint} grestore"))
        .expect("paint");
    let layer = interp.swap_canvas(page).expect("same size");
    layer
        .premultiplied_rgba8()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[3])
        .collect()
}

const RECTFILL: &str = "-10 -10 2000 2000 rectfill";
const FILL: &str =
    "newpath -10 -10 moveto 2000 -10 lineto 2000 2000 lineto -10 2000 lineto closepath fill";

/// Set up `clip`, then check the reported coverage against both paints.
fn check(interp: &mut Interp, clip: &str) -> Option<ClipCoverage> {
    interp.run_str(clip).expect("clip");
    let reported = expanded(interp);
    for paint in [RECTFILL, FILL] {
        let reference = painted(interp, paint);
        let diffs = reported
            .iter()
            .zip(&reference)
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(diffs, 0, "{clip:?} with {paint:?}: {diffs} pixels differ");
    }
    interp.clip_coverage()
}

#[test]
fn unclipped_is_none() {
    let mut i = interp();
    assert_eq!(check(&mut i, ""), None);
    // initclip, and a clip at least the page's size, leave every pixel.
    assert_eq!(check(&mut i, "10 10 20 20 rectclip initclip"), None);
    assert_eq!(check(&mut i, "0 0 120 80 rectclip"), None);
    assert_eq!(check(&mut i, "initclip -50 -50 500 500 rectclip"), None);
}

#[test]
fn whole_pixel_rect_is_a_box() {
    let mut i = interp();
    let got = check(&mut i, "10 20 30 40 rectclip");
    // y 20..60 in user space is rows 20..60 counted from the top (80 - 60 = 20).
    assert_eq!(
        got,
        Some(ClipCoverage::Rect(PixelBox {
            x0: 10,
            y0: 20,
            x1: 40,
            y1: 60
        }))
    );
}

#[test]
fn rect_at_a_scale_is_a_box_in_device_pixels() {
    let mut i = Interp::with_page_scaled(60, 40, 2.0).expect("valid page size");
    assert_eq!(i.canvas_size(), (120, 80));
    let got = check(&mut i, "5.5 10 10 10 rectclip");
    // 5.5 pt is 11 device pixels at 2x: whole pixels on the device.
    assert_eq!(
        got,
        Some(ClipCoverage::Rect(PixelBox {
            x0: 11,
            y0: 40,
            x1: 31,
            y1: 60
        }))
    );
}

#[test]
fn fractional_rect_is_a_mask() {
    let mut i = interp();
    let Some(ClipCoverage::Mask(m)) = check(&mut i, "10.25 20.5 30.5 30 rectclip") else {
        panic!("a fractional rect is a mask");
    };
    assert_eq!(
        m.bounds(),
        PixelBox {
            x0: 10,
            y0: 29,
            x1: 41,
            y1: 60
        }
    );
}

#[test]
fn one_fractional_edge_is_a_mask() {
    // psanim read `clippath`'s box and painted its rim to tell this case
    // apart: whole pixels on three sides, a soft right edge.
    let mut i = interp();
    let got = check(&mut i, "10 10 30.5 30 rectclip");
    assert!(matches!(got, Some(ClipCoverage::Mask(_))), "{got:?}");
}

#[test]
fn psanims_soft_rimmed_box_is_a_mask() {
    // psanim PR #266's case: `clippath` traces this back as a box on whole
    // pixels, but its rim is soft, so painting through it is partial there.
    let mut i = Interp::with_page(240, 160).expect("valid page size");
    let got = check(
        &mut i,
        "newpath 100 60 300 0 360 arc clip newpath 20.4 10.6 100.3 60.5 rectclip",
    );
    assert!(matches!(got, Some(ClipCoverage::Mask(_))), "{got:?}");
}

#[test]
fn circle_is_a_mask() {
    let mut i = interp();
    let Some(ClipCoverage::Mask(m)) = check(&mut i, "newpath 60 40 25 0 360 arc clip newpath")
    else {
        panic!("a circle is a mask");
    };
    let b = m.bounds();
    assert!(
        b.x0 <= 35 && b.x1 >= 85 && b.y0 <= 15 && b.y1 >= 65,
        "{b:?}"
    );
    assert_eq!(m.data()[(40 * W + 60) as usize], 255);
}

#[test]
fn rotated_rect_is_a_mask() {
    let mut i = interp();
    let got = check(&mut i, "60 40 translate 30 rotate -30 -15 60 30 rectclip");
    assert!(matches!(got, Some(ClipCoverage::Mask(_))), "{got:?}");
}

#[test]
fn a_quarter_turn_on_whole_pixels_stays_a_box() {
    let mut i = interp();
    let got = check(&mut i, "60 40 translate 90 rotate -10 -20 20 40 rectclip");
    assert_eq!(
        got,
        Some(ClipCoverage::Rect(PixelBox {
            x0: 40,
            y0: 30,
            x1: 80,
            y1: 50
        }))
    );
}

#[test]
fn nested_clips_intersect() {
    let mut i = interp();
    // A circle and a fractional rect: the product of their coverages.
    let got = check(
        &mut i,
        "newpath 60 40 30 0 360 arc clip newpath 40.3 20.6 50 30 rectclip",
    );
    assert!(matches!(got, Some(ClipCoverage::Mask(_))), "{got:?}");
    // Two whole-pixel rects: their intersection, still a box.
    let mut i = interp();
    let got = check(&mut i, "10 10 50 50 rectclip 30 20 60 20 rectclip");
    assert_eq!(
        got,
        Some(ClipCoverage::Rect(PixelBox {
            x0: 30,
            y0: 40,
            x1: 60,
            y1: 60
        }))
    );
    // A whole-pixel rect wholly inside a large circle: the circle's soft
    // edge is cut away, and what is left is a box.
    let mut i = interp();
    let got = check(
        &mut i,
        "newpath 60 40 200 0 360 arc clip newpath 20 20 40 30 rectclip",
    );
    assert_eq!(
        got,
        Some(ClipCoverage::Rect(PixelBox {
            x0: 20,
            y0: 30,
            x1: 60,
            y1: 60
        }))
    );
}

#[test]
fn eoclip_and_pieces_are_masks() {
    let mut i = interp();
    // A frame: even-odd of two nested squares, whole pixels but a hole.
    let got = check(
        &mut i,
        "newpath 10 10 moveto 70 10 lineto 70 70 lineto 10 70 lineto closepath \
         20 20 moveto 60 20 lineto 60 60 lineto 20 60 lineto closepath eoclip newpath",
    );
    assert!(matches!(got, Some(ClipCoverage::Mask(_))), "{got:?}");
    // Two separate whole-pixel boxes.
    let mut i = interp();
    let got = check(&mut i, "[10 10 20 20 50 10 20 20] rectclip");
    assert!(matches!(got, Some(ClipCoverage::Mask(_))), "{got:?}");
}

#[test]
fn empty_clip_is_an_empty_box() {
    let empty = Some(ClipCoverage::Rect(PixelBox {
        x0: 0,
        y0: 0,
        x1: 0,
        y1: 0,
    }));
    let mut i = interp();
    assert_eq!(check(&mut i, "newpath clip"), empty);
    let mut i = interp();
    assert_eq!(
        check(&mut i, "10 10 20 20 rectclip 50 50 10 10 rectclip"),
        empty
    );
    let mut i = interp();
    assert_eq!(check(&mut i, "500 500 10 10 rectclip"), empty);
}

#[test]
fn nulldevice_paints_nothing() {
    let mut i = interp();
    i.run_str("nulldevice").expect("nulldevice");
    assert_eq!(
        i.clip_coverage(),
        Some(ClipCoverage::Rect(PixelBox {
            x0: 0,
            y0: 0,
            x1: 0,
            y1: 0
        }))
    );
    i.run_str("initgraphics").expect("initgraphics");
}

#[test]
fn grestore_brings_the_outer_clip_back() {
    let mut i = interp();
    i.run_str("10 10 50 50 rectclip gsave newpath 60 40 20 0 360 arc clip")
        .expect("clips");
    assert!(matches!(i.clip_coverage(), Some(ClipCoverage::Mask(_))));
    let held = i.clip_coverage();
    i.run_str("grestore").expect("grestore");
    assert_eq!(
        i.clip_coverage(),
        Some(ClipCoverage::Rect(PixelBox {
            x0: 10,
            y0: 20,
            x1: 60,
            y1: 70
        }))
    );
    // A mask read earlier is still the clip it was when read.
    let Some(ClipCoverage::Mask(m)) = held else {
        unreachable!()
    };
    assert_eq!(m.data()[(40 * W + 50) as usize], 255);
    assert_eq!(m.data()[(40 * W + 75) as usize], 0, "cut by the rect");
    i.run_str("initclip").expect("initclip");
    assert_eq!(i.clip_coverage(), None);
}

#[test]
fn read_inside_a_group_is_the_same_clip() {
    let mut i = interp();
    let clip = "newpath 60 40 25 0 360 arc clip newpath";
    i.run_str(clip).expect("clip");
    let outside = i.clip_coverage();
    i.run_str("<< >> begingroup").expect("group");
    assert_eq!(i.clip_coverage(), outside);
    i.run_str("endgroup").expect("endgroup");
}

#[test]
fn inside_a_paintproc_the_raster_is_the_cell() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let mut i = interp();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    i.register_operator("probe", move |i| {
        s.borrow_mut().push(i.clip_coverage());
        Ok(())
    })
    .expect("register");
    i.run_str(
        "<< /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] \
         /XStep 10 /YStep 10 /PaintProc { pop 2.5 2.5 5 5 rectclip probe 0 0 10 10 rectfill } >> \
         matrix makepattern setpattern 0 0 50 50 rectfill",
    )
    .expect("pattern");
    let seen = seen.borrow();
    assert!(!seen.is_empty(), "the PaintProc ran");
    for c in seen.iter() {
        let Some(ClipCoverage::Mask(m)) = c else {
            panic!("{c:?}")
        };
        assert!(
            m.width() <= 12 && m.height() <= 12,
            "the cell's raster: {m:?}"
        );
    }
}
