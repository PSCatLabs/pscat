//! The open-group queries (#1494) when a memory limit stops the run (#1502).
//! The memory limit counts the whole process's heap, so this is a test binary
//! of its own with one test, as `tests/groups_memory.rs` is.

use std::cell::RefCell;
use std::rc::Rc;

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const MIB: usize = 1 << 20;

/// A `begingroup` whose layer does not fit `--max-memory` is refused before
/// the layer is made, and the limit is not a catchable error: the run ends.
/// The queries then read no group, the refused group took no serial (the
/// next group is the one after the last that opened), and a run under a
/// limit with groups open reads the same while it is still going.
#[test]
fn a_memory_refusal_of_begingroup_leaves_no_group_counted_and_takes_no_serial() {
    // A 2000 x 2000 page: each layer is 16 MiB.
    let mut it = Interp::with_page(2000, 2000).expect("page");
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    it.register_operator("probe", move |i| {
        sink.borrow_mut()
            .push((i.open_group_count(), i.innermost_group_serial()));
        Ok(())
    })
    .expect("registers");
    // A step limit as well, so the run's steps are really counted.
    it.set_limits(
        Limits::none()
            .with_max_memory(40 * MIB)
            .with_max_steps(1_000_000),
    )
    .expect("the allocator is installed");
    // Two layers fit; the third is refused, and `stopped` cannot catch it.
    let e = it.run_str(
        "<< >> begingroup << >> begingroup probe
         { << >> begingroup } stopped pop probe",
    );
    assert_eq!(e, Err(PsError::MemoryExceeded));
    assert!(it.steps_used() > 0, "the steps are really counted");
    // Only the first probe ran, inside the two groups.
    assert_eq!(*log.borrow(), [(2, Some(2))]);
    // The run's groups ended with it.
    assert_eq!(it.open_group_count(), 0);
    assert_eq!(it.innermost_group_serial(), None);
    // Lift the limit: the refused group took no serial, so the next one is 3
    // (the two that opened are 1 and 2), not 4.
    it.set_limits(Limits::none()).expect("limits");
    it.run_str("<< >> begingroup probe").expect("runs");
    assert_eq!(log.borrow()[1], (1, Some(3)));
}
