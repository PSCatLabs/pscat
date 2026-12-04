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

const MANY: &str = "/Helvetica 8 selectfont 0 1 32767 { pop 2 20 moveto (x) show } for";

/// A page of 32 768 strings, then a second page: the copy of the first is
/// some 4 MB in one `Vec`, which the cap refuses before it is made (the
/// largest request stays small), by the per-page list and by the JSON alike;
/// the live page still answers, and with the cap lifted so does everything.
#[test]
fn the_copy_of_a_big_page_is_refused_before_it_is_made() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = Interp::with_page(50, 50).expect("valid page size");
    it.set_text_recording(true);
    it.run_str(&format!("{MANY} showpage 2 20 moveto (y) show"))
        .expect("setup");
    assert_eq!(it.pages().len(), 2);
    it.set_limits(Limits::none().with_max_interp_memory(1 << 20))
        .expect("limits");
    take_largest();
    assert_eq!(it.shown_text_pages().unwrap_err(), PsError::MemoryExceeded);
    assert!(take_largest() < 1 << 20, "a large request was made");
    assert_eq!(it.shown_text_json().unwrap_err(), PsError::MemoryExceeded);
    assert!(take_largest() < 1 << 20, "a large request was made");
    assert_eq!(it.shown_text().expect("live page").len(), 1);
    it.set_limits(Limits::none()).expect("lift");
    let pages = it.shown_text_pages().expect("all");
    assert_eq!((pages[0].len(), pages[1].len()), (32_768, 1));
}

/// Strings that never reach the page are not kept: a list scrolled far off
/// it holds one dead string at a time, so the table never grows (no large
/// request) however many are drawn.
#[test]
fn strings_off_the_page_do_not_fill_the_table() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = Interp::with_page(50, 50).expect("valid page size");
    it.set_text_recording(true);
    take_largest();
    it.run_str("/Helvetica 8 selectfont 0 1 32767 { pop 500 500 moveto (x) show } for")
        .expect("draw");
    assert_eq!(it.shown_text_count(), 0);
    assert!(take_largest() < 64 << 10, "the table grew");
}

/// A Type 3 glyph procedure that emits a page between the look at the limit
/// and the push seals the log, so the glyph starts an entry the look must
/// have counted: with the table full the second glyph is refused before it
/// paints (no table-doubling request is made), where a look that assumed the
/// glyph joined the last string would let the push double the table unasked.
#[test]
fn a_glyph_that_seals_the_log_does_not_double_the_table_unasked() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = Interp::with_page(50, 50).expect("valid page size");
    it.set_text_recording(true);
    it.run_str(&format!(
        "{} /B 8 dict def B begin
           /FontName /B def /FontType 3 def /FontMatrix [0.001 0 0 0.001 0 0] def
           /FontBBox [0 -100 1000 900] def /Encoding 256 array def
           0 1 255 {{ Encoding exch /.notdef put }} for
           Encoding 65 /A put Encoding 66 /B put
           /BuildGlyph {{ pop /g exch def 1000 0 0 -100 1000 900 setcachedevice
                         0 0 500 500 rectfill g /B eq {{ copypage }} if }} def
         end /B B definefont pop",
        MANY.replace("32767", "32766")
    ))
    .expect("setup");
    assert_eq!(it.shown_text_count(), 32_767);
    it.set_limits(Limits::none().with_max_interp_memory(2 << 20))
        .expect("limits");
    take_largest();
    // The first glyph takes the last free slot; the second finds the table
    // full and is refused before its procedure runs `copypage`.
    let err = it
        .run_str("/B 8 selectfont 2 30 moveto (AB) show")
        .unwrap_err();
    assert_eq!(err, PsError::MemoryExceeded);
    assert!(take_largest() < 1 << 20, "the table was doubled");
}

/// With recording off, the per-page lists are still one empty `Vec` a page:
/// the outer list is asked of the cap before it is made (Codex, round 1).
#[test]
fn the_empty_lists_of_a_recording_off_document_are_asked_of_the_cap() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = Interp::with_page(10, 10).expect("valid page size");
    it.run_str("0 1 2999 { pop 0 0 5 5 rectfill showpage } for")
        .expect("setup");
    assert!(it.pages().len() >= 3000);
    it.set_limits(Limits::none().with_max_interp_memory(1 << 10))
        .expect("limits");
    assert_eq!(it.shown_text_pages().unwrap_err(), PsError::MemoryExceeded);
    assert_eq!(it.shown_text_json().unwrap_err(), PsError::MemoryExceeded);
    it.set_limits(Limits::none()).expect("lift");
    assert_eq!(it.shown_text_pages().expect("all").len(), it.pages().len());
}

/// With recording off the JSON still has a page object, a size and a list a
/// page, and asks the cap for them with the rest (Codex, round 1 of the
/// review of the PR): a cap that admits the outer list of `shown_text_pages`
/// does not admit the document built on it.
#[test]
fn the_json_of_a_recording_off_document_asks_for_its_page_objects() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = Interp::with_page(10, 10).expect("valid page size");
    it.run_str("0 1 2999 { pop 0 0 5 5 rectfill showpage } for")
        .expect("setup");
    // The smallest cap (to 16 KiB) that lets the lists be made.
    let mut cap = 1 << 10;
    loop {
        it.set_limits(Limits::none().with_max_interp_memory(cap))
            .expect("limits");
        if it.shown_text_pages().is_ok() {
            break;
        }
        cap += 16 << 10;
        assert!(cap < 64 << 20, "no cap admits the lists");
    }
    // 3000 pages are some 380 KB as a document and 72 KB as lists.
    it.set_limits(Limits::none().with_max_interp_memory(cap + (160 << 10)))
        .expect("limits");
    assert!(it.shown_text_pages().is_ok());
    assert_eq!(it.shown_text_json().unwrap_err(), PsError::MemoryExceeded);
    it.set_limits(Limits::none()).expect("lift");
    assert!(it.shown_text_json().is_ok());
}

/// What the JSON holds at once is asked of the cap as one sum (Codex, round
/// 2): the page copy, the live copy and the document are not each checked
/// against the same unspent room. 32 768 strings are some 30 MB as JSON worst
/// case, twice over for the page in progress (it is a page and the top-level
/// `strings`): a 12 MB cap passes each part alone and refuses the whole,
/// before anything big is made.
#[test]
fn the_json_asks_for_its_parts_together() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = Interp::with_page(50, 50).expect("valid page size");
    it.set_text_recording(true);
    it.run_str(MANY).expect("setup");
    it.set_limits(Limits::none().with_max_interp_memory(12 << 20))
        .expect("limits");
    take_largest();
    assert_eq!(it.shown_text_json().unwrap_err(), PsError::MemoryExceeded);
    assert!(take_largest() < 1 << 20, "a large request was made");
    // Each part alone fits.
    assert_eq!(it.shown_text_pages().expect("copy").len(), 1);
    // The page in progress is a page and the top-level `strings`: counted
    // once the estimate (some 31 MB) would pass a 45 MB cap, twice it does not.
    it.set_limits(Limits::none().with_max_interp_memory(45 << 20))
        .expect("limits");
    assert_eq!(it.shown_text_json().unwrap_err(), PsError::MemoryExceeded);
    it.set_limits(Limits::none().with_max_interp_memory(256 << 20))
        .expect("limits");
    assert!(it.shown_text_json().expect("json").len() > 1 << 20);
}
