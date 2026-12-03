//! The decode predictors against the execution limits (#1704). A PNG
//! predictor keeps the row above, and a row can be gigabytes wide (Columns
//! up to 2^32), so the row is asked of the memory cap as it grows; what the
//! predictor decodes is charged like any filter's output. The memory limit
//! counts the whole process's heap, so this is a test binary of its own
//! with one test, as `tests/ccitt_limits.rs`.

use std::io::Write as _;

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const MIB: usize = 1 << 20;

fn limited(l: Limits) -> Interp {
    let mut it = Interp::new();
    it.set_limits(l).expect("the allocator is installed");
    it
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(data).expect("compress in memory");
    z.finish().expect("compress in memory")
}

/// Run `f` while another thread watches the heap: the most it grew past
/// where it started (as `tests/string_limits.rs`). A row refused after it
/// was allocated is freed again by the time anyone looks, so the outcome
/// alone cannot tell a refusal before the allocation from one after.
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

#[test]
fn decode_predictors_are_charged_and_asked_of_the_memory_cap() {
    assert!(pscat::memtrack::installed());

    // One PNG row of 64 MiB (tag Up, all zeros) compresses to a few KB.
    let row = 64 * MIB;
    let mut enc = vec![0u8; row + 1];
    enc[0] = 2;
    let hex: String = zlib(&enc).iter().map(|b| format!("{b:02x}")).collect();
    drop(enc);
    let src = format!(
        "<{hex}> << /Predictor 12 /Columns {row} >> /FlateDecode filter \
         /f exch def /buf 65536 string def {{ f buf readstring exch pop not {{ exit }} if }} loop"
    );

    // 1. Under a 16 MiB cap the row above is refused as it grows past it.
    //    The row doubles as it fills, each step asked first, so the heap
    //    never holds the 16 MiB step the cap refuses.
    let mut it = limited(Limits::none().with_max_memory(16 * MIB));
    let (peak, r) = peak_growth(|| it.run_str(&src));
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(
        peak < 12 * MIB,
        "refused before the growth: grew {peak} bytes"
    );
    assert!(it.steps_used() > 0);
    // With room for the row it decodes.
    let mut it = limited(Limits::none().with_max_memory(512 * MIB));
    assert_eq!(it.run_str(&src), Ok(()));

    // 2. What the predictor decodes is charged a step per KiB, like the
    //    decompressor's output under it: 64 MiB through both is 128 Ki
    //    steps, so a cap of 100 000 stops the drain.
    let mut it = limited(Limits::none().with_max_steps(100_000));
    assert_eq!(it.run_str(&src), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    let mut it = limited(Limits::none().with_max_steps(1_000_000));
    assert_eq!(it.run_str(&src), Ok(()));
    assert!(
        it.steps_used() > 120_000,
        "both layers were charged: {}",
        it.steps_used()
    );
}
