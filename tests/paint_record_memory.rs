//! Paint recording (#1738) under the memory cap. The cap counts the whole
//! process's heap, so this is a test binary of its own, and its tests take
//! one lock (`serial`) so one test's cap never meets another's allocations.
//!
//! A recording copies each mark's path, and a replay makes a page-sized
//! mask for each clip it intersects: both are asked of the cap before they
//! are made.

use std::sync::Mutex;

use pscat::host::PaintRecordError;
use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const MIB: usize = 1 << 20;

fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// The most the heap grew past where it started while `f` ran, as a
/// watching thread saw it.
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

/// The ellipses for [`BIG_PATH`], in a name no other test uses, made before
/// any cap is set.
const OVALS: &str = "/prBigOvals [ 300000 { 7 7 3 2 } repeat ] def";
/// A path of 300,000 small ellipses: 1.8 million segments, tens of MB.
const BIG_PATH: &str = "newpath 1 1 moveto 77 prBigOvals 4 0.5523 .appendovals";

fn with_ovals() -> Interp {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(OVALS).expect("ovals");
    it
}

#[test]
fn a_recorded_mark_is_asked_of_the_cap_before_it_is_copied() {
    let _lock = serial();
    // A dash of a million entries is 8 MB of graphics state that a fill never
    // reads: each recorded fill copies it, and a plain fill takes nothing.
    let setup = "/prLongDash [ 1000000 { 1 } repeat ] def prLongDash 0 setdash";
    let fills = "40 { newpath 0 0 moveto 9 0 lineto 9 9 lineto fill } repeat";
    let mut plain = Interp::with_page(100, 100).expect("page");
    plain.run_str(setup).expect("setup");
    let (plain_peak, r) = peak_growth(|| plain.run_str(fills));
    r.expect("fills");
    drop(plain);
    assert!(
        plain_peak < 4 * MIB,
        "a plain fill copies nothing: {plain_peak}"
    );

    // Room for a few copies, not forty (320 MB).
    let cap = 40 * MIB;
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str(setup).expect("setup");
    it.set_limits(Limits::none().with_max_memory(cap))
        .expect("the allocator is installed");
    // Measured from before the recording begins: its base copy (the dash
    // again) counts against the cap too.
    let (peak, result) = peak_growth(|| {
        it.begin_paint_recording().expect("begin");
        it.run_str(fills)
    });
    assert_eq!(result, Err(PsError::MemoryExceeded));
    assert!(
        peak <= cap,
        "a copy passed the cap: grew {peak} bytes, cap {cap}"
    );
    let _ = it.end_paint_recording();
}

#[test]
fn the_recording_base_is_asked_of_the_cap_before_it_is_copied() {
    let _lock = serial();
    let mut it = with_ovals();
    let (path_bytes, r) = peak_growth(|| it.run_str(BIG_PATH));
    r.expect("builds");
    // The current path is the recording's base: copying it would take
    // path_bytes more than the cap leaves.
    it.set_limits(Limits::none().with_max_memory(path_bytes / 2))
        .expect("the allocator is installed");
    let (peak, result) = peak_growth(|| it.begin_paint_recording());
    assert_eq!(
        result,
        Err(PaintRecordError::Limit(PsError::MemoryExceeded))
    );
    assert!(
        peak < path_bytes / 2,
        "refused before the copy: grew {peak}"
    );
    // Refused, so no recording is open.
    assert_eq!(
        it.end_paint_recording().unwrap_err(),
        PaintRecordError::NotRecording
    );
}

#[test]
fn a_replay_asks_the_cap_before_each_clip_mask() {
    let _lock = serial();
    // A 2000x2000 page: each clip mask is 4,000,000 bytes.
    let mut it = Interp::with_page(2000, 2000).expect("page");
    it.begin_paint_recording().expect("begin");
    // A clip over the whole page with a soft edge: making its mask under
    // another clip writes all 4 MB, long enough for the watcher to see it.
    it.run_str("gsave 0.5 0.5 1999 1999 rectclip 0 0 50 50 rectfill grestore")
        .expect("draws");
    let rec = it.end_paint_recording().expect("recordable");
    it.set_limits(Limits::none().with_max_memory(2 * MIB))
        .expect("the allocator is installed");
    let before = it.canvas_premultiplied_rgba8().to_vec();
    let (peak, result) = peak_growth(|| it.replay_paint(&rec));
    assert_eq!(
        result,
        Err(PaintRecordError::Limit(PsError::MemoryExceeded))
    );
    // The mask is 4,000,000 bytes.
    assert!(peak < 3 * MIB, "refused before the mask: grew {peak} bytes");
    assert!(before == it.canvas_premultiplied_rgba8(), "nothing painted");
    // With room, it paints.
    it.set_limits(Limits::none().with_max_memory(64 * MIB))
        .expect("limits");
    it.replay_paint(&rec).expect("fits");
}

#[test]
fn a_replay_between_runs_counts_its_masks_against_the_interpreters_own_cap() {
    let _lock = serial();
    // Three nested clips: a replay holds three 4 MB masks at once.
    let mut it = Interp::with_page(2000, 2000).expect("page");
    it.begin_paint_recording().expect("begin");
    it.run_str(
        "gsave 0.5 0.5 1999 1999 rectclip 1.5 1.5 1997 1997 rectclip \
         2.5 2.5 1995 1995 rectclip 0 0 50 50 rectfill grestore",
    )
    .expect("draws");
    let rec = it.end_paint_recording().expect("recordable");
    it.set_limits(Limits::none().with_max_interp_memory(10 * MIB))
        .expect("the allocator is installed");
    assert_eq!(
        it.replay_paint(&rec),
        Err(PaintRecordError::Limit(PsError::MemoryExceeded))
    );
}
