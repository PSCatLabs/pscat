//! The `Encoding` built-in layer under the memory limit (#1658). It counts the
//! whole process's heap, so this binary has exactly one test and nothing else
//! allocates alongside it (the same shape as `resource_categories_memory.rs`).

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

/// The thirteen arrays made on first use are asked of the memory cap before
/// they are made, and a refused call leaves its operand where it was.
#[test]
fn the_encoding_layer_is_refused_before_it_is_made_past_the_memory_limit() {
    assert!(pscat::memtrack::installed());
    let slot = std::mem::size_of::<pscat::Object>();
    let mut it = Interp::new();
    // Room for a few hundred slots, not the 3328 the layer's arrays take.
    it.set_limits(Limits::none().with_max_memory(256 * slot))
        .expect("the allocator is installed");
    assert_eq!(
        it.run_str("/WinAnsiEncoding findencoding"),
        Err(PsError::MemoryExceeded)
    );
    assert!(it.steps_used() > 0, "the refused call was charged");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("/WinAnsiEncoding".into()));
    // The listing needs the layer too, and is refused the same way.
    assert_eq!(
        it.run_str("(*) { pop } 100 string /Encoding resourceforall"),
        Err(PsError::MemoryExceeded)
    );

    // Room for it: the same lookup runs and the layer is there.
    it.set_limits(Limits::none().with_max_memory(64 << 20))
        .expect("the allocator is installed");
    it.run_str("/WinAnsiEncoding findencoding length")
        .expect("finds it within the limit");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("256".into()));
}
