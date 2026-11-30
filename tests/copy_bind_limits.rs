//! The copies `copy`, `putinterval`, `array` and `bind` make against the
//! execution limits (#1524, Codex round 1 on PR #1535). Each case was a
//! limit passed with the work done, or a call stopped half done:
//!
//! - a dictionary `copy` asks the memory cap for its whole peak (the list of
//!   pairs, the destination's grown table) before it writes anything;
//! - inside a `save`, the journal's copy of the destination's whole backing
//!   store is charged before the first write, however short the view;
//! - `array` looks at the clock after it made the array and before it pushes
//!   it, so a time stop leaves the count on the stack;
//! - a `bind` a limit stops leaves the procedure as it was, not half bound.
//!
//! The first three run `pscat`, whose memory limit is its own process's.

use pscat::{Interp, Limits, PsError};
use std::process::Command;

mod common;

use common::CommandDeadline as _;

fn pscat(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_pscat"))
        .args(args)
        .output_deadline()
        .expect("run pscat");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn a_dictionary_copy_is_refused_before_it_is_made() {
    // 100000 entries into an empty dictionary under a 20 MiB cap: refused,
    // with both dictionaries still on the stack and the destination empty.
    let out = pscat(&[
        "--headless",
        "--max-memory",
        "20",
        "--pstack-on-error",
        "-e",
        "/s 100000 dict def 0 1 99999 { dup s 3 1 roll put } for /d 0 dict def s d copy",
    ]);
    assert!(out.contains("limitexceeded (memory)"), "{out}");
    assert!(out.contains("OffendingCommand: copy;"), "{out}");
    assert!(out.contains("Operand stack (2): -dict- -dict-"), "{out}");
}

#[test]
fn the_journal_copy_of_a_destination_is_charged() {
    // A million-slot array costs 15625 steps to make, and the journal's copy
    // of it as much again on the first write inside a `save`: past 20000.
    for prog in [
        "/A 1000000 array def save A 0 1 getinterval dup copy pop (FINISHED) =",
        "/A 1000000 array def save A 0 [] putinterval (FINISHED) =",
    ] {
        let out = pscat(&["--headless", "--max-steps", "20000", "-e", prog]);
        assert!(out.contains("limitexceeded (steps)"), "{prog}: {out}");
        assert!(!out.contains("FINISHED"), "{prog}: {out}");
    }
}

#[test]
fn an_array_made_past_the_clock_is_not_pushed() {
    // 16M nulls take far more than 20 ms to make: the time stop comes before
    // the push, and the count is still the operand.
    let out = pscat(&[
        "--headless",
        "--max-time",
        "0.02",
        "--pstack-on-error",
        "-e",
        "16777216 array",
    ]);
    assert!(out.contains("limitexceeded (time)"), "{out}");
    assert!(out.contains("Operand stack (1): 16777216"), "{out}");
}

#[test]
fn a_stopped_bind_leaves_the_procedure_unbound() {
    let mut it = Interp::new();
    it.set_limits(Limits::none()).expect("no memory limit");
    it.capture_stdout();
    it.run_str("/p [ 1000000 { /pop cvx } repeat ] cvx def")
        .expect("a long procedure of names");
    // Binding it costs about 5000 steps: a cap of 1000 stops it.
    it.set_limits(Limits::none().with_max_steps(1000))
        .expect("no memory limit");
    assert_eq!(it.run_str("/p load bind"), Err(PsError::StepsExceeded));
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str(
        "clear /p load dup 0 get type = dup 999999 get type = \
         true exch { type /nametype eq and } forall =",
    )
    .expect("look at it");
    assert_eq!(
        String::from_utf8_lossy(it.captured_stdout()),
        "nametype\nnametype\ntrue\n"
    );
    // With room for it, it binds whole.
    it.set_limits(Limits::none().with_max_steps(1_000_000))
        .expect("no memory limit");
    it.run_str("/p load bind pop").expect("bind");
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("/p load 999999 get type =").expect("look");
    assert!(
        String::from_utf8_lossy(it.captured_stdout()).ends_with("operatortype\n"),
        "{}",
        String::from_utf8_lossy(it.captured_stdout())
    );
}

#[test]
fn aload_counts_the_operand_stack_growing() {
    // 131070 operands sit just under a doubling of the stack's buffer, so
    // pushing 100 more doubles it (Codex round 2 on PR #1535): asked of the
    // memory cap first, so the refusal leaves every operand and the array.
    let out = pscat(&[
        "--headless",
        "--max-memory",
        "6",
        "--pstack-on-error",
        "-e",
        "/A 100 array def 131070 {0} repeat A aload",
    ]);
    assert!(out.contains("limitexceeded (memory)"), "{out}");
    assert!(out.contains("OffendingCommand: aload;"), "{out}");
    assert!(
        out.contains("Operand stack (131071):"),
        "{}",
        &out[..out.len().min(300)]
    );
}
