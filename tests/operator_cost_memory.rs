//! Operator cost conformance under `--max-memory` (#1524, Codex round 1 on
//! PR #1535): every probe the cost harness lists `linear` that grows the heap
//! by 8 MiB or more is refused under a cap of half that growth, before it
//! takes much more than the cap, with its operands as they were. The memory
//! limit counts the whole process's heap, so this is a binary of its own with
//! one test. The harness: `tests/cost_harness/mod.rs`.

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

mod common;
mod cost_harness;

#[test]
fn large_copies_are_refused_by_the_memory_cap_before_they_are_made() {
    cost_harness::run_memory_checks();
}
