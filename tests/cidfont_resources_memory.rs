//! A catalog CIDFont under the limits (#1656). The first `findresource` of
//! one reads its face, about 10 MB; that read is asked of the memory cap and
//! counted as work before it is made. The memory limit counts the whole
//! process's heap, and a face once read stays for the process, so this binary
//! has exactly one test and nothing else allocates or loads a face alongside it
//! (the same shape as `encoding_resources_memory.rs`).

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

#[test]
fn reading_a_cidfont_face_is_refused_before_it_is_made_past_a_limit() {
    assert!(pscat::memtrack::installed());
    let mut it = Interp::new();

    // `resourcestatus` and `resourceforall` do not read the face: under a
    // limit far below its size they still answer.
    it.set_limits(Limits::none().with_max_memory(1 << 20))
        .expect("the allocator is installed");
    it.run_str("/CIDFallBack /CIDFont resourcestatus")
        .expect("status reads no face");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("true".into()));
    it.run_str(
        "clear [ (*) { dup length string copy } 100 string /CIDFont resourceforall ] length",
    )
    .expect("listing reads no face");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("3".into()));

    // A step limit below the read's step a KiB: refused, charged, and the
    // operands are back where they were.
    it.set_limits(Limits::none().with_max_steps(2_000))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("/CIDFallBack /CIDFont findresource"),
        Err(PsError::StepsExceeded)
    );
    assert!(it.steps_used() > 0, "the refused read was charged");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("/CIDFont".into()));
    assert_eq!(it.pop().map(|o| o.repr()), Ok("/CIDFallBack".into()));

    // A memory limit of 1 MB: refused before the 10 MB read.
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_memory(1 << 20))
        .expect("the allocator is installed");
    assert_eq!(
        it.run_str("/NotoSansKR-Regular /CIDFont findresource"),
        Err(PsError::MemoryExceeded)
    );
    assert!(it.steps_used() > 0, "the refused call was charged");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("/CIDFont".into()));
    assert_eq!(it.pop().map(|o| o.repr()), Ok("/NotoSansKR-Regular".into()));

    // Room for it: the same lookup reads the face and gives the font.
    it.set_limits(Limits::none().with_max_memory(256 << 20))
        .expect("the allocator is installed");
    it.run_str("/NotoSansKR-Regular /CIDFont findresource /CIDFontType get")
        .expect("finds it within the limit");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("2".into()));
}
