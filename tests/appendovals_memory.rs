//! `.appendovals` under the memory cap (#1587). The cap counts the whole
//! process's heap, so this is a test binary of its own with one test.
//!
//! The path an `.appendovals` call will grow by is asked of the cap before
//! the path grows: a call that would take it past the cap is refused with
//! the path and the operands as they were, and the heap never grows by the
//! path it would have made.

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const MIB: usize = 1 << 20;

/// The most the heap grew past where it started while `f` ran, as a
/// watching thread saw it (spinning: the path a refused call grew is
/// gone within microseconds).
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
                std::hint::spin_loop();
            }
        })
    };
    let r = f();
    stop.store(true, Ordering::Relaxed);
    watcher.join().expect("watcher");
    (peak.load(Ordering::Relaxed), r)
}

#[test]
fn the_path_is_asked_of_the_cap_before_it_grows() {
    let mut it = Interp::new();
    // 400,000 ellipses: 2.4 million path segments, tens of MB of path.
    it.run_str("/r [ 400000 { 10 10 3 2 } repeat ] def newpath 1 1 moveto 5 5 lineto")
        .expect("setup");
    it.set_limits(Limits::none().with_max_memory(24 * MIB))
        .expect("the allocator is installed");
    let (peak, result) = peak_growth(|| it.run_str("77 r 4 0.5523 .appendovals"));
    assert_eq!(result, Err(PsError::MemoryExceeded));
    let report = it.error_report(&PsError::MemoryExceeded);
    assert!(
        report.contains("OffendingCommand: .appendovals;"),
        "refused by the operator: {report}"
    );
    // Asked after the path grew, the cap would still stop the call (at the
    // first look in the loop), but only once the heap held all of it.
    assert!(
        peak < 8 * MIB,
        "refused before the path grew: the heap grew {peak} bytes"
    );
    it.set_limits(Limits::none()).expect("no limits");
    it.capture_stdout();
    it.run_str(
        "count = 0 { pop pop 1 add } { pop pop 1 add } { 6 { pop } repeat 1 add } { 1 add } pathforall =",
    )
    .expect("state");
    assert_eq!(it.captured_stdout(), b"4\n2\n", "operands and path kept");

    // A call the cap has room for goes through.
    it.run_str("clear newpath").expect("clear");
    it.set_limits(Limits::none().with_max_memory(512 * MIB))
        .expect("the allocator is installed");
    it.run_str("r 4 0.5523 .appendovals").expect("fits");
}
