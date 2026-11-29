//! `stroke`, `ustroke` and `rectstroke` under the step and time limits
//! (#1264, third slice). The stroker and the dasher of tiny-skia cannot be
//! stopped once they run, so what they will do is priced before the call and
//! what they made is charged before it is kept. Each charge is shown real two
//! ways: the steps a call costs are counted (nonzero, and in proportion to the
//! path and its dashes), and a limit below that stops it inside the operator
//! with the operands, the path, the CTM, the line settings and the page as they
//! were. The memory limit has its own binary (`stroke_limits_memory.rs`).
//!
//! No test here measures wall time (AGENTS.md): a time limit is tested by the
//! error it produces and by a CPU budget, never by the clock.

use pscat::{Interp, Limits, PsError};

mod common;

fn steps(n: u64) -> Limits {
    Limits::none().with_max_steps(n)
}

/// A page and `setup` run on it, limits off.
fn with(setup: &str) -> Interp {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(setup).expect("setup");
    it
}

/// Steps one run of `src` takes (counted only while some limit is set).
fn steps_of(setup: &str, src: &str) -> u64 {
    let mut it = with(setup);
    it.set_limits(steps(u64::MAX / 2)).expect("no memory limit");
    it.run_str(src).expect("runs");
    it.steps_used()
}

/// What a refused call must leave alone: the operand stack, the path as
/// `pathforall` counts it and its box, the CTM, the line settings, and the
/// page, as text.
fn state(it: &mut Interp) -> String {
    it.set_limits(Limits::none()).expect("no limits");
    it.capture_stdout();
    it.run_str(
        "count /n exch def n = 0 1 n 1 sub { n 1 sub exch sub index dup type /integertype eq { =only } { type =only } ifelse ( ) print } for \
         matrix currentmatrix ==only currentlinewidth =only currentlinecap =only currentdash exch ==only =only (\\n) print \
         { pathbbox 4 { =only ( ) print } repeat currentpoint = = } stopped { (nopath) = } if \
         0 { pop pop 1 add } { pop pop 1 add } { 6 { pop } repeat 1 add } { 1 add } pathforall =",
    )
    .expect("state");
    let mut s = String::from_utf8_lossy(it.captured_stdout()).into_owned();
    let page: u64 = it.gfx().pixmap.data().iter().map(|b| u64::from(*b)).sum();
    s.push_str(&format!("page {page}"));
    s
}

/// `operands op` under `limits` must stop with `want`, blamed on `op`, and
/// leave the state as `state` saw it before.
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
        "{src}: operands, path and page as they were"
    );
}

/// 200,000 line segments in a row on one scanline.
fn lines(pairs: u32) -> String {
    format!(
        "newpath 5 5 moveto {pairs} {{ 90 0 rlineto -90 0 rlineto }} repeat 3 setlinewidth 1 setlinecap"
    )
}

/// One line 4000 long, dashed `on` on and `on` off: some 40,000 dashes at
/// 0.05, a quarter of that at 0.2.
fn dashed(on: &str) -> String {
    format!("newpath 5 5 moveto 4000 5 lineto 3 setlinewidth 1 setlinecap [{on} {on}] 0 setdash")
}

/// The same line as a user path, for `ustroke`.
const LONG_UP: &str =
    "/up { -100000 -100000 100000 100000 setbbox 5 5 moveto 4000 5 lineto } cvlit def";

#[test]
fn a_stroke_is_charged_for_the_segments_the_stroker_gets() {
    // 200,000 lines are 1562 steps priced (8 units a line), and the walks
    // that drop zero-length segments add under 400: over 1500 only with the
    // price. 4 times the segments, 4 times the steps.
    let small = steps_of(&lines(100_000), "stroke");
    let big = steps_of(&lines(400_000), "stroke");
    assert!(small >= 1500, "{small} steps for 200,000 lines");
    assert!(big >= 3 * small, "in proportion: {big} against {small}");
    let up = steps_of(
        &format!(
            "{} /up {{ -1e6 -1e6 1e6 1e6 setbbox 5 5 moveto 100000 {{ 90 0 rlineto -90 0 rlineto }} repeat }} cvlit def",
            "newpath 3 setlinewidth"
        ),
        "up ustroke",
    );
    assert!(up >= 1500, "ustroke: {up}");
}

#[test]
fn a_dash_pattern_is_charged_for_the_dashes_it_makes() {
    // A line of 4000 under a dash of 0.05 is 40,000 pairs, 160,000 units, 156
    // steps; the same under 0.2 a quarter of that. No segment count shows it:
    // the path is one line.
    let fine = steps_of(&dashed("0.05"), "stroke");
    let coarse = steps_of(&dashed("0.2"), "stroke");
    assert!(fine >= 100, "{fine}");
    assert!(fine >= 3 * coarse, "in proportion: {fine} against {coarse}");
    let up = steps_of(
        &format!("{LONG_UP} 3 setlinewidth [0.05 0.05] 0 setdash"),
        "up ustroke",
    );
    assert!(up >= 100, "ustroke: {up}");
    let rect = steps_of(
        "3 setlinewidth [0.05 0.05] 0 setdash",
        "5 5 4000 4 rectstroke",
    );
    assert!(rect >= 100, "rectstroke: {rect}");
}

#[test]
fn a_step_limit_stops_every_stroke_inside_it_and_leaves_everything() {
    let dash = "[0.05 0.05] 0 setdash";
    for (setup, operands, op) in [
        (dashed("0.05"), "77", "stroke"),
        (lines(100_000), "77", "stroke"),
        (
            format!("{LONG_UP} 3 setlinewidth 1 setlinecap {dash}"),
            "77 up",
            "ustroke",
        ),
        (
            format!("newpath 5 5 moveto 6 6 lineto 3 setlinewidth {dash}"),
            "77 5 5 4000 4",
            "rectstroke",
        ),
    ] {
        refused(&setup, operands, op, steps(50), PsError::StepsExceeded);
    }
}

#[test]
fn an_anisotropic_pen_is_priced_before_it_is_built() {
    // A pen in pen space (a CTM scaled 20 by 1) copies and maps the path
    // before it strokes it: the price comes first.
    refused(
        &format!("{} 20 1 scale", dashed("0.05")),
        "77",
        "stroke",
        steps(50),
        PsError::StepsExceeded,
    );
    refused(
        &format!("{} 20 1 scale", lines(100_000)),
        "77",
        "stroke",
        steps(300),
        PsError::StepsExceeded,
    );
}

#[test]
fn a_sub_pixel_pen_is_priced_before_it_is_built() {
    refused(
        &format!("{} 0.2 setlinewidth", dashed("0.05")),
        "77",
        "stroke",
        steps(50),
        PsError::StepsExceeded,
    );
    refused(
        &format!("{} 0 setlinewidth", dashed("0.05")),
        "77",
        "stroke",
        steps(50),
        PsError::StepsExceeded,
    );
}
