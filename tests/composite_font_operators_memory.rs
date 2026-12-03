//! `findencoding` and `undefinefont` under the memory limit (#1272). It counts
//! the whole process's heap, so this binary has exactly one test and nothing
//! else allocates alongside it (the same shape as `limits_memory.rs`).

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

/// A 16 MiB string key is made a name (copied and interned) before the
/// lookup. With room for the string but not for that copy, the call is
/// refused before the copy is made and the string is left on the stack; with
/// room, the same call runs.
#[test]
fn a_huge_string_key_is_refused_before_it_is_made_a_name() {
    assert!(pscat::memtrack::installed());
    const LEN: usize = 16 << 20;
    for op in ["findencoding", "undefinefont"] {
        let mut it = Interp::new();
        it.run_str(&format!("/K {LEN} string def"))
            .expect("a big string");
        it.set_limits(Limits::none().with_max_memory(LEN / 2))
            .expect("the allocator is installed");
        assert_eq!(
            it.run_str(&format!("K {op}")),
            Err(PsError::MemoryExceeded),
            "{op}"
        );
        it.set_limits(Limits::none()).expect("no limit");
        it.capture_stdout();
        it.run_str("count = type =").expect("the operand is back");
        assert_eq!(
            String::from_utf8_lossy(it.captured_stdout()),
            "1\nstringtype\n",
            "{op}"
        );
    }

    // Under a limit with room for the copies, `undefinefont` runs (an
    // all-zero name is no font, so nothing is removed and nothing is pushed).
    let mut it = Interp::new();
    it.run_str(&format!("/K {LEN} string def"))
        .expect("a big string");
    it.set_limits(Limits::none().with_max_memory(LEN * 8))
        .expect("the allocator is installed");
    it.run_str("K undefinefont count").expect("room for it");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("0".into()));
}
