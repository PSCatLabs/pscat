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
