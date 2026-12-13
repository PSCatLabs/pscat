//! lib/oop.ps (#1780, #1781): classes, send, self and super, traits,
//! protocols and self-description. The check corpus in
//! tests/data/oop_checks.ps runs everything the phase 1 prototype's
//! examples/oop/proto_check.ps checked, against the library, plus the repros
//! from that work's review; Ghostscript must print the same lines.
//! The library's guard errors are in its %%SelfTest blocks.
mod common;

use common::CommandDeadline as _;
use pscat::Interp;
use std::process::Command;

const FUNCTIONAL: &str = include_str!("../lib/functional.ps");
const ASPECT: &str = include_str!("../lib/aspect.ps");
const OOP: &str = include_str!("../lib/oop.ps");
const CHECKS: &str = include_str!("data/oop_checks.ps");
const ALL_PASSED: &str = "88 of 88 checks passed\n";

/// The whole program as one file, as Ghostscript gets it: the check corpus
/// after the three libraries, with an optional first line.
fn program(prefix: &str) -> String {
    format!("{prefix}\n{FUNCTIONAL}\n{ASPECT}\n{OOP}\n{CHECKS}")
}

fn run_checks(prefix: &str) -> Vec<u8> {
    let mut it = Interp::with_page(100, 100).expect("test page");
    it.capture_stdout();
    let src = program(prefix);
    it.run_str(&src)
        .unwrap_or_else(|e| panic!("checks: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "a dictionary was left open");
    assert!(it.operand_stack().is_empty(), "operands were left behind");
    it.captured_stdout().to_vec()
}

fn assert_all_pass(out: &[u8]) {
    let text = String::from_utf8_lossy(out);
    let failed: Vec<&str> = text.lines().filter(|l| !l.starts_with("ok")).collect();
    assert_eq!(failed, [ALL_PASSED.trim_end()], "{text}");
}

#[test]
fn every_check_passes_on_pscat() {
    assert_all_pass(&run_checks(""));
}

#[test]
fn every_check_passes_with_packed_procedures() {
    // Class bodies are packed arrays under `true setpacking`; compiling them
    // must give the same classes.
    assert_eq!(run_checks("true setpacking"), run_checks(""));
}

fn gs_output(prefix: &str, tag: &str) -> Vec<u8> {
    let scratch = common::scratch_dir(tag);
    let file = scratch.join("oop_checks.ps");
    std::fs::write(&file, program(prefix)).expect("write gs program");
    let out = Command::new("gs")
        .args(["-q", "-dNODISPLAY", "-dBATCH", "-dNOPAUSE"])
        .arg(&file)
        .output_deadline()
        .expect("gs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    out.stdout
}

#[test]
fn ghostscript_prints_the_same_checks() {
    if !common::gs_available() {
        return;
    }
    let native = run_checks("");
    assert_all_pass(&native);
    assert_eq!(
        String::from_utf8_lossy(&gs_output("", "oop-gs")),
        String::from_utf8_lossy(&native)
    );
    assert_eq!(
        String::from_utf8_lossy(&gs_output("true setpacking", "oop-gs-packed")),
        String::from_utf8_lossy(&native)
    );
}

#[test]
fn describe_prints_the_class_its_fields_and_its_messages() {
    // The check corpus compares oop--describe's text; this checks that
    // /describe prints that text, for a class and for an instance.
    let mut it = Interp::with_page(100, 100).expect("test page");
    it.capture_stdout();
    it.run_str(OOP).expect("oop library");
    it.run_str(
        "/Disc Object << /r 10 >> classbegin
           /area (-- n) (The area.) oop-doc /area { r r mul } def
         classend def
         /describe Disc send /describe << >> /new Disc send send Disc oop--describe print",
    )
    .unwrap_or_else(|e| panic!("describe: {}", it.error_report(&e)));
    let text = String::from_utf8_lossy(it.captured_stdout()).into_owned();
    let third = text.len() / 3;
    assert_eq!(text.len() % 3, 0, "{text}");
    assert_eq!(&text[..third], &text[third..2 * third], "{text}");
    assert_eq!(&text[..third], &text[2 * third..], "{text}");
    assert!(
        text.starts_with(
            "Disc < Object\n  fields:\n    /r 10\n  messages:\n    /area  (-- n)  The area.\n"
        ),
        "{text}"
    );
}

#[test]
fn the_fixed_operator_list_covers_every_pscat_operator() {
    // A field named like an operator the list misses would be read as the
    // operator wherever bind had captured it. `]` and `>>` cannot be field names.
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(OOP).expect("oop library");
    it.run_str(
        "systemdict { type /operatortype eq {
           dup oop--operators exch known 1 index (]) cvn eq or 1 index (>>) cvn eq or
           { pop } { = } ifelse } { pop } ifelse } forall",
    )
    .expect("scan systemdict");
    assert_eq!(String::from_utf8_lossy(it.captured_stdout()), "");
}

#[test]
fn loading_the_library_defines_only_its_own_names() {
    let mut it = Interp::new();
    it.run_str("/before userdict length def").expect("count");
    it.run_str(OOP).expect("oop library");
    it.run_str(
        "/extra [ userdict { pop dup /before eq { pop } { dup length string cvs
           dup (oop-) anchorsearch { pop pop pop } { pop
             [ (classbegin) (classend) (send) (self) (super) (Object) ]
             false exch { 2 index eq or } forall { pop } if } ifelse } ifelse } forall ] def",
    )
    .expect("scan userdict");
    let stack = it.operand_stack();
    assert!(stack.is_empty(), "{stack:?}");
    it.run_str("extra length").expect("length");
    assert_eq!(it.operand_stack()[0].repr(), "0", "a name outside oop-");
}

// --- Send cost, in interpreter steps, through the CLI's step limit. ---

const COST_PREAMBLE: &str = "(lib/oop.ps) run
/A Object << /peer null >> classbegin
  /noop { } def
  /viaself { { /noop self send } repeat } def
  /bare { { noop } repeat } def
  /local { 1 dict begin { /noop self send } repeat end } def
  /other { { /noop peer send } repeat } def
classend def
/a << >> /new A send def /b << /peer a >> /new A send def
";
const CALLS: u64 = 2000;

/// Whether `body` (with N for the call count) finishes within `budget` steps.
fn finishes(body: &str, calls: u64, budget: u64) -> bool {
    let src = format!(
        "{COST_PREAMBLE}{}\n(DONE) =\n",
        body.replace('N', &calls.to_string())
    );
    let out = Command::new(env!("CARGO_BIN_EXE_pscat"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["--headless", "--max-steps", &budget.to_string(), "-"])
        .output_with_input(src.as_bytes())
        .expect("pscat");
    out.status.success() && out.stdout.ends_with(b"DONE\n")
}

/// The fewest steps `body` needs with `calls` calls, found by bisecting the
/// step limit.
fn fewest_steps(body: &str, calls: u64) -> u64 {
    let mut hi = 1024;
    while !finishes(body, calls, hi) {
        hi *= 2;
        assert!(hi < 1 << 32, "{body} never finishes");
    }
    let mut lo = hi / 2;
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if finishes(body, calls, mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

#[test]
fn send_costs_stay_within_their_recorded_bounds() {
    // Measured for #1780 and again for #1781 (notes/1781-oop-traits-protocols.md),
    // per call in a repeat loop: a bare call 2, a compiled self send 2, a self
    // send under a local dictionary about 210, a send from outside about 300,
    // a send to another object from a method about 350. A compiled self send must fit the bare
    // calls' own budget (slack for the one send that starts the loop); the
    // negative control shows that budget tells a send from a bare call.
    let bare = fewest_steps("N /bare a send", CALLS);
    let base = fewest_steps("N /viaself a send", 0);
    assert!(
        finishes("N /viaself a send", CALLS, bare + 10),
        "a self send was not compiled to a bare call"
    );
    assert!(
        !finishes("N /local a send", CALLS, bare + 10),
        "the budget does not tell a send from a bare call"
    );
    assert!(
        finishes("N { /noop a send } repeat", CALLS, base + CALLS * 350),
        "a send from outside costs more than 350 steps"
    );
    assert!(
        finishes("N /other b send", CALLS, base + CALLS * 400),
        "a send to another object costs more than 400 steps"
    );
}
