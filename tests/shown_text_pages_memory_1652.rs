//! The per-page text of #1652 under the memory cap. The cap counts the whole
//! process's heap, so this is a test binary of its own, as
//! `tests/shown_text_memory_1563.rs` is.

use std::sync::Mutex;

use pscat::{Interp, Limits, PsError};

/// The cap counts the whole process's heap, so these tests must not overlap.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The tracking allocator, remembering the largest single request since the
/// last `take_largest`: a copy made and then refused is seen here.
struct Watching;

static LARGEST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn take_largest() -> usize {
    LARGEST.swap(0, std::sync::atomic::Ordering::Relaxed)
}

// SAFETY: every call is passed to the tracking allocator unchanged.
unsafe impl std::alloc::GlobalAlloc for Watching {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        LARGEST.fetch_max(l.size(), std::sync::atomic::Ordering::Relaxed);
        unsafe { pscat::TrackingAllocator.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: std::alloc::Layout) -> *mut u8 {
        LARGEST.fetch_max(l.size(), std::sync::atomic::Ordering::Relaxed);
        unsafe { pscat::TrackingAllocator.alloc_zeroed(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        unsafe { pscat::TrackingAllocator.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, n: usize) -> *mut u8 {
        LARGEST.fetch_max(n, std::sync::atomic::Ordering::Relaxed);
        unsafe { pscat::TrackingAllocator.realloc(p, l, n) }
    }
}

#[global_allocator]
static ALLOC: Watching = Watching;

/// 4 000 pages of twenty strings each: the copy of every page is far past
/// the cap, and it is refused before it is made (no large request), by the
/// per-page list and by the JSON alike, then answers once the cap is lifted.
#[test]
fn the_copy_of_every_page_is_refused_before_it_is_made() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = Interp::with_page(20, 20).expect("valid page size");
    it.set_text_recording(true);
    it.run_str(
        "/Helvetica 4 selectfont
         0 1 1499 { 0 1 19 { 5 exch moveto (some text on a page) show } for showpage } for",
    )
    .expect("setup");
    let pages = it.pages().len();
    assert!(pages >= 1500);
    // 1500 pages of 20 strings: a copy is some 4 MB; the cap leaves 1 MiB.
    it.set_limits(Limits::none().with_max_interp_memory(1 << 20))
        .expect("limits");
    take_largest();
    assert_eq!(it.shown_text_pages().unwrap_err(), PsError::MemoryExceeded);
    assert!(take_largest() < 1 << 20, "a large request was made");
    assert_eq!(it.shown_text_json().unwrap_err(), PsError::MemoryExceeded);
    assert!(take_largest() < 1 << 20, "a large request was made");
    // A page's own list is small: the live page still answers.
    assert_eq!(it.shown_text().expect("live page").len(), 20);
    it.set_limits(Limits::none()).expect("lift");
    assert_eq!(it.shown_text_pages().expect("all").len(), pages);
}
