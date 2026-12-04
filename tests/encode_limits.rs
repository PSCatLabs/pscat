//! The encode filters (#1685) against the execution limits. An encoder's
//! work is proportional to what it takes and makes, and a chain of filters
//! multiplies it (each `ASCIIHexEncode` layer doubles the bytes), so every
//! run of an encoder charges both to the limits, layer by layer; a filter's
//! buffers are asked of the memory cap before they are made. The memory
//! limit counts the whole process's heap, so this is a test binary of its
//! own, its tests run one at a time.

use std::sync::Mutex;

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn limited(l: Limits) -> Interp {
    let mut it = Interp::new();
    it.set_limits(l).expect("the allocator is installed");
    it
}

/// The steps `src` takes with room to spare.
fn steps_of(src: &str) -> u64 {
    let mut it = limited(Limits::none().with_max_steps(1 << 40));
    assert_eq!(it.run_str(src), Ok(()), "{src}");
    it.steps_used()
}

/// Ten `ASCIIHexEncode` layers over a `NullEncode` into a string: 1 KiB in
/// becomes about a MiB at the bottom.
const SETUP: &str = "/S 3000000 string def /f S /NullEncode filter def \
     10 { /f f /ASCIIHexEncode filter def } repeat /d 1024 string def";
const WRITE: &str = " f d writestring f closefile";

#[test]
fn a_chain_of_encoders_is_charged_layer_by_layer() {
    let _g = serial();
    assert!(pscat::memtrack::installed());
    let base = steps_of(SETUP);
    let full = steps_of(&format!("{SETUP}{WRITE}"));
    // About 2 MiB taken and made in all the layers: a step per KiB.
    assert!(
        full - base > 1500,
        "the encoding cost {} steps",
        full - base
    );
    let mut it = limited(Limits::none().with_max_steps(base + 500));
    assert_eq!(
        it.run_str(&format!("{SETUP}{WRITE}")),
        Err(PsError::StepsExceeded)
    );
    assert!(it.steps_used() > 0);
}

#[test]
fn a_long_write_stops_inside_writestring() {
    let _g = serial();
    // 8 MiB through one LZWEncode into a string: stopped by the step cap
    // inside the one `writestring`, not after it.
    let setup = "/S 16000000 string def /f S /LZWEncode filter def /d 8388608 string def";
    let base = steps_of(setup);
    let mut it = limited(Limits::none().with_max_steps(base + 3000));
    it.capture_stdout();
    let r = it.run_str(&format!("{setup} f d writestring (after) print"));
    assert_eq!(r, Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    assert_eq!(it.captured_stdout(), b"", "stopped inside writestring");
}

#[test]
fn filters_are_asked_of_the_memory_cap() {
    let _g = serial();
    // Each LZWEncode filter holds its table and buffers; making them without
    // end stops at the memory cap.
    let mut it = limited(
        Limits::none()
            .with_max_memory(64 << 20)
            .with_max_steps(1 << 40),
    );
    let r = it.run_str("{ (%stdout) (w) file /LZWEncode filter } loop");
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(it.steps_used() > 0);
}

#[test]
fn a_deep_chain_takes_no_stack() {
    let _g = serial();
    // The driver is iterative: 3000 filters deep writes and closes.
    let mut it = Interp::new();
    it.capture_stdout();
    let r = it.run_str(
        "/S 64 string def /f S << /CloseTarget true >> /ASCIIHexEncode filter def \
         3000 { /f f << /CloseTarget true >> /NullEncode filter def } repeat \
         f (hi) writestring f closefile S 0 5 getinterval print",
    );
    assert_eq!(r, Ok(()));
    assert_eq!(it.captured_stdout(), b"6869>");
}

#[test]
fn flushing_a_deep_chain_is_metered_with_nothing_to_move() {
    let _g = serial();
    // `flushfile` walks every layer of the chain even when no layer holds a
    // byte: each run costs a floor, so 100 flushes of 2000 layers are
    // charged well beyond the operators that ask for them.
    let chain = "/f 64 string /NullEncode filter def 2000 { /f f /NullEncode filter def } repeat ";
    let idle = steps_of(&format!("{chain} 100 {{ f pop }} repeat"));
    let flushed = steps_of(&format!("{chain} 100 {{ f flushfile }} repeat"));
    assert!(
        flushed - idle > 10_000,
        "the flushes cost {} steps",
        flushed - idle
    );
    let mut it = limited(Limits::none().with_max_steps(idle + 5_000));
    let r = it.run_str(&format!("{chain} 100 {{ f flushfile }} repeat"));
    assert_eq!(r, Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
}

#[test]
fn a_deep_chain_is_dropped_without_recursion() {
    let _g = serial();
    // Dropping a chain used to drop each layer inside the one above it, a
    // stack frame a layer: 200000 layers of each kind, on a 1 MiB stack.
    let t = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(|| {
            let mut it = Interp::new();
            it.run_str(
                "/f 64 string /NullEncode filter def 200000 { /f f /NullEncode filter def } repeat \
                 /f 0 def /g () def 200000 { /g g /ASCIIHexDecode filter def } repeat /g 0 def",
            )
        })
        .unwrap();
    assert_eq!(t.join().expect("no stack overflow"), Ok(()));
}

#[test]
fn a_wide_ccitt_row_is_charged_as_it_is_scanned() {
    let _g = serial();
    // One row of 8 million pixels (1 MB), every other byte a change: the
    // row is encoded in the one run that takes its last byte, and its scan
    // is charged as it goes (a step per KiB of row), not as the byte taken.
    let setup = "/S 4000000 string def /F S << /Columns 8000000 /K -1 >> /CCITTFaxEncode filter def \
                 /d 999999 string def 0 2 999998 { d exch 16#0f put } for /e (x) def F d writestring";
    let held = steps_of(setup);
    // A bounded run: were the reference row rescanned from a0 for every
    // code (gs's quadratic walk), this would stop at the cap, not hang.
    let mut it = limited(Limits::none().with_max_steps(held + 20_000));
    assert_eq!(
        it.run_str(&format!("{setup} F e writestring F flushfile")),
        Ok(())
    );
    let row = it.steps_used();
    assert!(row - held > 900, "the row's scan cost {} steps", row - held);
    let mut it = limited(Limits::none().with_max_steps(held + 400));
    assert_eq!(
        it.run_str(&format!("{setup} F e writestring F flushfile")),
        Err(PsError::StepsExceeded)
    );
    assert!(it.steps_used() > 0);
}

#[test]
fn a_ccitt_filter_is_asked_of_the_memory_cap() {
    let _g = serial();
    // The widest row gs takes: about 7 MB of row buffers and 48 MB for the
    // longest row's codes, refused before any is made.
    let mut it = limited(
        Limits::none()
            .with_max_memory(32 << 20)
            .with_max_steps(1 << 40),
    );
    let r = it.run_str("(%stdout) (w) file << /Columns 54613333 /K -1 >> /CCITTFaxEncode filter");
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(it.steps_used() > 0);
}

#[test]
fn a_png_predictors_previous_row_grows_under_the_memory_cap() {
    let _g = serial();
    // A row of 2^32 one-bit pixels (512 MB): the Up predictor keeps the
    // row above, grown as the data comes and asked of the cap as it grows.
    let mut it = limited(
        Limits::none()
            .with_max_memory(64 << 20)
            .with_max_steps(1 << 40),
    );
    let r = it.run_str(
        "/F 1000000 string << /Predictor 12 /BitsPerComponent 1 /Columns 4294967295 >> /LZWEncode filter def \
         /d 1048576 string def 200 { F d writestring } repeat",
    );
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(it.steps_used() > 0);
    // Refused before it was made: the row's next doubling would have
    // passed the cap, and the filter (still defined) holds less.
    let live = pscat::memtrack::live_bytes();
    assert!(live < 64 << 20, "{live} bytes live after the refusal");
}

/// Run `f` while another thread watches the heap: the most it grew past
/// where it started (the tracking allocator keeps no peak of its own; as in
/// `tests/limits_memory.rs`).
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
                std::thread::yield_now();
            }
        })
    };
    let r = f();
    stop.store(true, Ordering::Relaxed);
    watcher.join().expect("watcher");
    (peak.load(Ordering::Relaxed), r)
}

#[test]
fn a_flate_filter_is_asked_of_the_memory_cap_before_it_is_made() {
    let _g = serial();
    // The deflater holds about 320 KB. With a cap of 192 KB over the heap
    // when the limits are set, making one is refused before it is made: over
    // 50 refusals the heap never holds a deflater.
    let mut its: Vec<Interp> = (0..50)
        .map(|_| {
            let mut it = Interp::new();
            it.capture_stdout();
            assert_eq!(it.run_str("/x 1 def"), Ok(()));
            it
        })
        .collect();
    let (peak, ()) = peak_growth(|| {
        for it in &mut its {
            it.set_limits(
                Limits::none()
                    .with_max_memory(192 << 10)
                    .with_max_steps(1 << 40),
            )
            .expect("the allocator is installed");
            let r = it.run_str("(%stdout) (w) file /FlateEncode filter pop (made) print");
            assert_eq!(r, Err(PsError::MemoryExceeded));
            assert!(it.steps_used() > 0);
            assert_eq!(it.captured_stdout(), b"", "refused inside filter");
        }
    });
    assert!(peak < 250 << 10, "the heap grew {peak} bytes");
}

#[test]
fn a_long_flate_write_stops_inside_writestring() {
    let _g = serial();
    // 8 MiB through one FlateEncode into a string: stopped by the step cap
    // inside the one `writestring`.
    let setup = "/S 16000000 string def /f S /FlateEncode filter def /d 8388608 string def \
                 0 1 8388607 { d exch dup 7 mul 251 mod put } for";
    let base = steps_of(setup);
    let mut it = limited(Limits::none().with_max_steps(base + 3000));
    it.capture_stdout();
    let r = it.run_str(&format!("{setup} f d writestring (after) print"));
    assert_eq!(r, Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    assert_eq!(it.captured_stdout(), b"", "stopped inside writestring");
}

#[test]
fn a_dct_filter_is_asked_of_the_memory_cap_before_it_is_made() {
    let _g = serial();
    // 65500 columns of CMYK sampled 2:1 for C and K: about 3.7 MB of row
    // buffers, refused under a 2 MB cap before any is made.
    let mut its: Vec<Interp> = (0..20)
        .map(|_| {
            let mut it = Interp::new();
            assert_eq!(it.run_str("/x 1 def"), Ok(()));
            it
        })
        .collect();
    let (peak, ()) = peak_growth(|| {
        for it in &mut its {
            it.set_limits(
                Limits::none()
                    .with_max_memory(2 << 20)
                    .with_max_steps(1 << 40),
            )
            .expect("the allocator is installed");
            let r = it.run_str(
                "(%stdout) (w) file << /Columns 65500 /Rows 9 /Colors 4 \
                 /HSamples [2 1 1 2] /VSamples [2 1 1 2] >> /DCTEncode filter",
            );
            assert_eq!(r, Err(PsError::MemoryExceeded));
            assert!(it.steps_used() > 0);
        }
    });
    assert!(peak < 2 << 20, "the heap grew {peak} bytes");
}

#[test]
fn dct_blocks_are_charged_as_they_are_transformed() {
    let _g = serial();
    // One row of 65500 grey samples: libjpeg pads it to a row of blocks,
    // 8 rows, about 512 KB of samples through the DCT for 64 KB taken. The
    // blocks are charged as they go, the padding at `closefile` included.
    let setup = "/S 4000000 string def /F S << /Columns 65500 /Rows 1 /Colors 1 \
                 /VSamples [4] >> /DCTEncode filter def /d 65500 string def";
    let base = steps_of(setup);
    let full = steps_of(&format!("{setup} F d writestring F closefile"));
    assert!(full - base > 450, "the encoding cost {} steps", full - base);
    let mut it = limited(Limits::none().with_max_steps(base + 200));
    assert_eq!(
        it.run_str(&format!("{setup} F d writestring F closefile")),
        Err(PsError::StepsExceeded)
    );
    assert!(it.steps_used() > 0);
}

#[test]
fn a_dct_marker_is_asked_of_the_memory_cap_before_it_is_copied() {
    let _g = serial();
    // An 8 MB `Marker` is copied into the filter and again into its output:
    // with 4 MB of the cap left, refused before either copy.
    let mut it = limited(
        Limits::none()
            .with_max_memory(12 << 20)
            .with_max_steps(1 << 40),
    );
    assert_eq!(it.run_str("/m 8000000 string def"), Ok(()));
    let (peak, r) = peak_growth(|| {
        it.run_str(
            "(%stdout) (w) file << /Columns 8 /Rows 8 /Colors 1 /Marker m >> /DCTEncode filter",
        )
    });
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(it.steps_used() > 0);
    assert!(peak < 4 << 20, "the heap grew {peak} bytes");
}

#[test]
fn a_long_dct_sampling_array_is_charged_as_it_is_read() {
    let _g = serial();
    // gs reads a whole `HSamples` array to type it, so does pscat: a million
    // elements are charged as they are walked.
    let setup = "/a [ 1000000 { 1 } repeat ] def";
    let base = steps_of(setup);
    let read =
        "(%stdout) (w) file << /Columns 8 /Rows 8 /Colors 1 /HSamples a >> /DCTEncode filter pop";
    let full = steps_of(&format!("{setup} {read}"));
    assert!(full - base > 900, "the read cost {} steps", full - base);
}

#[test]
fn a_dct_marker_copy_is_charged() {
    let _g = serial();
    // An 8 MB `Marker` is copied twice: 16 MB, charged as a copy (a step a
    // KiB) before the filter is made.
    let setup = "/m 8000000 string def";
    let base = steps_of(setup);
    let full = steps_of(&format!(
        "{setup} (%stdout) (w) file << /Columns 8 /Rows 8 /Colors 1 /Marker m >> /DCTEncode filter pop"
    ));
    assert!(full - base > 15_000, "the copy cost {} steps", full - base);
}
