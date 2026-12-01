//! An extreme stroke is held to the limits (#1522, #1527's list): the memory
//! cap refuses one that goes to the coverage rasteriser before it paints, and
//! the work of one that runs is charged. Alone in its file because the memory
//! cap counts the whole process, so a neighbouring test's heap would count.

use pscat::{Interp, Limits, PsError};
use std::time::Duration;

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

fn ink(px: &[u8]) -> usize {
    px.chunks_exact(4).filter(|p| p[0] < 250).count()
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
