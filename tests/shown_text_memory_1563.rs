//! Shown text (#1563) under the memory cap. The cap counts the whole
//! process's heap, so this is a test binary of its own, as
//! `tests/redraw_memory_1564.rs` and `tests/hit_regions_memory_1565.rs` are.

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

/// 32 768 one-glyph shows, each its own entry: the table is exactly full
/// (about 4.5 MB), made before any cap counts. The next glyph needs it to
/// double, which the probe asks of the cap before the glyph is painted.
const MANY: &str = "/Helvetica 8 selectfont 0 1 32767 { pop 2 20 moveto (x) show } for";

/// A glyph that would make the table grow past the cap is refused before it
/// is painted: the call errors, the page and the table are as they were, and
/// no large request was made. The same glyph with recording off is not
/// refused, so the refusal is the recording's.
#[test]
fn a_glyph_whose_record_would_pass_the_cap_is_refused_before_it_paints() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = Interp::with_page(50, 50).expect("valid page size");
    it.set_text_recording(true);
    it.run_str(MANY).expect("setup");
    assert_eq!(it.shown_text_count(), 32_768);
    let pixels = it.canvas_premultiplied_rgba8().to_vec();
    it.set_limits(Limits::none().with_max_memory(2 << 20))
        .expect("limits");
    take_largest();
    assert_eq!(
        it.run_str("2 40 moveto (W) show").unwrap_err(),
        PsError::MemoryExceeded
    );
    let largest = take_largest();
    assert!(largest < 1 << 20, "a {largest}-byte request");
    assert_eq!(it.shown_text_count(), 32_768);
    assert_eq!(
        it.canvas_premultiplied_rgba8(),
        &pixels[..],
        "nothing painted"
    );
    // The same show with recording off passes under the same cap.
    it.clear_operands();
    it.set_text_recording(false);
    it.run_str("2 40 moveto (W) show").expect("not recording");
    assert_ne!(it.canvas_premultiplied_rgba8(), &pixels[..]);
    // With room, recording works again.
    it.set_text_recording(true);
    it.set_limits(Limits::none().with_max_memory(256 << 20))
        .expect("limits");
    it.run_str("2 30 moveto (W) show").expect("within the cap");
    assert_eq!(it.shown_text_count(), 1);
}

/// The accessor's copy is asked of the cap first: refused, it is
/// `MemoryExceeded` and no copy was made.
#[test]
fn reading_the_text_over_the_cap_is_refused() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = Interp::with_page(50, 50).expect("valid page size");
    it.set_text_recording(true);
    it.run_str(MANY).expect("setup");
    it.set_limits(Limits::none().with_max_memory(1 << 20))
        .expect("limits");
    take_largest();
    assert_eq!(it.shown_text().unwrap_err(), PsError::MemoryExceeded);
    let largest = take_largest();
    assert!(largest < 1 << 20, "a {largest}-byte request");
    it.set_limits(Limits::none().with_max_memory(256 << 20))
        .expect("limits");
    assert_eq!(it.shown_text().expect("within the cap").len(), 32_768);
}

/// The table asks for more room only when it is full. 32 768 entries fill a
/// table of that capacity exactly: the next glyph needs the table to double
/// (about 9 MB), which a 2 MiB cap refuses; with a slot free the same cap
/// is no obstacle.
#[test]
fn the_table_asks_for_room_only_on_a_doubling_boundary() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = Interp::with_page(50, 50).expect("valid page size");
    it.set_text_recording(true);
    it.run_str("/Helvetica 8 selectfont 0 1 32766 { pop 2 20 moveto (x) show } for")
        .expect("setup");
    assert_eq!(it.shown_text_count(), 32_767);
    it.set_limits(Limits::none().with_max_memory(2 << 20))
        .expect("limits");
    // One slot is free: the glyph fits under the cap.
    it.run_str("2 20 moveto (y) show")
        .expect("a free slot is no growth");
    assert_eq!(it.shown_text_count(), 32_768);
    // Now the table is full: the next glyph would double it.
    assert_eq!(
        it.run_str("2 21 moveto (z) show").unwrap_err(),
        PsError::MemoryExceeded
    );
    assert_eq!(it.shown_text_count(), 32_768);
}
