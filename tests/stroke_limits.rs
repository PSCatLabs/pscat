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

/// One curve of 1e8 under a pen 1e6 wide: priced as one curve (64 units), and
/// the stroker makes millions of segments of it.
const WIDE: &str =
    "1000000 setlinewidth newpath 0 0 moveto 0 100000000 100000000 -100000000 100000000 0 curveto";

#[test]
fn what_the_stroker_made_is_charged_not_only_what_it_was_priced_at() {
    // Codex, PR #1460, for `strokepath`: a price that undercuts the output.
    // 2.7 million outline segments are some 2600 steps, a curve priced at
    // 64 units a step or so.
    let n = steps_of(WIDE, "stroke");
    assert!(n >= 2000, "{n}");
    refused(WIDE, "77", "stroke", steps(1000), PsError::StepsExceeded);
    refused(
        &format!("{WIDE} 20 1 scale"),
        "77",
        "stroke",
        steps(1000),
        PsError::StepsExceeded,
    );
    let up = "/up { -1e9 -1e9 1e9 1e9 setbbox 0 0 moveto 0 100000000 100000000 -100000000 100000000 0 curveto } cvlit def 1000000 setlinewidth";
    assert!(steps_of(up, "up ustroke") >= 2000);
    refused(up, "77 up", "ustroke", steps(1000), PsError::StepsExceeded);
}

#[test]
fn a_dashed_hairline_is_charged_what_the_dasher_made() {
    // Under a pixel the dasher is run here and its pieces measured; the
    // price (a dash 2 units) and the measure (a line 1 element) both count.
    let setup = "newpath 5 5 moveto 4000 5 lineto 0.5 setlinewidth [0.05 0.05] 0 setdash";
    assert!(steps_of(setup, "stroke") >= 100);
    refused(setup, "77", "stroke", steps(50), PsError::StepsExceeded);
}

#[test]
fn the_clock_stops_a_stroke_of_a_hundred_thousand_huge_curves_inside_it() {
    // The stroker is handed a group of subpaths at a time and the clock looked
    // at between: one call over the whole path would run for minutes.
    let setup = "newpath 100000 { 0 0 moveto 600 700 -300 900 612 792 curveto \
                 0 792 lineto closepath } repeat 3 setlinewidth";
    common::within_cpu_budget(
        "stroke stopped by the clock",
        std::time::Duration::from_secs(5),
        1,
        || {
            refused(
                setup,
                "77",
                "stroke",
                Limits::none().with_max_time(std::time::Duration::from_millis(200)),
                PsError::TimeExceeded,
            );
        },
    );
}

/// Every route a stroke can take, as a program: a pen over a pixel (round,
/// miter and dashed, many subpaths), a pixel or under (hairline, dashed), a pen
/// in pen space and a sub-pixel pen in pen space, and a curve the price
/// undercuts. For each, the whole charge is what the call costs, and a limit
/// one under it stops the call inside the operator with the page unpainted:
/// a charge left out of the total, or the look at the total before painting,
/// would let it through.
#[test]
fn every_route_is_held_to_its_whole_charge() {
    let zigzag = "newpath 5 5 moveto 2000 { 90 0 rlineto -90 0 rlineto } repeat";
    // 100,000 subpaths of 0.01: the dasher makes a dash of each, which the
    // price (a length over a period) cannot see.
    let specks = "newpath 100000 { 5 5 moveto 5.01 5 lineto } repeat";
    for (what, setup) in [
        ("round pen", format!("{zigzag} 3 setlinewidth")),
        (
            "miter, square caps, dashed",
            format!("{zigzag} 3 setlinewidth 0 setlinejoin 2 setlinecap [3 1] 0 setdash"),
        ),
        ("hairline", format!("{zigzag} 0.5 setlinewidth")),
        ("zero width", format!("{zigzag} 0 setlinewidth")),
        (
            "hairline, dashed",
            format!("{zigzag} 0.5 setlinewidth [3 1] 0 setdash"),
        ),
        (
            "specks, dashed",
            format!("{specks} 3 setlinewidth [0.005 0.005] 0 setdash"),
        ),
        (
            "specks, hairline dashed",
            format!("{specks} 0.5 setlinewidth [0.005 0.005] 0 setdash"),
        ),
        ("pen space", format!("{zigzag} 3 setlinewidth 5 1 scale")),
        (
            "pen space, dashed",
            format!("{zigzag} 3 setlinewidth [3 1] 0 setdash 5 1 scale"),
        ),
        (
            "sub-pixel pen in pen space",
            format!("{zigzag} 0.9 setlinewidth 1 0.3 scale"),
        ),
        (
            "sub-pixel pen in pen space, dashed",
            format!("{zigzag} 0.9 setlinewidth [3 1] 0 setdash 1 0.3 scale"),
        ),
        ("a priced curve", WIDE.to_string()),
    ] {
        let n = steps_of(&setup, "stroke");
        // The figures at the time, less 3%: a charge dropped from a route
        // moves it by more than that, and the limit one under its own total
        // below could not tell (it is the total of whatever is charged).
        let floor = match what {
            "round pen" => 61,
            "miter, square caps, dashed" => 1256,
            "hairline" => 41,
            "zero width" => 41,
            "hairline, dashed" => 557,
            "specks, dashed" => 2842,
            "specks, hairline dashed" => 2275,
            "pen space" => 68,
            "pen space, dashed" => 355,
            "sub-pixel pen in pen space" => 53,
            "sub-pixel pen in pen space, dashed" => 1019,
            "a priced curve" => 2568,
            _ => unreachable!("{what}"),
        };
        assert!(n >= floor, "{what}: {n} steps, over {floor} expected");
        refused(&setup, "77", "stroke", steps(n - 2), PsError::StepsExceeded);
    }
}

#[test]
fn a_price_over_the_limit_is_refused_before_the_stroker_runs() {
    // One subpath of a million page-sized curves is a single group, a single
    // stroker call that runs for 20 seconds: it is refused on its price,
    // 64 million units or 62,000 steps, before it runs (that the price is
    // looked at first, ahead of any walk, is `the_price_is_looked_at_before_anything_is_made`
    // in `src/gfx.rs`).
    let setup =
        "newpath 0 0 moveto 1000000 { 300 0 300 700 600 700 curveto } repeat 3 setlinewidth";
    common::within_cpu_budget(
        "stroke refused by its price",
        std::time::Duration::from_secs(3),
        1,
        || refused(setup, "77", "stroke", steps(1000), PsError::StepsExceeded),
    );
}
