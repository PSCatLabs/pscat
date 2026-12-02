//! A DeviceN tint transform's sampled table is asked of `--max-memory` before
//! it is made (#1275). The memory limit counts the whole process's heap, so
//! this is a test binary of its own with one test, as `tests/cvs_limits.rs`.

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const KIB: usize = 1 << 10;
const MIB: usize = 1 << 20;

/// Sixteen inputs and a CMYK alternate: 2^16 points of four numbers, a
/// 1 MiB table. The procedure stores, so it is sampled, not a calculator
/// function; `cnt` counts its calls.
const SPACE: &str = "/cnt 0 def [/DeviceN [/A /B /C /D /E /F /G /H /I /J /K /L /M /N /O /P] \
    /DeviceCMYK {/cnt cnt 1 add store 16 {pop} repeat 0 0 0 0}] setcolorspace";

#[test]
fn the_sampled_table_is_preflighted() {
    assert!(pscat::memtrack::installed());

    // Under a 512 KiB cap the table is refused before the first call.
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_memory(512 * KIB))
        .expect("the allocator is installed");
    assert_eq!(it.run_str(SPACE), Err(PsError::MemoryExceeded));
    it.set_limits(Limits::none()).expect("no limits");
    it.run_str("cnt currentcolorspace 0 get").expect("readback");
    let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(stack[stack.len() - 2..], ["0", "/DeviceGray"]);

    // With room for it, every point is sampled.
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_memory(64 * MIB))
        .expect("the allocator is installed");
    it.run_str(&format!("{SPACE} cnt")).expect("sampled");
    assert_eq!(it.operand_stack().last().expect("count").repr(), "65536");
}
