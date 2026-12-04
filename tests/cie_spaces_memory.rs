//! A CIE-based space's cache key is asked of `--max-memory` before it is
//! copied (#1698; Codex round 1 on #1724), and a `CIEBasedDEF(G)` grid before
//! it is built (#1274). The memory limit counts the whole process's heap, so
//! this is a test binary of its own, its tests run one at a time.

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const MIB: usize = 1 << 20;

/// The memory limit counts the whole process's heap, so the tests of this
/// binary run one at a time.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// A space whose `DecodeA` holds one 1000-byte string 15 000 times: one
/// string in the program, but 15 000 copies (about 15 MB) in the cache key.
/// The procedure sets `flag` first, pops the strings and leaves 0.
const BUILD: &str = "/flag false def /str 1000 string def \
    /s [/CIEBasedA << /WhitePoint [0.9642 1 0.8249] \
    /DecodeA [ /flag true /def cvx 15000 { str } repeat 15000 {pop} /repeat cvx 0 ] cvx >>] def";

fn readback(it: &mut Interp) -> Vec<String> {
    it.set_limits(Limits::none()).expect("no limits");
    it.run_str("clear flag currentcolorspace 0 get")
        .expect("readback");
    it.operand_stack().iter().map(|o| o.repr()).collect()
}

#[test]
fn a_key_too_big_for_the_cap_is_refused_before_it_is_copied() {
    let _serial = serial();
    assert!(pscat::memtrack::installed());
    let mut it = Interp::new();
    it.run_str(BUILD).expect("built");
    it.set_limits(Limits::none().with_max_memory(4 * MIB))
        .expect("the allocator is installed");
    assert_eq!(it.run_str("s setcolorspace"), Err(PsError::MemoryExceeded));
    assert_eq!(readback(&mut it), ["false", "/DeviceGray"]);
}

#[test]
fn a_key_that_fits_is_counted_once() {
    // 24 MiB holds the 15 MB copy once; counted again after it was made (the
    // bug), it was refused.
    let _serial = serial();
    assert!(pscat::memtrack::installed());
    let mut it = Interp::new();
    it.run_str(BUILD).expect("built");
    it.set_limits(Limits::none().with_max_memory(24 * MIB))
        .expect("the allocator is installed");
    it.run_str("s setcolorspace").expect("set within the cap");
    assert_eq!(readback(&mut it), ["true", "/CIEBasedA"]);
}

/// A `CIEBasedDEF` space whose grid (9000 x 9 x 9 nodes, about 8.7 MB) is
/// far larger than its table (108 KB).
const BIG_GRID: &str = "/S8 <000000000000000000000000> def \
    /g [/CIEBasedDEF << /WhitePoint [0.9642 1 0.8249] /Table [9000 2 2 [ 9000 { S8 } repeat ]] >>] def";

#[test]
fn a_grid_too_big_for_the_cap_is_refused_before_it_is_built() {
    // #1274: the grid is asked of the cap with the space, before it is built.
    // Mutation-checked: without the grid in `Spec::space_bytes` the space is
    // built past the cap.
    let _serial = serial();
    assert!(pscat::memtrack::installed());
    let mut it = Interp::new();
    it.run_str(BIG_GRID).expect("built");
    it.set_limits(Limits::none().with_max_memory(4 * MIB))
        .expect("the allocator is installed");
    assert_eq!(it.run_str("g setcolorspace"), Err(PsError::MemoryExceeded));
    it.set_limits(Limits::none()).expect("no limits");
    it.run_str("clear currentcolorspace 0 get")
        .expect("readback");
    let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(stack, ["/DeviceGray"]);
    it.set_limits(Limits::none().with_max_memory(64 * MIB))
        .expect("the allocator is installed");
    it.run_str("g setcolorspace").expect("set within the cap");
}
