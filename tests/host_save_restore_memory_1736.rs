//! The host's save and restore leave the process-wide memory cap's base
//! where it is (#1736): `Limits::max_memory`, what psanim's frame budget
//! sets. The cap counts the whole process's heap, so this is a test binary
//! of its own with one test, as `tests/host_api_memory.rs` is.

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

#[test]
fn host_save_and_restore_do_not_move_the_process_memory_base() {
    const CAP: usize = 16 << 20;
    let mut interp = Interp::new();
    interp
        .set_limits(Limits::none().with_max_memory(CAP))
        .unwrap();
    // About 0.75 of the cap, held.
    interp.run_str("/big 12000000 string def").unwrap();
    for _ in 0..3 {
        interp.clear_dict_stack();
        let save = interp.host_save().unwrap();
        interp.host_restore(&save).unwrap();
    }
    // 0.4 more passes the cap: the count still starts where it did. Had the
    // base moved to here, as `set_limits` would move it, this would fit.
    let err = interp.run_str("/more 6000000 string def").unwrap_err();
    assert_eq!(err, PsError::MemoryExceeded);
    // The same allocation after `set_limits` fits, so the test can tell.
    interp
        .set_limits(Limits::none().with_max_memory(CAP))
        .unwrap();
    interp.run_str("/more 6000000 string def").unwrap();
}
