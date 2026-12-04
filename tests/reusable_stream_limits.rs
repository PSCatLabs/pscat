//! `ReusableStreamDecode` against the execution limits (#1739). The filter
//! reads its whole source when it is made, so what it holds is the point:
//! the bytes it decodes are charged by the filter as it decodes them (a step
//! a KiB) and asked of the memory cap before they are buffered, the copy of
//! a string or a file's rest is asked of the cap and counted before it is
//! made, and a chain as long as the program's own `Filter` array pays for
//! each stage. A procedure source that never ends is stopped by every cap.
//!
//! The memory limit counts the whole process's heap, so this is a test
//! binary of its own with the tracking allocator installed, and its tests
//! take a lock (as `tests/proc_source_limits.rs`).

mod common;

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const MIB: usize = 1 << 20;

static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner())
}

/// A step budget too big to stop anything, so the filters count their work.
fn counting() -> Limits {
    Limits::none().with_max_steps(1 << 40)
}

fn limited(l: Limits) -> Interp {
    let mut it = Interp::new();
    it.set_limits(l).expect("the allocator is installed");
    it
}

/// The steps `prog` spent.
fn steps(prog: &str) -> u64 {
    let mut it = limited(counting());
    it.run_str(prog)
        .unwrap_or_else(|e| panic!("{prog}: {}", it.error_report(&e)));
    it.steps_used()
}

/// Run `f` while another thread watches the heap: the most it grew past where
/// it started.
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
                // No sleep: the heap passes the cap for a few microseconds
                // when a buffer doubles, and a sleeping watcher misses it.
                std::thread::yield_now();
            }
        })
    };
    let r = f();
    stop.store(true, Ordering::Relaxed);
    watcher.join().expect("watcher");
    (peak.load(Ordering::Relaxed), r)
}

fn zlib(data: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(data).expect("compress in memory");
    z.finish().expect("compress in memory")
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

const RSD: &str = "<< >> /ReusableStreamDecode filter";

/// A procedure that never returns an empty string is stopped by every kind
/// of limit, inside the read, and a program can start over after it.
#[test]
fn a_procedure_source_that_never_ends_is_stopped() {
    let _one = serial();
    let endless = format!("{{ (abcd) }} {RSD}");
    let mut it = limited(Limits::none().with_max_steps(100_000));
    assert_eq!(it.run_str(&endless), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    let mut it = limited(Limits::none().with_max_time(std::time::Duration::from_millis(300)));
    assert_eq!(it.run_str(&endless), Err(PsError::TimeExceeded));
    assert!(it.steps_used() > 0);
    // Each piece is 64 KiB: the memory cap is reached long before the steps.
    let big = format!("/chunk 65536 string def {{ chunk }} {RSD}");
    let mut it = limited(Limits::none().with_max_memory(16 * MIB));
    let (peak, r) = peak_growth(|| it.run_str(&big));
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(peak < 17 * MIB, "kept under the cap: grew {peak} bytes");
    assert!(it.steps_used() > 0);
}

/// What a filter decodes is asked of the memory cap before it is buffered:
/// 40 MiB of zeros in a 40 KB Flate stream, refused under a 12 MiB cap before
/// the heap reaches it. The buffer doubles (8 MiB to 16 MiB), and the
/// filter's own look at the heap comes every 64 KiB it decodes, after the
/// doubling; the ask is what refuses it first.
#[test]
fn an_expanding_filter_is_refused_before_it_buffers() {
    let _one = serial();
    let packed = zlib(&vec![0u8; 40 * MIB]);
    assert!(packed.len() < 100_000);
    let direct = format!(
        "<{}> << /Filter /FlateDecode >> /ReusableStreamDecode filter pop",
        hex(&packed)
    );
    // The same stream through a procedure, a piece at a time.
    let piecewise = format!(
        "/szs [ 4096 ] def /st [ 0 0 0 ] def /src <{}> def \
         /P {{ st 1 get src length ge {{ () }} {{ src st 1 get 4096 src length st 1 get sub \
         2 copy gt {{ exch }} if pop getinterval st 1 st 1 get 4096 add put }} ifelse }} def \
         {{ P }} << /Filter /FlateDecode >> /ReusableStreamDecode filter pop",
        hex(&packed)
    );
    for (what, prog) in [("direct", &direct), ("piecewise", &piecewise)] {
        let mut it = limited(Limits::none().with_max_memory(12 * MIB));
        let (peak, r) = peak_growth(|| it.run_str(prog));
        assert_eq!(r, Err(PsError::MemoryExceeded), "{what}");
        assert!(
            peak < 12 * MIB,
            "{what}: refused before buffering: grew {peak} bytes"
        );
        if what == "piecewise" {
            // Refused when the buffer is about to double to 8 MiB, not
            // after it has: the 4 MiB decoded so far are 4096 steps, and
            // a late look pays for 4 MiB more (8333 without the ask).
            assert!(it.steps_used() < 6000, "{} steps", it.steps_used());
        }
        assert!(it.steps_used() > 0, "{what}");
    }
    // With room it is read, and costs a step a KiB it decoded.
    let mut it = limited(Limits::none().with_max_memory(256 * MIB));
    assert_eq!(it.run_str(&direct), Ok(()));
    assert!(it.steps_used() >= 40 * 1024, "{} steps", it.steps_used());
}

/// A string source's copy is asked of the cap and counted (a step a KiB)
/// before it is made, and so is the rest of a file's, plain or `AsyncRead`.
#[test]
fn the_copy_of_a_string_or_a_file_is_charged_before_it_is_made() {
    let _one = serial();
    let dir = common::scratch_dir("reusable-limits");
    let path = dir.join("six.bin");
    std::fs::write(&path, vec![b'x'; 6_000_000]).unwrap();
    // A Windows path has backslashes, which a PostScript string reads as escapes.
    let file = format!(
        "({}) (r) file",
        path.display().to_string().replace('\\', "\\\\")
    );
    // Each program and what it does without the filter.
    let programs = [
        (
            "string",
            format!("/s 6000000 string def s {RSD}"),
            "/s 6000000 string def s".to_string(),
        ),
        ("file", format!("{file} {RSD}"), file.clone()),
        (
            "file async",
            format!("{file} << /AsyncRead true >> /ReusableStreamDecode filter"),
            file.clone(),
        ),
    ];
    for (what, prog, base) in &programs {
        // Counted: a step a KiB over the same program without the filter.
        let mut it = limited(counting());
        it.set_read_roots(&[&dir]).unwrap();
        it.run_str(base).unwrap();
        let without = it.steps_used();
        let mut it = limited(counting());
        it.set_read_roots(&[&dir]).unwrap();
        it.run_str(prog).unwrap();
        let spent = it.steps_used() - without;
        assert!(spent >= 5800, "{what}: the 6 MB copy cost {spent} steps");
        // Asked of the cap: the program's own 6 MB and a second do not fit
        // in 10 MiB.
        let mut it = limited(Limits::none().with_max_memory(10 * MIB));
        it.set_read_roots(&[&dir]).unwrap();
        let (peak, r) = peak_growth(|| it.run_str(prog));
        assert_eq!(r, Err(PsError::MemoryExceeded), "{what}");
        assert!(
            peak < 10 * MIB,
            "{what}: refused before the copy: grew {peak}"
        );
        assert!(it.steps_used() > 0, "{what}");
        // With room it is made.
        let mut it = limited(Limits::none().with_max_memory(64 * MIB));
        it.set_read_roots(&[&dir]).unwrap();
        assert_eq!(it.run_str(prog), Ok(()), "{what}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A procedure read in pieces is read in full, each retry finding the earlier
/// pieces buffered: 6 MB in pieces of 4 KiB, the data and its buffer, fits a
/// 16 MiB cap.
#[test]
fn a_procedure_read_in_pieces_is_read_in_full() {
    let _one = serial();
    let prog = "/chunk 4096 string def /n 0 def \
         { n 1500 lt { /n n 1 add def chunk } { () } ifelse } << >> /ReusableStreamDecode filter \
         dup bytesavailable exch pop pop";
    let mut it = limited(Limits::none().with_max_memory(16 * MIB));
    assert_eq!(it.run_str(prog), Ok(()));
    assert!(it.steps_used() > 0);
}

/// A chain is as long as the `Filter` array, and each stage is a filter the
/// program pays for: counted (a step a stage) and asked of the cap. Past
/// 1000 stages it is a `limitcheck` (a chain that deep overflows the native
/// stack when it is read).
#[test]
fn every_stage_of_a_long_chain_is_paid_for() {
    let _one = serial();
    // Pass-through stages: a `SubFileDecode` whose EODString never comes.
    let setup = |n: usize| {
        format!(
            "/f {n} array def /p {n} array def /d << /EODString (zzzz) >> def \
             0 1 {} {{ dup f exch /SubFileDecode put p exch d put }} for ",
            n - 1
        )
    };
    let rsd = "(abc) << /Filter f /DecodeParms p >> /ReusableStreamDecode filter pop";
    // Counted: a step a stage over the same arrays made and not used.
    let spent = steps(&format!("{}{rsd}", setup(1000))) - steps(&setup(1000));
    assert!(spent >= 1000, "1000 stages cost {spent} steps");
    // Refused part way: the cap is for the stages, the arrays being made.
    let mut it = limited(counting());
    it.run_str(&setup(1000)).unwrap();
    it.set_limits(Limits::none().with_max_steps(500)).unwrap();
    assert_eq!(it.run_str(rsd), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    let mut it = limited(counting());
    it.run_str(&setup(1000)).unwrap();
    it.set_limits(Limits::none().with_max_memory(100 * 1024))
        .unwrap();
    let (peak, r) = peak_growth(|| it.run_str(rsd));
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(peak < 200 * 1024, "kept near the cap: grew {peak} bytes");
    assert!(it.steps_used() > 0);
    // Past the most, nothing is made.
    let mut it = Interp::new();
    it.run_str(&setup(1001)).unwrap();
    assert_eq!(it.run_str(rsd), Err(PsError::Limitcheck));
    // The most counts the stages of the whole chain: 20 nested streams of 101
    // stages each are 2020, however short each `Filter` array is.
    let nested = "/dd << /EODString (zzzz) >> def /d null def \
         1 1 20 { pop /f 101 array def /p 101 array def \
         0 1 99 { dup f exch /SubFileDecode put p exch dd put } for \
         f 100 /ReusableStreamDecode put p 100 d put \
         /d << /Filter f /DecodeParms p >> def } for \
         (abc) d /ReusableStreamDecode filter pop";
    let mut it = Interp::new();
    assert_eq!(it.run_str(nested), Err(PsError::Limitcheck));
}
