//! The memory limit for `stroke`, `ustroke` and `rectstroke` (#1264, third
//! slice). It counts the whole process's heap, so it lives in a test binary of
//! its own with one test, as `limits_memory.rs` does, and installs the
//! tracking allocator the `pscat` binary does.

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const MIB: usize = 1 << 20;

/// Run `f` while another thread watches the heap: the most it grew past where
/// it started, as that thread saw it, and `f`'s result.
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
                std::thread::sleep(std::time::Duration::from_micros(100));
            }
        })
    };
    let r = f();
    stop.store(true, Ordering::Relaxed);
    watcher.join().expect("watcher");
    (peak.load(Ordering::Relaxed), r)
}

/// What a refused call must leave alone, as text: the operands, the path, the
/// CTM, the line settings and the page.
fn state(it: &mut Interp) -> String {
    it.set_limits(Limits::none()).expect("no limits");
    it.capture_stdout();
    it.run_str(
        "count = matrix currentmatrix ==only currentlinewidth =only currentlinecap =only \
         { pathbbox 4 { =only ( ) print } repeat } stopped { (nopath) = } if \
         0 { pop pop 1 add } { pop pop 1 add } { 6 { pop } repeat 1 add } { 1 add } pathforall =",
    )
    .expect("state");
    let page: u64 = it.gfx().pixmap.data().iter().map(|b| u64::from(*b)).sum();
    format!(
        "{}page {page}",
        String::from_utf8_lossy(it.captured_stdout())
    )
}

/// `src` under a memory cap: refused with `MemoryExceeded` inside `op`, the
/// heap never more than 8 MiB past the cap, the state as it was.
fn refused_by_memory(setup: &str, operands: &str, op: &str, cap_mib: usize) {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(setup).expect("setup");
    it.run_str(operands).expect("operands");
    let before = state(&mut it);
    it.set_limits(Limits::none().with_max_memory(cap_mib * MIB))
        .expect("the allocator is installed");
    let (peak, r) = peak_growth(|| it.run_str(&format!("{op} 1 pop")));
    let err = r.expect_err(&format!("{op} after {setup}"));
    assert_eq!(err, PsError::MemoryExceeded, "{op}");
    let report = it.error_report(&err);
    assert!(
        report.contains(&format!("OffendingCommand: {op};")),
        "{op}: {report}"
    );
    assert!(
        peak < (cap_mib + 8) * MIB,
        "{op}: the heap went {} MiB past its start before the refusal (cap {cap_mib})",
        peak / MIB
    );
    assert_eq!(state(&mut it), before, "{op}: state as it was");
}

#[test]
fn stroke_asks_the_heap_before_it_builds_what_the_stroker_will_make() {
    assert!(pscat::memtrack::installed());
    // 800,000 lines: the stroker's outline of them is well over the cap, and
    // the price is refused before any copy of the path is made.
    refused_by_memory(
        "newpath 5 5 moveto 400000 { 90 0 rlineto -90 0 rlineto } repeat 3 setlinewidth",
        "77",
        "stroke",
        40,
    );
    // A short line under a dash that cuts it into 400,000 pieces, for each
    // operator that strokes.
    let dash = "3 setlinewidth [0.05 0.05] 0 setdash";
    refused_by_memory(
        &format!("newpath 5 5 moveto 20000 5 lineto {dash}"),
        "77",
        "stroke",
        20,
    );
    refused_by_memory(
        &format!(
            "/up {{ -100000 -100000 100000 100000 setbbox 5 5 moveto 20000 5 lineto }} cvlit def {dash}"
        ),
        "77 up",
        "ustroke",
        20,
    );
    refused_by_memory(dash, "77 5 5 20000 4", "rectstroke", 20);
    // The same dashed line under a pen in pen space and under a sub-pixel pen.
    refused_by_memory(
        "newpath 5 5 moveto 20000 5 lineto 3 setlinewidth [0.01 0.01] 0 setdash 20 1 scale",
        "77",
        "stroke",
        20,
    );
    refused_by_memory(
        &format!("newpath 5 5 moveto 20000 5 lineto {dash} 0.2 setlinewidth"),
        "77",
        "stroke",
        20,
    );
    // One curve of 1e8 under a pen 1e6 wide is priced as one curve and makes
    // millions of segments: what it made is charged before it is kept
    // (Codex, PR #1460 for `strokepath`, the same stroker).
    refused_by_memory(
        "1000000 setlinewidth newpath 0 0 moveto 0 100000000 100000000 -100000000 100000000 0 curveto",
        "77",
        "stroke",
        60,
    );
}
