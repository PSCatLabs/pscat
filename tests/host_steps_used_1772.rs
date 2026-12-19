//! `Interp::steps_used()` called from inside a host operator counts the
//! running slice's steps (#1772), so a host that reads it before and after
//! some work gets the work's cost, whichever way the program is sliced. A
//! host operator named `probe` logs what it reads. Only the supported
//! surface (`Interp`, `Limits`, `Value`) is used.

use std::cell::RefCell;
use std::rc::Rc;

use pscat::{Interp, Limits};

type Log = Rc<RefCell<Vec<u64>>>;

/// An interpreter with a step cap far above anything here (so the count
/// runs) and a `probe` operator that logs `steps_used()`.
fn probing(limits: Limits) -> (Interp, Log) {
    let mut it = Interp::with_page(10, 10).expect("page");
    it.set_limits(limits).expect("limits");
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    it.register_operator("probe", move |i| {
        l.borrow_mut().push(i.steps_used());
        Ok(())
    })
    .expect("registers");
    (it, log)
}

fn capped() -> Limits {
    Limits::none().with_max_steps(100_000_000)
}

/// Objects, an empty counted loop (its iterations are charged by `tick`, not
/// by objects) and a loop with a body, between three probes.
const SRC: &str = "probe 2 3 add pop 0 1 5000 { } for probe \
                   300 { 1 2 add pop } repeat probe";

/// The readings, and the count at the end, for a program run in slices of
/// `slice` steps (0: one `run_str`).
fn readings(slice: usize) -> (Vec<u64>, u64) {
    let (mut it, log) = probing(capped());
    if slice == 0 {
        it.run_str(SRC).expect("runs");
    } else {
        it.begin_source(SRC.as_bytes());
        while it.step_n(slice).expect("steps") {}
    }
    let seen = log.borrow().clone();
    (seen, it.steps_used())
}

#[test]
fn a_host_operator_sees_the_steps_its_slice_has_run() {
    let (seen, end) = readings(0);
    assert_eq!(seen.len(), 3);
    // The first probe is the first object of the program: the slice has
    // run exactly it. (The field alone, which moves at slice ends, said 0.)
    assert_eq!(seen[0], 1, "{seen:?}");
    // The empty loop's 5000 iterations and the repeat's 300 passes of four
    // objects (and the loop's own steps) are all in the later readings.
    assert!(seen[1] - seen[0] >= 5000, "{seen:?}");
    assert!(seen[2] - seen[1] >= 1200, "{seen:?}");
    assert!(end >= seen[2], "{seen:?} {end}");
}

/// The whole point: the same readings and the same end count however the
/// program is sliced, one object at a time included.
#[test]
fn the_readings_do_not_depend_on_where_the_slices_end() {
    let want = readings(0);
    for slice in [1, 2, 3, 7, 64, 511, 512, 4095, 4096, 100_000] {
        assert_eq!(readings(slice), want, "slice {slice}");
    }
}

/// Run one object at a time: the reading inside the operator is what
/// `steps_used()` says between slices straight after, which is exact.
#[test]
fn the_reading_inside_equals_the_exact_count_after_the_slice() {
    let (mut it, log) = probing(capped());
    it.begin_source(SRC.as_bytes());
    let mut checked = 0;
    loop {
        let before = log.borrow().len();
        let more = it.step_n(1).expect("steps");
        if log.borrow().len() > before {
            // The probe was the last object of its one-object slice.
            assert_eq!(*log.borrow().last().unwrap(), it.steps_used());
            checked += 1;
        }
        if !more {
            break;
        }
    }
    assert_eq!(checked, 3);
}

/// Without a limit nothing is counted, inside an operator too.
#[test]
fn without_a_limit_the_reading_stays_zero() {
    // vacuity-ok: zero without a limit is the documented behaviour under test.
    let (mut it, log) = probing(Limits::none());
    it.run_str(SRC).expect("runs");
    assert_eq!(*log.borrow(), vec![0, 0, 0]);
    assert_eq!(it.steps_used(), 0);
}

/// A host call that copies a big value is charged at the program's next
/// look at its limits; the reading inside the operator has it at once.
#[test]
fn a_lookup_copy_is_in_the_reading_at_once() {
    let mut it = Interp::with_page(10, 10).expect("page");
    it.set_limits(capped()).expect("limits");
    let seen = Rc::new(RefCell::new((0_u64, 0_u64)));
    let s = seen.clone();
    it.register_operator("copyprobe", move |i| {
        let before = i.steps_used();
        let v = i.lookup("big");
        assert!(v.is_some());
        *s.borrow_mut() = (before, i.steps_used());
        Ok(())
    })
    .expect("registers");
    it.run_str("/big 20000 array def 0 1 19999 { big exch dup put } for copyprobe")
        .expect("runs");
    let (before, after) = *seen.borrow();
    assert!(after > before, "{before} {after}");
    // And the end count has them once, not twice: the program ends with the
    // operator, so the end is the reading and at most a step or two more.
    let end = it.steps_used();
    assert!(
        (after..=after + 2).contains(&end),
        "reading {after}, end {end}"
    );
}
