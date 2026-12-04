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
    // The same big path filled eight times: a plain run frees what each fill
    // took, a recording keeps a copy of the path per fill.
    let fills = format!("{BIG_PATH} 8 {{ gsave fill grestore }} repeat newpath");
    let mut probe = with_ovals();
    let (path_bytes, r) = peak_growth(|| probe.run_str(BIG_PATH));
    r.expect("builds");
    drop(probe);
    assert!(path_bytes > 20 * MIB, "a big path: {path_bytes} bytes");
    let mut plain = with_ovals();
    let (plain_peak, r) = peak_growth(|| plain.run_str(&fills));
    r.expect("fills");
    drop(plain);

    // Room for the plain run, not for eight copies of the path.
    let cap = plain_peak + path_bytes;
    let mut plain = with_ovals();
    plain
        .set_limits(Limits::none().with_max_memory(cap))
        .expect("the allocator is installed");
    plain.run_str(&fills).expect("the plain run fits");
    drop(plain);

    let mut it = with_ovals();
    it.set_limits(Limits::none().with_max_memory(cap))
        .expect("the allocator is installed");
    it.begin_paint_recording().expect("begin");
    let (peak, result) = peak_growth(|| it.run_str(&fills));
    assert_eq!(result, Err(PsError::MemoryExceeded));
    // A fill's own working memory (its tiny-skia path and edges, about four
    // times the path here) comes after the check, as in the plain run; a
    // copy of the path is never made past the cap.
    assert!(
        peak < cap + (plain_peak - path_bytes),
        "the heap grew {peak} bytes, cap {cap}"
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
    // A 2000x2000 page: each clip mask is 4 MB.
    let mut it = Interp::with_page(2000, 2000).expect("page");
    it.begin_paint_recording().expect("begin");
    it.run_str("gsave 0 0 100 100 rectclip 0 0 50 50 rectfill grestore")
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
    assert!(peak < 4 * MIB, "refused before the mask: grew {peak} bytes");
    assert!(before == it.canvas_premultiplied_rgba8(), "nothing painted");
    // With room, it paints.
    it.set_limits(Limits::none().with_max_memory(64 * MIB))
        .expect("limits");
    it.replay_paint(&rec).expect("fits");
}
