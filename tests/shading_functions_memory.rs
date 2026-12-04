//! A sampled function's `/DataSource` copy is asked of `--max-memory` before
//! it is made (#1273). The memory limit counts the whole process's heap, so
//! this is a test binary of its own, its tests run one at a time.

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const MIB: usize = 1 << 20;

/// The most the heap grew past where it started while `f` ran, as a
/// watching thread saw it (as in `tests/appendovals_memory.rs`).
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

/// The memory limit counts the whole process's heap, so the tests of this
/// binary run one at a time.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// A 16 MB string made before the cap, read as a sampled function's table:
/// the copy the function keeps is refused under a 4 MiB cap before it is
/// made, so the heap never grows by it.
#[test]
fn the_sample_table_copy_is_preflighted() {
    let _serial = serial();
    assert!(pscat::memtrack::installed());
    let shading = "<< /ShadingType 1 /ColorSpace /DeviceGray /Matrix [2 0 0 2 0 0] \
        /Function << /FunctionType 0 /Domain [0 1 0 1] /Range [0 1] /Size [4000 4000] \
        /BitsPerSample 8 /DataSource S >> >> shfill";
    let mut it = Interp::with_page(10, 10).expect("page");
    it.run_str("/S 16000000 string def").expect("string");
    it.set_limits(Limits::none().with_max_memory(4 * MIB))
        .expect("the allocator is installed");
    let (peak, r) = peak_growth(|| it.run_str(shading));
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(peak < 8 * MIB, "the heap grew by {peak}");

    // With room for it, it paints.
    let mut it = Interp::with_page(10, 10).expect("page");
    it.run_str("/S 16000000 string def").expect("string");
    it.set_limits(Limits::none().with_max_memory(64 * MIB))
        .expect("the allocator is installed");
    it.run_str(shading).expect("paints");
}
