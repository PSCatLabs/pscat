//! Hit regions (#1565): `key hitregion` / `key eohitregion` name the current
//! path while a program paints, and `Interp::hit_regions_at` gives the names
//! that hold a device point, topmost first. The memory cap is in
//! `tests/hit_regions_memory_1565.rs` (a binary of its own).

use pscat::host::Value;
use pscat::{Interp, Limits, PsError};

/// `x y w h box`: a rectangle as the current path (rectfill leaves none).
const BOX: &str =
    "/box { 4 2 roll moveto 1 index 0 rlineto 0 exch rlineto neg 0 rlineto closepath } def ";

fn interp(w: u32, h: u32) -> Interp {
    let mut it = Interp::with_page(w, h).expect("valid page size");
    it.run_str(BOX).expect("box");
    it
}

fn at(it: &Interp, x: f64, y: f64) -> Vec<String> {
    it.hit_regions_at(x, y).expect("query")
}

/// The issue's acceptance check: two overlapping named regions; a point in
/// each, one in the overlap and one outside.
#[test]
fn two_overlapping_regions_answer_by_point_topmost_first() {
    let mut it = interp(100, 100);
    it.run_str(
        "1 0 0 setrgbcolor 10 10 50 50 box /red hitregion fill
         0 0 1 setrgbcolor 40 40 50 50 box /blue hitregion fill",
    )
    .expect("paint");
    // Device y runs down from the top of a 100-pixel page.
    assert_eq!(at(&it, 20.5, 80.5), ["red"]);
    assert_eq!(at(&it, 80.5, 20.5), ["blue"]);
    assert_eq!(at(&it, 50.5, 50.5), ["blue", "red"]);
    assert!(at(&it, 5.5, 5.5).is_empty());
    assert!(at(&it, 95.5, 95.5).is_empty());
    assert_eq!(it.hit_region_count(), 2);
}

#[test]
fn the_tag_leaves_the_path_and_the_operand_stack() {
    let mut it = interp(20, 20);
    it.run_str("0 0 10 10 box /a hitregion count pathbbox")
        .expect("run");
    assert_eq!(it.operand_count(), 5);
    let numbers: Vec<f64> = (0..4)
        .map(|_| it.pop_value().unwrap().as_f64().unwrap())
        .collect();
    assert_eq!(numbers, [10.0, 10.0, 0.0, 0.0]);
    assert_eq!(it.pop_value().unwrap().as_i64(), Some(0));
}

#[test]
fn a_name_tagged_twice_is_listed_once_at_its_topmost_place() {
    let mut it = interp(100, 100);
    it.run_str(
        "0 0 30 30 box /a hitregion
         0 0 60 60 box /b hitregion
         0 0 90 90 box /a hitregion",
    )
    .expect("paint");
    assert_eq!(at(&it, 10.5, 89.5), ["a", "b"]);
    // Only the lower `a` and `b` reach (50, 50); `a`'s top region holds it.
    assert_eq!(at(&it, 50.5, 49.5), ["a", "b"]);
    // Only the big `a` holds (80, 80) in user space.
    assert_eq!(at(&it, 80.5, 19.5), ["a"]);
    assert_eq!(it.hit_region_count(), 3);
}

#[test]
fn a_string_key_is_its_text() {
    let mut it = interp(20, 20);
    it.run_str("0 0 20 20 box (the button) hitregion")
        .expect("paint");
    assert_eq!(at(&it, 5.5, 5.5), ["the button"]);
}

#[test]
fn eohitregion_leaves_the_hole_out_and_hitregion_does_not() {
    let mut it = interp(100, 100);
    // Two circles drawn the same way round: nonzero fills the hole,
    // even-odd does not.
    it.run_str(
        "newpath 50 50 40 0 360 arc closepath 50 50 15 0 360 arc closepath
         /eo eohitregion /nz hitregion",
    )
    .expect("paint");
    assert_eq!(at(&it, 50.5, 49.5), ["nz"]);
    assert_eq!(at(&it, 20.5, 49.5), ["nz", "eo"]);
    assert!(at(&it, 1.5, 1.5).is_empty());
}

/// The region is the path in device space, CTM applied, on a scaled page,
/// and the query agrees with `infill` of the same path at every pixel of a
/// grid that crosses the shapes' edges (an asymmetric layout, so a flip of
/// y anywhere shows).
#[test]
fn the_query_agrees_with_infill_under_a_ctm_on_a_scaled_page() {
    let mut it = Interp::with_page_scaled(60, 40, 1.5).expect("valid page size");
    it.run_str(
        "/path {
           newpath 7.3 5.2 moveto 41.7 8.9 lineto 22.4 33.1 lineto closepath
           48 28 6.6 0 360 arc closepath
         } def
         gsave 3 1 translate 10 rotate 0.9 1.1 scale path /shape hitregion grestore",
    )
    .expect("tag");
    // 90 x 60 device pixels; every pixel's centre, as infill sees it.
    it.run_str(
        "/answers [
           0 1 59 { /j exch def
             0 1 89 { /i exch def
               gsave 3 1 translate 10 rotate 0.9 1.1 scale path
                 i 0.5 add j 0.5 add itransform infill
               grestore
             } for
           } for
         ] def",
    )
    .expect("infill grid");
    let Some(Value::Array(answers)) = it.lookup("answers") else {
        panic!("no answers");
    };
    let mut inside = 0;
    for j in 0..60 {
        for i in 0..90 {
            let expected = answers[j * 90 + i].as_bool().expect("bool");
            let got = at(&it, i as f64 + 0.5, j as f64 + 0.5);
            assert_eq!(
                got.len() == 1,
                expected,
                "pixel ({i}, {j}): query {got:?}, infill {expected}"
            );
            inside += usize::from(expected);
        }
    }
    // The shapes cover a fair part of the page, not none and not all.
    assert!(inside > 500 && inside < 4000, "{inside} pixels inside");
    // A point anywhere in a pixel tests that pixel.
    let row = |y: f64| at(&it, 40.01, y).len();
    assert_eq!(row(30.01), row(30.99));
}

#[test]
fn erasepage_clears_the_regions() {
    let mut it = interp(20, 20);
    it.run_str("0 0 20 20 box /a hitregion erasepage")
        .expect("run");
    assert!(at(&it, 5.5, 5.5).is_empty());
    assert_eq!(it.hit_region_count(), 0);
}

/// `showpage`'s erase is lazy: the picture and its regions stay until the
/// next page starts, so the page a program ends with can be asked.
#[test]
fn showpage_keeps_the_regions_until_the_next_page_starts() {
    let mut it = interp(20, 20);
    it.run_str("0 0 20 20 box /first hitregion fill showpage")
        .expect("run");
    assert_eq!(at(&it, 5.5, 5.5), ["first"]);
    // The next page's first paint starts it.
    it.run_str("0 0 5 5 rectfill").expect("paint");
    assert!(at(&it, 5.5, 5.5).is_empty());
    // A tag starts the new page too, and is that page's.
    it.run_str("0 0 20 20 box /a hitregion fill showpage 0 0 10 10 box /b hitregion")
        .expect("run");
    assert_eq!(at(&it, 5.5, 15.5), ["b"]);
    it.run_str("1 1 2 2 rectfill").expect("paint");
    assert_eq!(at(&it, 5.5, 15.5), ["b"]);
}

#[test]
fn copypage_grestore_and_restore_keep_the_regions() {
    let mut it = interp(20, 20);
    it.run_str(
        "save gsave 0 0 20 20 box /a hitregion fill grestore restore copypage
         0 0 1 1 rectfill",
    )
    .expect("run");
    assert_eq!(at(&it, 5.5, 5.5), ["a"]);
}

#[test]
fn a_new_page_device_clears_the_regions() {
    let mut it = interp(20, 20);
    it.run_str("0 0 20 20 box /a hitregion << /PageSize [30 30] >> setpagedevice")
        .expect("run");
    assert_eq!(it.hit_region_count(), 0);
}

#[test]
fn nothing_is_recorded_from_an_empty_path_a_null_device_or_a_paintproc() {
    let mut it = interp(20, 20);
    it.run_str(
        "newpath /empty hitregion
         gsave nulldevice 0 0 20 20 box /null hitregion grestore
         << /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 4 4]
            /XStep 4 /YStep 4
            /PaintProc { pop 0 0 4 4 box /tile hitregion fill } >>
         matrix makepattern setpattern 0 0 20 20 rectfill",
    )
    .expect("run");
    assert_eq!(it.hit_region_count(), 0);
}

#[test]
fn a_bad_key_is_refused_and_leaves_its_operand() {
    let mut it = interp(20, 20);
    it.run_str("0 0 20 20 box").expect("path");
    assert_eq!(it.run_str("5 hitregion").unwrap_err(), PsError::Typecheck);
    assert_eq!(it.operand_count(), 1);
    it.clear_operands();
    assert_eq!(
        it.run_str("(k) noaccess eohitregion").unwrap_err(),
        PsError::InvalidAccess
    );
    assert_eq!(it.operand_count(), 1);
    it.clear_operands();
    assert_eq!(
        it.run_str("hitregion").unwrap_err(),
        PsError::StackUnderflow
    );
    assert_eq!(it.hit_region_count(), 0);
}

/// The copy is charged a step per 64 segments: a cap below that refuses the
/// tag, leaving the operand and the regions as they were.
#[test]
fn the_tag_is_charged_for_the_path_it_copies() {
    let mut it = interp(100, 100);
    // 200 001 segments, built before the cap counts.
    it.run_str("newpath 0 0 moveto 0 1 200000 { 100 mod dup lineto } for")
        .expect("path");
    it.set_limits(Limits::none().with_max_steps(1000))
        .expect("limits");
    assert_eq!(
        it.run_str("/big hitregion").unwrap_err(),
        PsError::StepsExceeded
    );
    assert!(it.steps_used() > 1000, "{}", it.steps_used());
    assert_eq!(it.operand_count(), 1);
    assert_eq!(it.hit_region_count(), 0);
    it.clear_operands();
    // 200 001 / 64 = 3125 steps for the copy.
    it.set_limits(Limits::none().with_max_steps(10_000))
        .expect("limits");
    it.run_str("/big hitregion").expect("within the cap");
    assert!(it.steps_used() >= 3125, "{}", it.steps_used());
    assert_eq!(it.hit_region_count(), 1);
}

/// Each `/redraw` call starts with no regions and ends with its own, which a
/// host asks after the call; `restore` at the end of the job keeps them.
#[test]
fn each_redraw_call_has_its_own_regions() {
    let mut it = interp(100, 100);
    it.run_str(
        "0 0 100 100 box /setup hitregion
         /redraw {
           which 0 eq { 0 0 50 100 box /left hitregion } { 50 0 50 100 box /right hitregion } ifelse
           fill
         } def",
    )
    .expect("setup");
    it.redraw_named("redraw", &[("which", Value::Int(0))])
        .expect("call");
    assert_eq!(at(&it, 10.5, 50.5), ["left"]);
    assert!(at(&it, 90.5, 50.5).is_empty());
    it.redraw_named("redraw", &[("which", Value::Int(1))])
        .expect("call");
    assert!(at(&it, 10.5, 50.5).is_empty());
    assert_eq!(at(&it, 90.5, 50.5), ["right"]);
    assert_eq!(it.hit_region_count(), 1);
}

#[test]
fn a_host_can_clear_the_regions_itself() {
    let mut it = interp(20, 20);
    it.run_str("0 0 20 20 box /a hitregion").expect("run");
    it.clear_hit_regions();
    assert!(at(&it, 5.5, 5.5).is_empty());
}

#[test]
fn a_point_off_the_page_or_not_finite_holds_nothing() {
    let mut it = interp(20, 20);
    it.run_str("-100 -100 300 300 box /all hitregion")
        .expect("run");
    assert_eq!(at(&it, -50.5, 70.5), ["all"]);
    assert!(at(&it, f64::NAN, 5.0).is_empty());
    assert!(at(&it, f64::INFINITY, 5.0).is_empty());
}

/// The example the guide shows answers as its header says.
#[test]
fn the_buttons_example_answers_as_documented() {
    let mut it = Interp::with_page(280, 160).expect("valid page size");
    it.run_source(&std::fs::read("examples/buttons.ps").expect("example"))
        .expect("setup");
    it.redraw_named("redraw", &[]).expect("call");
    assert_eq!(at(&it, 200.0, 110.0), ["ok", "card"]);
    assert_eq!(at(&it, 70.0, 110.0), ["cancel", "card"]);
    // The ring's hole is the card's alone; the ring is the status's.
    assert_eq!(at(&it, 232.0, 48.0), ["card"]);
    assert_eq!(at(&it, 243.5, 48.0), ["status", "card"]);
    assert!(at(&it, 5.0, 5.0).is_empty());
}

/// A stroke is tagged by its outline, as the guide says.
#[test]
fn a_stroke_is_tagged_through_strokepath() {
    let mut it = interp(100, 100);
    it.run_str(
        "newpath 10 50 moveto 90 50 lineto 10 setlinewidth
         gsave strokepath /line hitregion grestore stroke",
    )
    .expect("paint");
    assert_eq!(at(&it, 50.5, 50.5), ["line"]);
    assert_eq!(at(&it, 50.5, 46.5), ["line"]);
    assert!(at(&it, 50.5, 40.5).is_empty());
}

/// A Type 3 glyph run for its metrics only (`stringwidth`) paints nothing,
/// and records nothing; shown, it is painted, and its tag is kept.
#[test]
fn a_glyph_measured_by_stringwidth_records_nothing() {
    let mut it = interp(100, 100);
    it.run_str(
        "/T3 << /FontType 3 /FontMatrix [0.01 0 0 0.01 0 0] /FontBBox [0 0 100 100]
               /Encoding 256 array dup 97 /a put
               /BuildChar { pop pop 100 0 0 0 100 100 setcachedevice
                            0 0 100 100 box /glyph hitregion fill } >> definefont pop
         /T3 findfont 20 scalefont setfont
         (a) stringwidth pop pop",
    )
    .expect("measure");
    assert_eq!(it.hit_region_count(), 0);
    it.run_str("10 10 moveto (a) show").expect("show");
    assert_eq!(at(&it, 15.5, 84.5), ["glyph"]);
}

/// Many distinct names over one point: each is listed once, topmost first
/// (the dedupe is a set, so this stays linear; agent review, PR #1600).
#[test]
fn many_distinct_names_over_a_point_are_each_listed_once() {
    let mut it = interp(100, 100);
    it.run_str(
        "0 1 19999 { newpath 0 0 100 100 box 10 string cvs hitregion } for
         newpath 0 0 100 100 box /n5 hitregion",
    )
    .expect("tag");
    let names = at(&it, 50.5, 50.5);
    assert_eq!(names.len(), 20_001);
    assert_eq!(names[0], "n5");
    assert_eq!(names[1], "19999");
    assert_eq!(names[20_000], "0");
}
