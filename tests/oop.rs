//! lib/oop.ps (#1780, #1781, #1782, #1803, #1815): classes, send, self and super, traits,
//! protocols, self-description, and the callbacks, advice and tracing that
//! work with lib/functional.ps and lib/aspect.ps. The check corpus in
//! tests/data/oop_checks.ps runs everything the phase 1 prototype's
//! proto_check.ps (retired; it is in git history at dea2c67f) checked,
//! against the library, plus the repros from that work's review; Ghostscript
//! must print the same lines.
//! The library's guard errors are in its %%SelfTest blocks.
mod common;

use common::CommandDeadline as _;
use pscat::Interp;
use std::process::Command;

const FUNCTIONAL: &str = include_str!("../lib/functional.ps");
const ASPECT: &str = include_str!("../lib/aspect.ps");
const OOP: &str = include_str!("../lib/oop.ps");
const CHECKS: &str = include_str!("data/oop_checks.ps");
const ALL_PASSED: &str = "144 of 144 checks passed\n";
const TRACE: &str = include_str!("data/oop_trace.ps");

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

// --- Send tracing through lib/aspect.ps (#1782). aop-trace prints, so the
// lines cannot go in the check corpus: tests/data/oop_trace.ps has its own
// expected output, which pscat and Ghostscript must both print. ---

const TRACE_OUTPUT: &str = r#"advice
enter A.getx
leave A.getx
4
enter A.getx
leave A.getx
8
1
switch on
enter A.getx
leave A.getx
1
enter A.twice
leave A.twice
2
enter A.viablock
enter A.getx
leave A.getx
leave A.viablock
1
enter A.{block}
leave A.{block}
1
a failing send prints no leave
enter A.boom
undefined
enter A.frob
undefined
undefined
undefined
an executable name is still a selector
enter A.getx
leave A.getx
1
inside a method, and with fp-map
enter B.ask
enter A.getx
leave A.getx
leave B.ask
1
enter A.getx
leave A.getx
enter T.getx
enter A.getx
leave A.getx
leave T.getx
5
checked as well
enter K.two
leave K.two
3
global allocation
enter A.getx
leave A.getx
1
advice and the switch together
enter T.getx
enter A.getx
leave A.getx
leave T.getx
4
switch off
1
enter A.getx
leave A.getx
4
"#;

fn trace_program(prefix: &str) -> String {
    format!("{prefix}\n{FUNCTIONAL}\n{ASPECT}\n{OOP}\n{TRACE}")
}

fn run_trace(prefix: &str) -> String {
    let mut it = Interp::with_page(100, 100).expect("test page");
    it.capture_stdout();
    it.run_str(&trace_program(prefix))
        .unwrap_or_else(|e| panic!("trace: {}", it.error_report(&e)));
    assert_eq!(it.dict_stack_len(), 3, "a dictionary was left open");
    assert!(it.operand_stack().is_empty(), "operands were left behind");
    String::from_utf8_lossy(it.captured_stdout()).into_owned()
}

#[test]
fn sends_trace_through_aspect_on_pscat() {
    assert_eq!(run_trace(""), TRACE_OUTPUT);
    assert_eq!(run_trace("true setpacking"), TRACE_OUTPUT);
}

#[test]
fn ghostscript_prints_the_same_trace() {
    if !common::gs_available() {
        return;
    }
    for (prefix, tag) in [
        ("", "oop-trace-gs"),
        ("true setpacking", "oop-trace-gs-packed"),
    ] {
        let scratch = common::scratch_dir(tag);
        let file = scratch.join("oop_trace.ps");
        std::fs::write(&file, trace_program(prefix)).expect("write gs program");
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
        assert_eq!(String::from_utf8_lossy(&out.stdout), TRACE_OUTPUT, "{tag}");
    }
}

#[test]
fn the_trace_switch_needs_aspect_loaded() {
    // oop.ps stands alone: tracing is an optional link to aspect.ps, refused
    // by name when the switch is turned on without it, and off is always fine.
    let mut it = Interp::with_page(100, 100).expect("test page");
    it.capture_stdout();
    it.run_str(OOP).expect("oop library");
    it.run_str(
        "false oop-trace
         { true oop-trace } stopped { $error /command get 200 string cvs print } if
         /traced oop--state /traced get def traced = ",
    )
    .unwrap_or_else(|e| panic!("trace switch: {}", it.error_report(&e)));
    assert_eq!(
        String::from_utf8_lossy(it.captured_stdout()),
        "oop: oop-trace needs lib/aspect.ps, which needs lib/functional.ps, loaded firstfalse\n"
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

// --- oop-scratch (#1803) with the real libraries. The check corpus uses a
// stand-in procedure so that it runs on Ghostscript; these are artkit and
// pagekit themselves, on pscat. ---

#[test]
fn a_method_calls_artkit_and_pagekit_through_oop_scratch() {
    let mut it = Interp::with_page(200, 100).expect("test page");
    for lib in [
        include_str!("../lib/artkit.ps"),
        include_str!("../lib/pagekit.ps"),
        OOP,
    ] {
        it.run_str(lib).expect("library");
    }
    it.run_str(
        "/Label Object << /text (Total due) /x 100 /y 40 >> classbegin
           /bare { /Helvetica findfont 40 scalefont setfont text 80 pgzfitmax text x y showctr } def
           /draw {
             { /Helvetica findfont 40 scalefont setfont currentfont /FontMatrix get 0 get
               text 80 pgzfitmax text x y showctr
               currentfont /FontMatrix get 0 get gt } oop-scratch
           } def
         classend def
         /l << >> /new Label send def
         { /bare l send } stopped { $error /command get 200 string cvs } { (none) } ifelse
         /draw l send
         l length countdictstack",
    )
    .expect("label");
    let stack: Vec<String> = it.operand_stack().iter().map(|v| v.repr()).collect();
    assert_eq!(stack.len(), 4, "{stack:?}");
    assert_eq!(
        stack[0],
        "(oop: undeclared field /pgzw defined in a method of Label)"
    );
    assert_eq!(stack[1], "true", "pgzfitmax did not shrink the font");
    // The instance holds its three fields and its class link, nothing of
    // pgzfitmax's or showctr's working names, and no dictionary is left open.
    assert_eq!(&stack[2..], ["4", "3"]);
}

// --- Send cost, in interpreter steps, through the CLI's step limit. ---

const COST_PREAMBLE: &str = "(lib/oop.ps) run
/A Object << /peer null >> classbegin
  /noop { } def
  /viaself { { /noop self send } repeat } def
  /bare { { noop } repeat } def
  /local { 1 dict begin { /noop self send } repeat end } def
  /other { { /noop peer send } repeat } def
  /inscratch { { { /noop self send } repeat } oop-scratch } def
  /scratches { { { } oop-scratch } repeat } def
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
    // Measured for #1780, #1781 and #1782 (notes/1782-oop-functional-aspect.md),
    // and again for #1803 (293 and 343: unchanged),
    // per call in a repeat loop: a bare call 2, a compiled self send 2, a self
    // send under a local dictionary about 205, a send from outside about 295,
    // a send to another object from a method about 345. The ceilings below
    // leave room. A compiled self send must fit the bare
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
    // oop-scratch (#1803) measured about 30 steps a call, and a self send in
    // its body is still compiled to a bare call (its `begin` is inside the
    // library word, so the compiler does not see a local dictionary).
    assert!(
        finishes("N /inscratch a send", CALLS, bare + 60),
        "a self send inside oop-scratch was not a bare call"
    );
    assert!(
        finishes("N /scratches a send", CALLS, base + CALLS * 50),
        "oop-scratch costs more than 50 steps"
    );
}
