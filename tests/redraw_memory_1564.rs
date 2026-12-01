//! `Interp::redraw`'s copy of the canvas under the memory cap (#1564). The cap
//! counts the whole process's heap, so this is a test binary of its own, as
//! `tests/host_api_memory_1407.rs` is.

use std::sync::Mutex;

use pscat::{Interp, Limits, PsError};

/// The cap counts the whole process's heap, so these tests must not overlap.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

/// The page copy is an allocation of the host's program's budget: refused
/// before it is made, with the picture still on the canvas, where
/// `redraw_named` (which copies nothing) works under the same cap.
#[test]
fn the_page_copy_is_held_to_the_memory_cap() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // A 4 MB canvas, made before the cap starts counting.
    let mut it = Interp::with_page(1000, 1000).expect("valid page size");
    it.run_str("/redraw { 0 0 500 500 rectfill } def")
        .expect("setup");
    it.set_limits(Limits::none().with_max_memory(3 << 20))
        .expect("limits");
    it.redraw_named("redraw", &[])
        .expect("drawing copies nothing");
    assert_eq!(it.redraw(&[]).unwrap_err(), PsError::MemoryExceeded);
    // The bottom-left pixel is inside the rectangle.
    let at = 999 * 1000 * 4;
    assert_eq!(
        &it.canvas_premultiplied_rgba8()[at..at + 4],
        &[0, 0, 0, 255]
    );
    // Room for the copy: it is made.
    it.set_limits(Limits::none().with_max_memory(32 << 20))
        .expect("limits");
    let page = it.redraw(&[]).expect("within the cap");
    assert_eq!((page.width(), page.height()), (1000, 1000));
}
