//! `resourceforall` under the memory limit (#1218, #1602). It counts the whole
//! process's heap, so this binary has exactly one test and nothing else
//! allocates alongside it (the same shape as `user_objects_memory.rs`).

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

/// The snapshot of a category's instances (one entry each, names and keys
/// both) is asked of the memory cap before it is made, and a refused call
/// leaves its operands where they were.
#[test]
fn listing_past_the_memory_limit_is_refused_before_the_snapshot() {
    assert!(pscat::memtrack::installed());
    let slot = std::mem::size_of::<pscat::Object>();
    let n = 100_000usize;
    let mut it = Interp::new();
    it.run_str(&format!(
        "currentglobal true setglobal /Big /Generic /Category findresource dup length dict copy \
         /Category defineresource pop setglobal \
         0 1 {} {{ 1 /Big defineresource pop }} for",
        n - 1
    ))
    .expect("define the instances");
    // Half the room the snapshot of every instance needs.
    it.set_limits(Limits::none().with_max_memory(n * slot / 2))
        .expect("the allocator is installed");
    assert_eq!(
        it.run_str("(*) { pop } 100 string /Big resourceforall"),
        Err(PsError::MemoryExceeded)
    );
    it.set_limits(Limits::none()).expect("no limit");
    it.capture_stdout();
    it.run_str("count =").expect("the interpreter still runs");
    assert_eq!(
        String::from_utf8_lossy(it.captured_stdout()).trim(),
        "4",
        "template, procedure, scratch and category are all back"
    );

    // Room for it: the same listing runs.
    let mut it2 = Interp::new();
    it2.run_str(&format!(
        "currentglobal true setglobal /Big /Generic /Category findresource dup length dict copy \
         /Category defineresource pop setglobal \
         0 1 {} {{ 1 /Big defineresource pop }} for",
        n - 1
    ))
    .expect("define the instances");
    it2.set_limits(Limits::none().with_max_memory(n * slot * 8 + (8 << 20)))
        .expect("the allocator is installed");
    it2.run_str("(*) { pop } 100 string /Big resourceforall")
        .expect("lists within the limit");
}
