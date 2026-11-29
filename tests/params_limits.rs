//! The parameter and cache operators under the step and time limits (#1270).
//! They look at a fixed table of parameters, or at the operand stack down to
//! a mark, never at a program's whole dictionary, and each charges that walk
//! to `--max-steps` and looks at `--max-time` before it changes anything.
//! The memory limit has its own binary (`params_memory.rs`).
//!
//! No test here measures wall time (AGENTS.md): a limit is tested by the
//! error it produces and the state it leaves.

use pscat::{Interp, Limits, PsError};

/// The operand stack with limits lifted, one line.
fn stack_after(it: &mut Interp, src: &str) -> String {
    it.set_limits(Limits::none()).expect("no memory limit");
    it.capture_stdout();
    it.run_str(src).expect("the interpreter still runs");
    String::from_utf8_lossy(it.captured_stdout())
        .trim()
        .to_string()
}

/// A mark with a million operands above it. Making it is charged too (a step
/// per 64 slots for `array` and `aload`, #1524), so it is made with no limit
/// set and the walk down it is the only cost under one.
const DEEP: &str = "mark 1000000 array aload pop";

/// An interpreter holding `setup`'s operands, made with no limits, then under
/// `limits` (a fresh step count).
fn holding(setup: &str, limits: Limits) -> Interp {
    let mut it = Interp::new();
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str(setup).expect("a deep stack");
    it.set_limits(limits).expect("no memory limit");
    it
}

#[test]
fn setcacheparams_charges_the_walk_down_a_deep_stack() {
    let mut it = holding(DEEP, Limits::none().with_max_steps(5_000));
    assert_eq!(it.run_str("setcacheparams"), Err(PsError::StepsExceeded));
    // Refused before anything was done: the mark and the million operands
    // are still there, and the cache parameters are the defaults.
    assert_eq!(
        stack_after(
            &mut it,
            "count = currentcacheparams exch pop exch pop exch pop ="
        ),
        "1000001\n10000"
    );
}

#[test]
fn setucacheparams_charges_the_walk_down_a_deep_stack() {
    let mut it = holding(DEEP, Limits::none().with_max_steps(5_000));
    assert_eq!(it.run_str("setucacheparams"), Err(PsError::StepsExceeded));
    assert_eq!(
        stack_after(&mut it, "count = ucachestatus 5 1 roll pop pop pop pop ="),
        "1000001\n0"
    );
}

#[test]
fn a_deep_stack_under_generous_limits_is_dropped_whole() {
    // The same walk, with room for it: the operands and the mark go, and the
    // last three values are the parameters.
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_steps(1_000_000))
        .expect("no memory limit");
    it.run_str("7 mark 1000000 array aload pop pop pop 500000 100 2000 setcacheparams")
        .expect("within the limits");
    assert_eq!(
        stack_after(
            &mut it,
            "count = cachestatus 7 1 roll pop pop pop pop pop pop ="
        ),
        "1\n2000"
    );
}

/// Steps one call of `body` takes beyond `same_shape`, a body of the same
/// objects with the operator replaced by one that does no work, measured over
/// `n` repeats.
fn extra_steps(body: &str, same_shape: &str, n: u64) -> u64 {
    let run = |body: &str| {
        let mut it = Interp::new();
        // Steps are counted only while some limit is set.
        it.set_limits(Limits::none().with_max_steps(u64::MAX / 2))
            .expect("no memory limit");
        it.run_str(&format!("{n} {{ {body} }} repeat"))
            .expect("runs");
        it.steps_used()
    };
    (run(body) - run(same_shape)) / n
}

#[test]
fn every_parameter_call_is_charged_for_its_table_walk() {
    // One step per eight table entries, rounded up, beyond the operator's own:
    // the user table has 20 parameters and 4 refused names, the system table
    // 35 and 3, `%os%` 11 entries. A call that were free would show 0.
    for (body, same_shape, floor) in [
        ("currentuserparams pop", "1 pop", 3),
        ("currentsystemparams pop", "1 pop", 5),
        (
            "<< /MaxFormItem 1 >> setuserparams",
            "<< /MaxFormItem 1 >> pop",
            4,
        ),
        (
            "<< /MaxFormCache 1 >> setsystemparams",
            "<< /MaxFormCache 1 >> pop",
            5,
        ),
        ("(%os%) currentdevparams pop", "(%os%) 1 pop", 2),
    ] {
        let per = extra_steps(body, same_shape, 1000);
        assert!(
            per >= floor,
            "{body}: {per} extra steps a call, want {floor}"
        );
    }
}

#[test]
fn a_save_loop_of_parameter_changes_hits_the_step_limit() {
    // `save` shares the user parameters, and the first write after it copies
    // them: the loop is still bounded by the step limit, and `restore` brings
    // the value back each round.
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_steps(50_000))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("100000000 { save << /MaxFormItem 1 >> setuserparams restore } repeat"),
        Err(PsError::StepsExceeded)
    );
    assert_eq!(
        stack_after(&mut it, "currentuserparams /MaxFormItem get ="),
        "100000"
    );
}

#[test]
fn a_dictionary_of_a_million_entries_costs_the_table_not_the_dictionary() {
    // The operators read the keys they know, never walk the operand.
    let mut it = Interp::new();
    it.run_str("/big 1000000 dict def 0 1 999999 { big exch 0 put } for")
        .expect("a big dictionary");
    it.set_limits(Limits::none().with_max_steps(1_000))
        .expect("no memory limit");
    it.run_str("big setuserparams big setsystemparams")
        .expect("two table walks fit in a thousand steps");
}

#[test]
fn a_mark_search_that_fails_is_charged_too() {
    // No mark anywhere: the search still walks the whole stack each time, so
    // a loop of failing calls is stopped by the step limit (Codex round 1, 1).
    for setter in ["setcacheparams", "setucacheparams"] {
        let mut it = Interp::new();
        it.set_limits(Limits::none().with_max_steps(5_000))
            .expect("no memory limit");
        assert_eq!(
            it.run_str(&format!(
                "100000 array aload pop 100 {{ {{ {setter} }} stopped pop }} repeat"
            )),
            Err(PsError::StepsExceeded),
            "{setter}"
        );
    }
}

#[test]
fn a_failing_mark_search_costs_steps_in_proportion_to_the_stack() {
    // The charge is real, not only a limit that happened to trip: a failed
    // call over 100000 operands costs at least 1500 steps.
    let mut it = holding(
        "100000 array aload pop",
        Limits::none().with_max_steps(u64::MAX / 2),
    );
    it.run_str("{ setcacheparams } stopped pop").unwrap();
    assert!(it.steps_used() >= 1_500, "{}", it.steps_used());
}

#[test]
fn a_string_copy_is_charged_even_when_a_later_key_fails() {
    // The copy of a big string is made while the dictionary is checked, so
    // its steps are paid then, not after every key passed (Codex round 1, 2).
    for (setter, good, bad) in [
        ("setuserparams", "/JobName big", "/WaitTimeout (bad)"),
        (
            "setsystemparams",
            "/CurInputDevice big",
            "/MaxFormCache (bad)",
        ),
    ] {
        let mut it = Interp::new();
        it.run_str("/big 8388608 string def").unwrap();
        it.set_limits(Limits::none().with_max_steps(5_000))
            .expect("no memory limit");
        assert_eq!(
            it.run_str(&format!(
                "100 {{ << {good} {bad} >> {{ {setter} }} stopped {{ pop }} if }} repeat"
            )),
            Err(PsError::StepsExceeded),
            "{setter}"
        );
    }
}
