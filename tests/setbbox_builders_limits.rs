//! `rectfill` and `rectstroke` of a `setbbox` box under the step limit
//! (#1264, third slice): where gs takes the empty current path to build the
//! rectangles on, each corner is looked at against the box, a step per 256
//! rectangles, and a call over its limit is refused inside the operator with
//! the operands, the path, the box and the page as they were.

use pscat::{Interp, Limits, PsError};

fn steps(n: u64) -> Limits {
    Limits::none().with_max_steps(n)
}

/// 400,000 rectangles in an array, a box around them, and a CTM that makes
/// `rectfill` build a path.
const SETUP: &str = "/r 1600000 array def 0 1 1599999 { r exch 1 put } for \
     newpath -1e6 -1e6 1e6 1e6 setbbox 100 100 translate 45 rotate";

fn with(setup: &str) -> Interp {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(setup).expect("setup");
    it
}

fn steps_of(op: &str) -> u64 {
    let mut it = with(SETUP);
    it.set_limits(steps(u64::MAX / 2)).expect("limits");
    it.run_str(&format!("r {op}")).expect("runs");
    it.steps_used()
}

#[test]
fn the_corners_of_every_rectangle_are_charged_and_a_limit_stops_the_call() {
    // 400,000 rectangles: 1562 steps for the gate alone.
    let n = steps_of("rectfill");
    assert!(n >= 1500, "rectfill: {n}");
    let n = steps_of("rectstroke");
    assert!(n >= 1500, "rectstroke: {n}");
    for op in ["rectfill", "rectstroke"] {
        let mut it = with(SETUP);
        it.set_limits(steps(500)).expect("limits");
        let err = it
            .run_str(&format!("77 r {op} 1 pop"))
            .expect_err("over the limit");
        assert_eq!(err, PsError::StepsExceeded, "{op}");
        let report = it.error_report(&err);
        assert!(
            report.contains(&format!("OffendingCommand: {op};")),
            "{op}: inside the operator: {report}"
        );
        // The box is still there: a point past it is still refused.
        it.set_limits(Limits::none()).expect("none");
        it.capture_stdout();
        it.run_str("count = { 2e6 2e6 moveto } stopped = clear")
            .expect("state");
        assert_eq!(
            it.captured_stdout(),
            b"2\ntrue\n",
            "{op}: operands and box kept"
        );
    }
}

#[test]
fn a_rectilinear_fill_is_not_charged_for_the_box() {
    // The CTM is a rotation of 90 degrees: gs builds no path, so the box is
    // not looked at and the gate costs nothing.
    let mut it = with(
        "/r 4000 array def 0 1 3999 { r exch 1 put } for newpath -1e6 -1e6 1e6 1e6 setbbox 90 rotate",
    );
    it.set_limits(steps(u64::MAX / 2)).expect("limits");
    let before = it.steps_used();
    it.run_str("r rectfill").expect("runs");
    // 1000 rectangles are not 3 steps of gate, and a fill of them is cheap.
    assert!(
        it.steps_used() - before < 40,
        "{}",
        it.steps_used() - before
    );
}
