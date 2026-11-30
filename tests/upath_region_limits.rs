//! The region forms of the hit tests and encoded user paths under the step
//! and time limits (#1264, second slice). Each charge is shown real two ways:
//! the steps a call costs are counted (nonzero, and in proportion to what it
//! scans), and a limit smaller than that stops it inside the operator, with
//! the operands, the current path and the CTM as they were (the operand
//! ledger puts the operands back). The memory limit has its own binary
//! (`upath_region_memory.rs`).
//!
//! No test here measures wall time (AGENTS.md): a time limit is tested by the
//! error it produces and by a CPU budget, never by the clock.

use std::time::Duration;

use pscat::{Interp, Limits, PsError};

mod common;

/// A current path: a ring, 4000 on a side, with a hole 3800 on a side.
const RING: &str = "newpath 0 0 moveto 4000 0 lineto 4000 4000 lineto 0 4000 lineto closepath \
                    100 100 moveto 100 3900 lineto 3900 3900 lineto 3900 100 lineto closepath";

/// User paths: an aperture inside the ring's hole (`ap`, 3600 on a side, so
/// 16 tiles of the test and nothing shared with the ring), a smaller one
/// (`ap_small`, 1800 on a side, 4 tiles), the ring as a user path, a diagonal
/// line and an aperture below it.
const PATHS: &str = "/ap { -10000 -10000 10000 10000 setbbox 200 200 moveto 3800 200 lineto \
                          3800 3800 lineto 200 3800 lineto closepath } cvlit def \
                     /ap_small { -10000 -10000 10000 10000 setbbox 200 200 moveto 2000 200 lineto \
                          2000 2000 lineto 200 2000 lineto closepath } cvlit def \
                     /ring { -10000 -10000 10000 10000 setbbox 0 0 moveto 4000 0 lineto \
                          4000 4000 lineto 0 4000 lineto closepath 100 100 moveto 100 3900 lineto \
                          3900 3900 lineto 3900 100 lineto closepath } cvlit def \
                     /diag { -10000 -10000 10000 10000 setbbox 0 0 moveto 4000 4000 lineto } cvlit def \
                     /below { -10000 -10000 10000 10000 setbbox 2000 100 moveto 3900 100 lineto \
                          3900 1900 lineto 2000 1900 lineto closepath } cvlit def";

fn steps(n: u64) -> Limits {
    Limits::none().with_max_steps(n)
}

/// The interpreter after `setup`, limits off.
fn with(setup: &str) -> Interp {
    let mut it = Interp::new();
    it.run_str(&format!("{PATHS} {setup}")).expect("setup");
    it
}

/// Steps one run of `src` takes (counted only while some limit is set).
fn steps_of(setup: &str, src: &str) -> u64 {
    let mut it = with(setup);
    it.set_limits(steps(u64::MAX / 2)).expect("no memory limit");
    it.run_str(src).expect("runs");
    it.steps_used()
}

/// What a refused call must leave alone: the operand stack, the path's box and
/// current point, and the CTM, as text.
fn state(it: &mut Interp) -> String {
    it.set_limits(Limits::none()).expect("no limits");
    it.capture_stdout();
    it.run_str(
        "count /n exch def n = 0 1 n 1 sub { n 1 sub exch sub index dup type /integertype eq { =only } { type =only } ifelse ( ) print } for \
         matrix currentmatrix ==only (\\n) print \
         { pathbbox 4 { =only ( ) print } repeat currentpoint = = } stopped { (nopath) = } if \
         0 { pop pop 1 add } { pop pop 1 add } { 6 { pop } repeat 1 add } { 1 add } pathforall =",
    )
    .expect("state");
    String::from_utf8_lossy(it.captured_stdout()).into_owned()
}

/// `src` under `limits`: it must stop with `want`, blamed on `op`, and leave
/// the state as `state` saw it before.
fn refused(setup: &str, operands: &str, op: &str, limits: Limits, want: PsError) {
    let src = format!("{operands} {op}");
    let mut it = with(setup);
    it.run_str(operands).expect("operands");
    let before = state(&mut it);
    it.set_limits(limits).expect("limits");
    // A `1 pop` after it: a limit passed inside the operator but looked at only
    // after it returned would blame the `pop`.
    let err = it.run_str(&format!("{op} 1 pop")).expect_err(&src);
    let report = it.error_report(&err);
    assert_eq!(err, want, "{src}: {report}");
    assert!(
        report.contains(&format!("OffendingCommand: {op};")),
        "{src}: stopped after `{op}` returned, not inside it: {report}"
    );
    assert_eq!(
        state(&mut it),
        before,
        "{src}: operands and state as they were"
    );
}

#[test]
fn a_region_fill_test_is_charged_for_the_tiles_it_scans() {
    // 16 tiles of 1024 x 1024 and no pixel in common (the aperture lies in the
    // ring's hole): every tile is scanned. 3 x 3.5 tiles is 16, a tile is 64
    // steps of scanning, so a call is over 1000, and the smaller aperture,
    // 4 tiles, a quarter of it.
    let big = steps_of(RING, "77 ap infill pop pop");
    let small = steps_of(RING, "77 ap_small infill pop pop");
    assert!(big >= 1000, "{big} steps for 16 tiles");
    assert!(small >= 200, "{small} steps for 4 tiles");
    assert!(
        big >= 3 * small,
        "in proportion to the area: {big} against {small}"
    );
    let eo = steps_of(RING, "77 ap ineofill pop pop");
    assert!(eo >= 1000, "{eo}");
}

#[test]
fn a_region_stroke_test_is_charged_for_the_tiles_it_scans() {
    let setup = "newpath 0 0 moveto 4000 4000 lineto";
    let big = steps_of(setup, "77 below instroke pop pop");
    assert!(big >= 200, "{big}");
    let tiny = steps_of(
        setup,
        "77 /near_ { -10000 -10000 10000 10000 setbbox 1000 900 moveto 1010 900 lineto 1010 910 lineto 1000 910 lineto closepath } cvlit instroke pop pop",
    );
    assert!(big > tiny, "in proportion: {big} against {tiny}");
}

#[test]
fn the_user_path_forms_are_charged_the_same_way() {
    for (setup, src) in [
        (RING, "ap ring inufill pop"),
        (RING, "ap ring inueofill pop"),
        ("", "2 setlinewidth below diag inustroke pop"),
        ("", "2 setlinewidth below diag [1 0 0 1 0 0] inustroke pop"),
    ] {
        let n = steps_of(setup, src);
        assert!(n >= 200, "{src}: {n} steps");
    }
}

#[test]
fn a_step_limit_stops_every_region_test_inside_it_and_leaves_everything() {
    for (setup, src, op) in [
        (RING, "77 ap infill", "infill"),
        (RING, "77 ap ineofill", "ineofill"),
        (
            "newpath 0 0 moveto 4000 4000 lineto",
            "77 below instroke",
            "instroke",
        ),
        ("", "77 ap ring inufill", "inufill"),
        ("", "77 ap ring inueofill", "inueofill"),
        ("", "77 2 setlinewidth below diag inustroke", "inustroke"),
        (
            "",
            "77 2 setlinewidth below diag [1 0 0 2 0 0] inustroke",
            "inustroke",
        ),
    ] {
        let operands = src.strip_suffix(op).expect("the operator ends it").trim();
        refused(setup, operands, op, steps(100), PsError::StepsExceeded);
    }
}

#[test]
fn a_time_limit_stops_a_region_test_of_an_enormous_overlap_inside_it() {
    // The ring is 10^9 on a side with a hole 9 x 10^8 on a side and the
    // aperture lies in the hole: some 10^11 tiles, none of which share a pixel.
    let setup = "newpath 0 0 moveto 1000000000 0 lineto 1000000000 1000000000 lineto \
                 0 1000000000 lineto closepath 50000000 50000000 moveto 50000000 950000000 lineto \
                 950000000 950000000 lineto 950000000 50000000 lineto closepath \
                 /huge { -2000000000 -2000000000 2000000000 2000000000 setbbox 100000000 100000000 moveto \
                 900000000 100000000 lineto 900000000 900000000 lineto 100000000 900000000 lineto closepath } cvlit def";
    common::within_cpu_budget(
        "region test stopped by the clock",
        Duration::from_secs(3),
        3,
        || {
            refused(
                setup,
                "77 huge",
                "infill",
                Limits::none().with_max_time(Duration::from_millis(200)),
                PsError::TimeExceeded,
            );
        },
    );
}

#[test]
fn a_far_apart_aperture_costs_nothing_to_scan() {
    // Boxes that do not overlap: no tile at all. The aperture is nowhere near
    // the ring, so the answer is a few steps, not the tiles of either box.
    let n = steps_of(
        RING,
        "77 /far_ { -1e9 -1e9 1e9 1e9 setbbox 500000 500000 moveto 600000 500000 lineto 600000 600000 lineto 500000 600000 lineto closepath } cvlit infill pop pop",
    );
    assert!(n < 50, "{n} steps");
}

/// An encoded user path whose operator string is `pairs` of `\377\012`: a
/// closepath 223 times each, which no other byte count shows.
fn encoded_closepaths(pairs: usize) -> String {
    format!(
        "/ops {} string def ops 0 (\\000\\001) putinterval \
         2 2 {} {{ ops exch (\\377\\012) putinterval }} for \
         /enc [[0 0 100 100 10 10] ops] def",
        2 + 2 * pairs,
        2 * pairs
    )
}

#[test]
fn an_encoded_path_is_charged_for_the_operators_its_repeat_counts_run() {
    // 2000 pairs of bytes are 446,000 closepaths: over 400 steps, though the
    // path is 4 KB long. 4 times as many bytes, 4 times as many steps.
    let small = steps_of(&encoded_closepaths(2000), "77 enc uappend pop");
    let big = steps_of(&encoded_closepaths(8000), "77 enc uappend pop");
    assert!(small >= 400, "{small}");
    assert!(big >= 3 * small, "in proportion: {big} against {small}");
    for op in ["uappend", "ufill", "ueofill", "ustroke", "ustrokepath"] {
        refused(
            &format!("newpath 5 5 moveto 6 6 lineto {}", encoded_closepaths(2000)),
            "77 enc",
            op,
            steps(100),
            PsError::StepsExceeded,
        );
    }
    refused(
        &encoded_closepaths(2000),
        "77 5 5 enc",
        "inufill",
        steps(100),
        PsError::StepsExceeded,
    );
}

/// A current path of 600,000 segments that all lie in a 5 x 1 patch, and a
/// user path of a 2 x 2 square in it: one tile, a long path to scan.
const ZIGZAG: &str = "newpath 10 10 moveto 300000 { 5 1 rlineto -5 -1 rlineto } repeat \
     /patch { -100 -100 100 100 setbbox 11 10 moveto 13 10 lineto 13 12 lineto 11 12 lineto closepath } cvlit def";

#[test]
fn the_scan_and_copies_of_a_long_path_are_charged_once_each() {
    // Scanning 600,000 segments for the subpaths near the aperture is 586
    // steps, and the one tile copies them (586) and rasterises them (a chord
    // and an edge each): every part is in the total.
    for op in ["infill", "ineofill", "instroke"] {
        let n = steps_of(ZIGZAG, &format!("77 patch {op} pop pop"));
        // infill 3520, instroke 20512 (stroking all of it): the scan of the
        // path (586) is among them, and a copy, and a pass of the rasteriser.
        let floor = if op == "instroke" { 20_000 } else { 3_400 };
        assert!(n >= floor, "{op}: {n} steps for a 600,000 segment path");
    }
}

#[test]
fn what_the_tiles_copy_and_rasterise_is_charged_each_tile() {
    // 16 tiles of a path of 200,000 segments in the aperture: 3.2 million
    // units copied (3125 steps) and as many times two rasterised, 8256 steps
    // in all with the tiles' scans, over 7500 only with both.
    let setup = format!("{RING} 1000 1000 moveto 100000 {{ 5 1 rlineto -5 -1 rlineto }} repeat");
    let n = steps_of(&setup, "77 ap infill pop pop");
    assert!(n >= 7500, "{n}");
}

#[test]
fn what_a_stroke_made_is_charged_as_well_as_what_it_was_priced_at() {
    // A line of 5657 under a dash of 0.01 on, 0.01 off is some 280,000 dashes
    // and a million outline elements: priced at 565 units, charged for
    // what the stroker made (17,000 steps in all).
    let setup = "newpath 0 0 moveto 4000 4000 lineto [0.01 0.01] 0 setdash";
    let n = steps_of(setup, "77 below instroke pop pop");
    assert!(n >= 15_000, "{n}");
}

#[test]
fn a_limit_below_what_a_call_comes_to_stops_it_in_the_operator() {
    // A path of 200,000 segments in a small patch comes to 1176 steps: the
    // scan for the subpaths near the aperture, the tile's copy of them, the
    // rasteriser's pass. Under a limit of 1000 every look inside (the scan's,
    // the tile's, the rasteriser's own) still passes, 780 at the most: only
    // the whole, looked at before the answer is pushed, stops it, inside the
    // operator and with the operands back (an answer pushed first would be
    // blamed on the `pop` after it).
    let setup = "newpath 10 10 moveto 100000 { 5 1 rlineto -5 -1 rlineto } repeat \
        /patch { -100 -100 100 100 setbbox 11 10 moveto 13 10 lineto 13 12 lineto 11 12 lineto closepath } cvlit def";
    assert!(steps_of(setup, "77 patch infill pop pop") > 1100);
    for op in ["infill", "ineofill", "instroke"] {
        refused(setup, "77 patch", op, steps(1000), PsError::StepsExceeded);
    }
}

#[test]
fn the_step_limit_is_looked_at_every_tile_not_only_at_the_end() {
    // 10^11 tiles and no shared pixel. Under a step limit the first tile's
    // look stops it; without a look per tile only the clock would, and the
    // error would be the clock's, 3 seconds on.
    let setup = "newpath 0 0 moveto 1000000000 0 lineto 1000000000 1000000000 lineto \
                 0 1000000000 lineto closepath 50000000 50000000 moveto 50000000 950000000 lineto \
                 950000000 950000000 lineto 950000000 50000000 lineto closepath \
                 /huge { -2000000000 -2000000000 2000000000 2000000000 setbbox 100000000 100000000 moveto \
                 900000000 100000000 lineto 900000000 900000000 lineto 100000000 900000000 lineto closepath } cvlit def";
    refused(
        setup,
        "77 huge",
        "infill",
        steps(5000).with_max_time(Duration::from_secs(3)),
        PsError::StepsExceeded,
    );
}

#[test]
fn a_long_operator_string_of_repeat_counts_alone_is_charged_by_its_bytes() {
    // Four million repeat counts and no operator after them run nothing, but
    // are four million bytes read: a step per 1024, 3900 of them.
    let setup = "/ops 4000002 string def ops 0 (\\000\\001) putinterval \
                 2 1 4000001 { ops exch 255 put } for /enc [[0 0 100 100 10 10] ops] def";
    let n = steps_of(setup, "77 enc uappend pop");
    assert!(n >= 3000, "{n}");
    refused(
        setup,
        "77 enc",
        "uappend",
        steps(500),
        PsError::StepsExceeded,
    );
}

#[test]
fn the_budget_is_looked_at_before_a_successful_answer_too() {
    // Codex, round 1 on PR #1514: the answer of a stroke test that found a
    // shared pixel was pushed after the step limit had passed, and the error
    // blamed the `pop`. A path of 4000 segments in a 900-long zigzag, stroked,
    // is some 190 steps of work (the tests count from the operator on); every
    // look inside passes under a limit of 110 or more, and only the last one,
    // before any return, stops a call at 150.
    let setup = "newpath 10 10 moveto 2000 { 900 900 lineto 10 10 lineto } repeat 2 setlinewidth \
        /sq { -10000 -10000 10000 10000 setbbox 0 0 moveto 1000 0 lineto 1000 1000 lineto 0 1000 lineto closepath } cvlit def";
    let n = steps_of(setup, "77 sq instroke pop pop");
    assert!((190..200).contains(&n), "{n}");
    refused(
        setup,
        "77 sq",
        "instroke",
        steps(150),
        PsError::StepsExceeded,
    );
}

#[test]
fn setbbox_of_a_user_path_does_not_walk_the_current_path() {
    // Codex, round 1 on PR #1514: every `uappend` of a user path, encoded or
    // not, walked the whole current path to find a box it then threw away
    // (`join_path` false). 2000 of them over a million segments are 2 billion
    // segment visits, which no step limit saw.
    let mut it = with(
        "newpath 0 0 moveto 1000000 { 1 1 rlineto } repeat /enc [[0 0 100 100] <00>] def \
                       /arr { 0 0 100 100 setbbox } cvlit def",
    );
    common::within_cpu_budget(
        "2000 box-only uappends of a million segment path",
        Duration::from_millis(500),
        3,
        || {
            it.run_str("2000 { enc uappend arr uappend } repeat")
                .expect("runs");
        },
    );
}

#[test]
fn the_setbbox_operator_charges_the_walk_over_the_path() {
    // The operator joins the path's own box and does walk it, so it is charged
    // a step per 1024 segments: 600,000 segments are 586 steps a call.
    let setup = "newpath 0 0 moveto 300000 { 1 1 rlineto -1 -1 rlineto } repeat";
    let n = steps_of(setup, "0 0 1 1 setbbox");
    assert!(n >= 500, "{n}");
    refused(
        setup,
        "0 0 1 1",
        "setbbox",
        steps(100),
        PsError::StepsExceeded,
    );
}

#[test]
fn the_point_form_hit_tests_look_at_the_whole_before_they_answer() {
    // Slice 1's `infill`, `ineofill` and `instroke` returned their answer
    // without the look at the cumulative budget the region forms make (Codex,
    // PR #1514, noted in the third slice's review): a call whose last charge
    // took it over was blamed on the operator after it. A path of 80,000
    // segments through the pixel comes to a few hundred steps; a limit one
    // under the whole, which every look inside passes, stops it inside.
    let setup = "newpath 10 10 moveto 20000 { 80 0 rlineto 0 80 rlineto -80 0 rlineto \
                 0 -80 rlineto } repeat closepath 2 setlinewidth";
    for op in ["infill", "ineofill", "instroke"] {
        let n = steps_of(setup, &format!("77 30 30 {op} pop pop"));
        assert!(n >= 100, "{op}: {n}");
        refused(setup, "77 30 30", op, steps(n - 6), PsError::StepsExceeded);
    }
    // The answers are the same without a limit.
    let mut it = with(setup);
    it.capture_stdout();
    it.run_str("30 30 infill = 30 30 instroke =").expect("runs");
    assert_eq!(it.captured_stdout(), b"true\nfalse\n");
}
