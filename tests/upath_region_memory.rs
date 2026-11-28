//! The memory limit for the region forms of the hit tests and for encoded
//! user paths (#1264, second slice). It counts the whole process's heap, so
//! it lives in a test binary of its own with one test, as `limits_memory.rs`
//! does, and installs the tracking allocator the `pscat` binary does.

use std::time::Duration;

use pscat::{Interp, Limits, PsError};

mod common;

/// The tracking allocator, remembering the largest single request made since
/// the last `take_largest`: a mask or a copy that is asked for and freed within
/// microseconds is seen by no sampling thread, but not by this.
struct Watching;

static LARGEST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn note_request(size: usize) {
    LARGEST.fetch_max(size, std::sync::atomic::Ordering::Relaxed);
}

/// The largest request since the last call.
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

const MIB: usize = 1 << 20;

/// Run `f` while another thread watches the heap: the most it grew past where
/// it started, as that thread saw it, and `f`'s result (the tracking allocator
/// has no peak of its own).
fn peak_growth<R>(f: impl FnOnce() -> R) -> (usize, R) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let base = pscat::memtrack::live_bytes();
    let (stop, peak) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicUsize::new(0)),
    );
    let watcher = {
        let (stop, peak) = (stop.clone(), peak.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let grown = pscat::memtrack::live_bytes().saturating_sub(base);
                peak.fetch_max(grown, Ordering::Relaxed);
                std::thread::sleep(Duration::from_micros(100));
            }
        })
    };
    let r = f();
    stop.store(true, Ordering::Relaxed);
    watcher.join().expect("watcher");
    (peak.load(Ordering::Relaxed), r)
}

/// The operand stack, the path and the CTM as text.
fn state(it: &mut Interp) -> String {
    it.set_limits(Limits::none()).expect("no limits");
    it.capture_stdout();
    it.run_str(
        "count /n exch def n = 0 1 n 1 sub { n 1 sub exch sub index dup type /integertype eq \
         { =only } { type =only } ifelse ( ) print } for matrix currentmatrix ==only \
         { pathbbox 4 { =only ( ) print } repeat currentpoint = = } stopped { (nopath) = } if \
         0 { pop pop 1 add } { pop pop 1 add } { 6 { pop } repeat 1 add } { 1 add } pathforall =",
    )
    .expect("state");
    String::from_utf8_lossy(it.captured_stdout()).into_owned()
}

const RING: &str = "newpath 0 0 moveto 4000 0 lineto 4000 4000 lineto 0 4000 lineto closepath \
                    100 100 moveto 100 3900 lineto 3900 3900 lineto 3900 100 lineto closepath";

const PATHS: &str = "/ap { -10000 -10000 10000 10000 setbbox 200 200 moveto 3800 200 lineto \
                          3800 3800 lineto 200 3800 lineto closepath } cvlit def \
                     /ring { -10000 -10000 10000 10000 setbbox 0 0 moveto 4000 0 lineto \
                          4000 4000 lineto 0 4000 lineto closepath 100 100 moveto 100 3900 lineto \
                          3900 3900 lineto 3900 100 lineto closepath } cvlit def \
                     /diag { -10000 -10000 10000 10000 setbbox 0 0 moveto 4000 4000 lineto } cvlit def \
                     /below { -10000 -10000 10000 10000 setbbox 2000 100 moveto 3900 100 lineto \
                          3900 1900 lineto 2000 1900 lineto closepath } cvlit def";

/// `operands op` refused for the heap: the error, the heap that grew no
/// further than the cap says, and the stack, path and CTM as they were.
fn refused_for_memory(
    setup: &str,
    operands: &str,
    op: &str,
    cap: usize,
    biggest: usize,
    err: PsError,
) {
    let mut it = Interp::new();
    it.run_str(&format!("{PATHS} {setup} {operands}"))
        .expect("setup");
    let before = state(&mut it);
    it.set_limits(Limits::none().with_max_memory(cap))
        .expect("the allocator is installed");
    take_largest();
    let r = it.run_str(op);
    let largest = take_largest();
    assert_eq!(r, Err(err.clone()), "{operands} {op}");
    assert!(
        largest <= biggest,
        "{operands} {op}: {} KiB was asked of the allocator, more than the {} KiB it may",
        largest / 1024,
        biggest / 1024
    );
    assert_eq!(state(&mut it), before, "{operands} {op}: as it was");
}

#[test]
fn region_tests_and_encoded_paths_ask_the_heap_before_they_allocate() {
    assert!(pscat::memtrack::installed());
    let held = vec![1u8; 1 << 20];
    assert!(pscat::memtrack::live_bytes() > 0);
    drop(held);

    // The masks of a tile (two and a comparison buffer, 1 MiB each, and what
    // the rasteriser keeps) are asked of a 1 MiB cap before they are made, by
    // every region form.
    for (setup, operands, op) in [
        (RING, "77 ap", "infill"),
        (RING, "77 ap", "ineofill"),
        (
            "newpath 0 0 moveto 4000 4000 lineto",
            "77 below",
            "instroke",
        ),
        ("", "77 ap ring", "inufill"),
        ("", "77 ap ring", "inueofill"),
        ("", "77 2 setlinewidth below diag", "inustroke"),
    ] {
        // Not a mask's worth (3 MiB) past the cap: refused before they are made.
        // A mask is 1 MiB: nothing near that is asked of the allocator.
        refused_for_memory(setup, operands, op, MIB, 64 * 1024, PsError::MemoryExceeded);
    }

    // However large the overlap, the tiles stay the same size: an aperture
    // a billion on a side under a 16 MiB cap runs until the clock stops it,
    // never into the cap, and the heap stays within it.
    let setup = "newpath 0 0 moveto 1000000000 0 lineto 1000000000 1000000000 lineto \
                 0 1000000000 lineto closepath 50000000 50000000 moveto 50000000 950000000 lineto \
                 950000000 950000000 lineto 950000000 50000000 lineto closepath \
                 /huge { -2000000000 -2000000000 2000000000 2000000000 setbbox 100000000 100000000 \
                 moveto 900000000 100000000 lineto 900000000 900000000 lineto 100000000 900000000 \
                 lineto closepath } cvlit def";
    {
        let mut it = Interp::new();
        it.run_str(&format!("{setup} 77 huge")).expect("setup");
        it.set_limits(
            Limits::none()
                .with_max_memory(16 * MIB)
                .with_max_time(Duration::from_millis(300)),
        )
        .expect("the allocator is installed");
        let (peak, r) = peak_growth(|| it.run_str("infill"));
        assert_eq!(r, Err(PsError::TimeExceeded));
        assert!(peak < 16 * MIB + 8 * MIB, "{} MiB", peak / MIB);
    }

    // An encoded user path of a million `lineto`s (a data array of two
    // million numbers, and 4,484 pairs of bytes of `223 x lineto`) is asked of
    // the heap as it runs, a chunk of operators at a time: a 16 MiB cap stops
    // it with the path as it was, the heap never past the cap by more than a
    // chunk.
    let build = "/d 2000010 array def 0 1 2000009 { d exch 5 put } for \
                 d 0 0 put d 1 0 put d 2 1000000 put d 3 1000000 put \
                 /ops 8970 string def ops 0 (\\000\\001) putinterval \
                 2 2 8968 { ops exch (\\377\\003) putinterval } for \
                 /enc [d ops] def newpath 1 1 moveto 2 2 lineto";
    refused_for_memory(
        build,
        "77 enc",
        "uappend",
        16 * MIB,
        16 * MIB,
        PsError::MemoryExceeded,
    );
    refused_for_memory(
        build,
        "77 enc",
        "ufill",
        16 * MIB,
        16 * MIB,
        PsError::MemoryExceeded,
    );
    refused_for_memory(
        build,
        "77 5 5 enc",
        "inufill",
        16 * MIB,
        16 * MIB,
        PsError::MemoryExceeded,
    );

    // With room, the same path is appended whole.
    let mut it = Interp::new();
    it.run_str(&format!("{build} enc uappend"))
        .expect("appends under no limit");
    it.capture_stdout();
    it.run_str(
        "0 { pop pop 1 add } { pop pop 1 add } { 6 { pop } repeat 1 add } { 1 add } pathforall =",
    )
    .expect("path");
    assert_eq!(it.captured_stdout(), b"999935\n");
}
