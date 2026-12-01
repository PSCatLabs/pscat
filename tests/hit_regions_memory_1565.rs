//! Hit regions (#1565) under the memory cap. The cap counts the whole
//! process's heap, so this is a test binary of its own, as
//! `tests/redraw_memory_1564.rs` is.

use std::sync::Mutex;

use pscat::{Interp, Limits, PsError};

/// The cap counts the whole process's heap, so these tests must not overlap.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The tracking allocator, remembering the largest single request since the
/// last `take_largest`: a copy refused after it was made is seen here.
struct Watching;

static LARGEST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn note_request(size: usize) {
    LARGEST.fetch_max(size, std::sync::atomic::Ordering::Relaxed);
}

fn take_largest() -> usize {
    LARGEST.swap(0, std::sync::atomic::Ordering::Relaxed)
}

// SAFETY: every call is passed to the tracking allocator unchanged.
unsafe impl std::alloc::GlobalAlloc for Watching {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        note_request(l.size());
        unsafe { pscat::TrackingAllocator.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: std::alloc::Layout) -> *mut u8 {
        note_request(l.size());
        unsafe { pscat::TrackingAllocator.alloc_zeroed(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        unsafe { pscat::TrackingAllocator.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, n: usize) -> *mut u8 {
        note_request(n);
        unsafe { pscat::TrackingAllocator.realloc(p, l, n) }
    }
}

#[global_allocator]
static ALLOC: Watching = Watching;

/// The first pixel's colour, premultiplied RGBA.
fn first_pixel(it: &Interp) -> [u8; 4] {
    let px = it.canvas_premultiplied_rgba8();
    [px[0], px[1], px[2], px[3]]
}

/// The copy of the path is asked of the cap before it is made. Refused, the
/// tag leaves its operand, the page's regions, and the page a `showpage`
/// finished (whose erase is still pending) as they were.
#[test]
fn a_tag_over_the_cap_is_refused_and_changes_nothing() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = Interp::with_page(100, 100).expect("valid page size");
    // A black page, finished, with a region; then a path of 400 001
    // segments (about 11 MB to copy), all made before the cap counts.
    it.run_str(
        "0 0 100 100 rectfill
         newpath 0 0 moveto 100 0 lineto 100 100 lineto closepath /old hitregion
         showpage
         newpath 0 0 moveto 0 1 400000 { 100 mod dup lineto } for",
    )
    .expect("setup");
    assert_eq!(first_pixel(&it), [0, 0, 0, 255]);
    assert_eq!(it.hit_region_count(), 1);
    it.set_limits(Limits::none().with_max_memory(2 << 20))
        .expect("limits");
    take_largest();
    assert_eq!(
        it.run_str("/big hitregion").unwrap_err(),
        PsError::MemoryExceeded
    );
    // Refused before the copy was made, not after.
    let largest = take_largest();
    assert!(largest < 1 << 20, "a {largest}-byte request");
    assert_eq!(it.operand_count(), 1);
    assert_eq!(it.hit_region_count(), 1);
    assert_eq!(it.hit_regions_at(99.5, 0.5).expect("query"), ["old"]);
    assert_eq!(first_pixel(&it), [0, 0, 0, 255]);
    it.clear_operands();
    // Room for the copy: it is made, and the new page begins.
    it.set_limits(Limits::none().with_max_memory(64 << 20))
        .expect("limits");
    it.run_str("/big hitregion").expect("within the cap");
    assert_eq!(it.hit_region_count(), 1);
    assert_eq!(first_pixel(&it), [255, 255, 255, 255]);
}

/// The query's copy of a region's path near the point is asked of the cap
/// too: refused, it is `MemoryExceeded`, not an allocation past the cap.
#[test]
fn a_query_over_the_cap_is_refused() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = Interp::with_page(100, 100).expect("valid page size");
    // One subpath of 400 001 segments: the query copies all of it.
    it.run_str(
        "newpath 0 0 moveto 0 1 400000 { 100 mod dup 0.5 add lineto } for
         closepath /big hitregion newpath",
    )
    .expect("setup");
    it.set_limits(Limits::none().with_max_memory(2 << 20))
        .expect("limits");
    take_largest();
    assert_eq!(
        it.hit_regions_at(50.5, 50.5).unwrap_err(),
        PsError::MemoryExceeded
    );
    let largest = take_largest();
    assert!(largest < 1 << 20, "a {largest}-byte request");
    it.set_limits(Limits::none().with_max_memory(64 << 20))
        .expect("limits");
    it.hit_regions_at(50.5, 50.5).expect("within the cap");
}
