//! An extreme stroke is held to the limits (#1522, #1527's list): the memory
//! cap refuses one that goes to the coverage rasteriser before it paints, and
//! the work of one that runs is charged. Alone in its file because the memory
//! cap counts the whole process, so a neighbouring test's heap would count.

use pscat::{Interp, Limits, PsError};
use std::time::Duration;

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

fn ink(px: &[u8]) -> usize {
    px.as_chunks::<4>().0.iter().filter(|p| p[0] < 250).count()
}

#[test]
fn an_extreme_stroke_under_a_limit_is_stopped_and_leaves_the_page() {
    // 4000 x 4000: a stroke across it goes to the rasteriser (the path reaches
    // 1e10), whose mask is a byte a pixel (16 MB).
    let src = "2000 setlinewidth 0 0 moveto 1e10 1e10 lineto stroke";
    let limited = |mb: usize| {
        let mut it = Interp::with_page(4000, 4000).expect("page");
        it.quiet_stderr();
        it.set_limits(
            Limits::none()
                .with_max_steps(100_000_000)
                .with_max_time(Duration::from_secs(60))
                .with_max_memory(mb << 20),
        )
        .expect("limits");
        it
    };
    // 12 MB is under the 16 MB mask, so it is asked of the cap and refused.
    let mut it = limited(12);
    assert_eq!(ink(it.gfx().pixmap.data()), 0);
    let err = it.run_str(src).expect_err("the memory cap refuses it");
    assert!(
        matches!(err, PsError::Limitcheck | PsError::MemoryExceeded),
        "{err:?}: {}",
        it.error_report(&err)
    );
    assert_eq!(ink(it.gfx().pixmap.data()), 0, "the page is as it was");
    assert_eq!(it.poisoned(), None);

    // The same stroke with room paints, and its work is charged.
    let mut it = limited(256);
    it.run_str(src).expect("paints");
    assert!(ink(it.gfx().pixmap.data()) > 0);
    assert!(it.steps_used() > 0, "the work was counted");
}

/// The work the coverage rasteriser reports for an extreme stroke is charged
/// (#1527 items 6 and 7): the same path costs clearly more steps stroked than
/// as `strokepath`, which makes the outline but paints nothing. Dropping the
/// `work` that `stroke_limited_in` adds from `fill_coverage_limited` fails it.
#[test]
fn the_rasteriser_work_of_an_extreme_stroke_is_charged() {
    let path = "newpath 0 0 moveto 0 1 2999 { dup 1.3 mul 4000 lineto 1.3 mul 1 add 0 lineto } for \
                1e10 1e10 lineto 3 setlinewidth";
    let steps = |tail: &str| {
        let mut it = Interp::with_page(4000, 4000).expect("page");
        it.quiet_stderr();
        it.set_limits(
            Limits::none()
                .with_max_steps(1_000_000_000)
                .with_max_time(Duration::from_secs(120))
                .with_max_memory(1 << 30),
        )
        .expect("limits");
        it.run_str(&format!("{path} {tail}")).expect("runs");
        it.steps_used()
    };
    let (painted, outlined) = (steps("stroke"), steps("strokepath"));
    assert!(
        painted > outlined + 200,
        "the rasteriser's work is charged: stroke {painted}, strokepath {outlined}"
    );
}

/// A step limit that falls between the stroke's own work and that plus the
/// rasteriser's refuses the call before it paints (#1527 items 4 and 5): the
/// page is as it was whatever the limit.
#[test]
fn a_step_refusal_of_an_extreme_stroke_leaves_the_page() {
    let src = "newpath 0 0 moveto 0 1 10000 { dup 0.03 mul 900 lineto 0.03 mul 1 add 0 lineto } for \
               1e10 1e10 lineto 3 setlinewidth stroke";
    let run = |steps: u64| {
        let mut it = Interp::with_page(1000, 1000).expect("page");
        it.quiet_stderr();
        it.set_limits(
            Limits::none()
                .with_max_steps(steps)
                .with_max_time(Duration::from_secs(120))
                .with_max_memory(1 << 30),
        )
        .expect("limits");
        let r = it.run_str(src);
        (r, ink(it.gfx().pixmap.data()), it.steps_used())
    };
    let (r, painted, total) = run(u64::MAX / 2);
    r.expect("runs without a limit");
    assert!(painted > 0);
    let mut refused = 0;
    for tenth in 0..24 {
        // From 97% to 100% of the whole, in steps of 0.125%.
        let limit = total - total * 3 / 100 + total * tenth * 125 / 100_000;
        let (r, ink, _) = run(limit);
        if r == Err(PsError::StepsExceeded) {
            refused += 1;
            assert_eq!(
                ink, 0,
                "limit {limit} of {total} refused the call after it painted"
            );
        }
    }
    assert!(refused > 0, "no limit in the range refused the stroke");
}
