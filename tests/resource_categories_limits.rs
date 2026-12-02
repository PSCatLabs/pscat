//! `resourceforall` under the step, time and memory limits (#1218, #1602).
//! It looks at every instance of a category and matches a template against
//! each, so a category with many instances (or a template that backtracks)
//! is paid for in steps, and the clock is read while it works. No test here
//! measures wall time (AGENTS.md): a limit is tested by the error it makes
//! and the state it leaves.

use std::time::Duration;

mod common;

use pscat::{Interp, Limits, PsError};

/// A category of its own with `n` integer-keyed instances (a name would be
/// interned once and stay: AGENTS.md "a heap-peak test uses names that are not
/// already interned", but these are counted in steps, not bytes).
fn with_instances(n: usize) -> Interp {
    let mut it = Interp::new();
    it.run_str(&format!(
        "currentglobal true setglobal /Big /Generic /Category findresource dup length dict copy \
         /Category defineresource pop setglobal \
         0 1 {} {{ 1 /Big defineresource pop }} for",
        n - 1
    ))
    .expect("define the instances");
    it
}

const LIST_ALL: &str = "(*) { pop } 100 string /Big resourceforall";

#[test]
fn the_snapshot_alone_can_hit_the_step_limit() {
    // 50 000 instances are 781 steps to look at, at a step per 64. The
    // template matches none, so the procedure never runs: only the listing's
    // own charge can stop it.
    let mut it = with_instances(50_000);
    let cap = it.steps_used() + 500;
    it.set_limits(Limits::none().with_max_steps(cap))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("(nothing*) { pop } 100 string /Big resourceforall"),
        Err(PsError::StepsExceeded)
    );
}

#[test]
fn the_charge_is_for_the_instances_not_the_loop() {
    // 20 000 instances matching nothing: the procedure never runs, so every
    // step used is the listing's own (the snapshot and the matching).
    let mut it = with_instances(20_000);
    it.set_limits(Limits::none().with_max_steps(1_000_000))
        .expect("no memory limit");
    let before = it.steps_used();
    it.run_str("(nothing*) { pop } 100 string /Big resourceforall")
        .expect("lists nothing");
    assert!(
        it.steps_used() - before >= 20_000,
        "a step per instance at least, used {}",
        it.steps_used() - before
    );
}

#[test]
fn a_long_template_is_charged_by_the_entry() {
    // The template backtracks over every name it is tried against.
    let mut it = Interp::new();
    it.run_str(
        "currentglobal true setglobal /Many /Generic /Category findresource dup length dict copy \
         /Category defineresource pop setglobal \
         1 1 3000 { 20 string cvs cvn 1 /Many defineresource pop } for",
    )
    .expect("define");
    it.set_limits(Limits::none().with_max_steps(5_000_000))
        .expect("no memory limit");
    let template = "*a".repeat(20_000);
    let before = it.steps_used();
    it.run_str(&format!(
        "({template}) {{ pop }} 100 string /Many resourceforall"
    ))
    .expect("matches nothing");
    // 20 000 * 2 bytes of template against ~4-byte names, 3000 names.
    assert!(
        it.steps_used() - before >= 30_000,
        "used {}",
        it.steps_used() - before
    );
}

#[test]
fn listing_many_instances_hits_the_time_limit() {
    let mut it = with_instances(50_000);
    it.set_limits(Limits::none().with_max_time(Duration::from_millis(1)))
        .expect("no memory limit");
    // A template nothing matches, so the procedure never runs and nothing but
    // the listing itself can notice the clock.
    let r = it.run_str("100 { (nothing*) { pop } 100 string /Big resourceforall } repeat");
    assert_eq!(r, Err(PsError::TimeExceeded));
}

#[test]
fn a_stopped_listing_leaves_the_interpreter_usable() {
    let mut it = with_instances(50_000);
    it.set_limits(Limits::none().with_max_steps(100_000))
        .expect("no memory limit");
    assert_eq!(it.run_str(LIST_ALL), Err(PsError::StepsExceeded));
    it.set_limits(Limits::none()).expect("no memory limit");
    it.capture_stdout();
    it.run_str("0 (*) { pop 1 add } 100 string /Big resourceforall =")
        .expect("lists again");
    assert_eq!(
        String::from_utf8_lossy(it.captured_stdout()).trim(),
        "50000"
    );
}

#[test]
fn one_long_match_cannot_outrun_the_time_limit() {
    // A 100 000-byte name and a template of `*`, 50 000 `a`s and a `b`: a match
    // that backtracks about 5e9 steps (seconds). The match polls the clock
    // from inside, so a 50 ms limit stops it in a fraction of that.
    let mut it = Interp::new();
    it.run_str(
        "currentglobal true setglobal /Long /Generic /Category findresource dup length dict copy \
         /Category defineresource pop setglobal \
         /n 100000 string def 0 1 99999 { n exch 97 put } for \
         n cvn 1 /Long defineresource pop \
         /t 50002 string def t 0 42 put 1 1 50000 { t exch 97 put } for t 50001 98 put",
    )
    .expect("setup");
    it.set_limits(Limits::none().with_max_time(Duration::from_millis(50)))
        .expect("no memory limit");
    let (r, cpu) = common::cpu_time_of(|| it.run_str("t { pop } 100 string /Long resourceforall"));
    assert_eq!(r, Err(PsError::TimeExceeded));
    assert!(cpu < Duration::from_secs(1), "stopped after {cpu:?} of CPU");
}

#[test]
fn listing_fonts_is_charged_a_step_per_name() {
    // The catalog is read before it can be charged, but each name it yields
    // is looked at and counted: the standard 35 alone are 35 steps.
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_steps(10_000_000))
        .expect("no memory limit");
    let before = it.steps_used();
    it.run_str("(Nothing-matches*) { pop } 100 string /Font resourceforall")
        .expect("lists nothing");
    assert!(
        it.steps_used() - before >= 35,
        "used {}",
        it.steps_used() - before
    );
}

#[test]
fn a_huge_template_is_charged_before_it_is_copied() {
    let mut it = Interp::new();
    it.run_str("/T 16000000 string def").expect("template");
    it.set_limits(Limits::none().with_max_steps(1000))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("T { pop } 100 string /NoInstances resourceforall"),
        Err(PsError::StepsExceeded)
    );
    assert!(it.steps_used() > 1000);
}

#[test]
fn a_global_define_over_a_local_instance_charges_the_journal_copy_first() {
    // Inside a `save` the local table is copied whole before an instance is
    // removed from it (#1624): 50 000 instances are 781 steps, which a limit
    // of 500 stops, with neither table changed (the global one stays empty
    // and the local instance is still there).
    let mut it = with_instances(50_000);
    it.run_str("save").expect("a live save");
    let before = it.steps_used();
    it.set_limits(Limits::none().with_max_steps(before + 500))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("true setglobal 0 2 /Big defineresource"),
        Err(PsError::StepsExceeded)
    );
    assert!(it.steps_used() > before, "the copy was charged");
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str(
        "clear true setglobal 0 (*) { pop 1 add } 100 string /Big resourceforall \
         false setglobal 0 /Big findresource",
    )
    .expect("read back");
    let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(stack, ["0", "1"], "nothing was written to either table");
}

#[test]
fn a_global_define_of_a_new_key_does_not_pay_for_the_local_table() {
    // Nothing is removed, so nothing is copied: no journal, no charge.
    let mut it = with_instances(50_000);
    it.run_str("save").expect("a live save");
    let before = it.steps_used();
    it.set_limits(Limits::none().with_max_steps(before + 500))
        .expect("no memory limit");
    it.run_str("true setglobal -1 2 /Big defineresource")
        .expect("under the limit");
}
