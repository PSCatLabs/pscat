//! A long-running stateful program under live saves keeps bounded memory
//! (#1762, psanim#358): the two shapes psanim measured, a step that `put`s
//! into arrays it has just made, and a ring of checkpoints thinned to the
//! newest four with `host_release`. The heap count is process-wide, so this
//! is a test binary of its own with one test, as
//! `tests/host_save_restore_memory_1736.rs` is.
//!
//! `cargo test --profile ci --test save_release_memory_1762 -- --nocapture`
//! prints the measurements.

use pscat::host::Value;
use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

/// Heap growth allowed over the measured stretch: a few tables settling
/// (the journal vector's spare capacity, a hash set's), never a copy per tick.
const SLACK: usize = 256 << 10;

fn live() -> usize {
    pscat::memtrack::live_bytes()
}

/// psanim's tick: a fresh array every tick, filled by `put`, and a little
/// state that lives across ticks. The names are this test's own (never
/// interned by anything else), so a name made in the loop is not free.
const SETUP: &str = "/rlq-board 400 array def 0 1 399 { rlq-board exch 0 put } for \
    /rlq-stats 8 dict def /rlq-n 0 def \
    /rlq-tick { \
      /rlq-n rlq-n 1 add def \
      /rlq-fresh 64 array def 0 1 63 { rlq-fresh exch rlq-n put } for \
      /rlq-fdict 40 dict def 0 1 39 { rlq-fdict exch rlq-n put } for \
      rlq-board rlq-n 400 mod rlq-n put \
      rlq-stats /rlq-last rlq-n put \
    } def";

fn ticks(it: &mut Interp, n: usize) {
    for _ in 0..n {
        it.run_str("rlq-tick").expect("tick");
    }
}

/// Ticks under one live save: before #1762 each tick's fresh array was
/// copied into the journal (and kept alive by it).
fn fresh_arrays_under_a_save() -> (usize, usize) {
    let mut it = Interp::new();
    it.run_str(SETUP).expect("setup");
    let _setup = it.host_save().expect("save");
    ticks(&mut it, 500);
    let m1 = live();
    ticks(&mut it, 5000);
    let m2 = live();
    (m1, m2)
}

/// A checkpoint every 10 ticks, nested in the one before; with `thin`, the
/// oldest beyond the newest four is released. Returns the heap after 50 and
/// after 550 checkpoints.
fn checkpoint_ring(thin: bool) -> (usize, usize) {
    let mut it = Interp::new();
    it.run_str(SETUP).expect("setup");
    let _setup = it.host_save().expect("save");
    let mut ring: std::collections::VecDeque<Value> = Default::default();
    let mut at = [0; 2];
    for checkpoint in 0..550 {
        // The checkpoint comes first, so the setup level itself changes
        // nothing: whatever a released checkpoint copied moves down to it.
        ring.push_back(it.host_save().expect("checkpoint"));
        ticks(&mut it, 10);
        if thin && ring.len() > 4 {
            let old = ring.pop_front().expect("ring");
            it.host_release(&old).expect("release");
        }
        if checkpoint == 49 {
            at[0] = live();
        }
    }
    at[1] = live();
    // The setup save and every kept checkpoint still restore.
    it.run_str("vmstatus pop pop").expect("vmstatus");
    let levels = it.pop_int().expect("level");
    assert_eq!(levels as usize, 1 + if thin { 4 } else { 550 });
    (at[0], at[1])
}

#[test]
fn memory_under_live_saves_stays_bounded() {
    let mb = |b: usize| b as f64 / (1 << 20) as f64;
    let grew = |(a, b): (usize, usize)| b.saturating_sub(a);

    let fresh = fresh_arrays_under_a_save();
    eprintln!(
        "fresh arrays under a save: {:.2} MB after 500 ticks, {:.2} MB after 5500",
        mb(fresh.0),
        mb(fresh.1)
    );
    assert!(
        grew(fresh) < SLACK,
        "a tick's fresh array was copied: {fresh:?}"
    );

    let thinned = checkpoint_ring(true);
    eprintln!(
        "checkpoint ring of 4 (host_release): {:.2} MB at 50 checkpoints, {:.2} MB at 550",
        mb(thinned.0),
        mb(thinned.1)
    );
    assert!(grew(thinned) < SLACK, "the thinned ring grew: {thinned:?}");

    // The control: the same ring with nothing released keeps a copy of the
    // board per checkpoint, so the test can tell.
    let kept = checkpoint_ring(false);
    eprintln!(
        "checkpoint ring, nothing released: {:.2} MB at 50 checkpoints, {:.2} MB at 550",
        mb(kept.0),
        mb(kept.1)
    );
    assert!(
        grew(kept) > 10 * SLACK,
        "the control did not grow: {kept:?}"
    );

    // The memory cap: the journal's copy of a million-slot array that existed
    // at the save is refused under a 4 MB cap; one made after it is not copied.
    for before_save in [true, false] {
        let mut it = Interp::new();
        let setup = "/rlq-big 1000000 array def";
        let prog = if before_save {
            format!("{setup} save pop")
        } else {
            format!("save pop {setup}")
        };
        it.run_str(&prog).expect("setup");
        it.set_limits(Limits::none().with_max_memory(4 << 20))
            .expect("the allocator is installed");
        let got = it.run_str("rlq-big 0 [] putinterval");
        if before_save {
            assert_eq!(got, Err(PsError::MemoryExceeded), "the copy is refused");
        } else {
            assert_eq!(got, Ok(()), "no copy, nothing to refuse");
        }
    }
}
