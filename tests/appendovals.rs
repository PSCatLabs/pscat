//! `.appendovals` (#1587): many ellipses appended to the current path in one
//! call. The path it makes is the one paintkit's `pjoval` and drykit's
//! `dkoval` make, segment for segment and bit for bit in device space; a
//! call that fails (a bad operand, a `setbbox` box, a limit) leaves the path
//! and its operands as they were; and its work is charged, a step an
//! ellipse. The arithmetic itself is pinned bit for bit against the library
//! procedures' source in `src/ops/ovals.rs`; the memory cap is
//! `tests/appendovals_memory.rs`.

use pscat::gfx::PathElement;
use pscat::{Interp, Limits, PsError};

fn load(it: &mut Interp) {
    for path in ["lib/artkit.ps", "lib/paintkit.ps", "lib/drykit.ps"] {
        let src = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        it.run_source(&src)
            .unwrap_or_else(|e| panic!("{path} failed to load: {}", it.error_report(&e)));
    }
}

/// The current path in device space, every coordinate as its bits, so a
/// -0.0 and a 0.0 differ.
fn path_bits(it: &Interp) -> Vec<Vec<u32>> {
    it.gfx()
        .state()
        .path
        .elements()
        .iter()
        .map(|e| match *e {
            PathElement::Move(p) => vec![0, p.x.to_bits(), p.y.to_bits()],
            PathElement::Line(p) => vec![1, p.x.to_bits(), p.y.to_bits()],
            PathElement::Curve(a, b, p) => vec![
                2,
                a.x.to_bits(),
                a.y.to_bits(),
                b.x.to_bits(),
                b.y.to_bits(),
                p.x.to_bits(),
                p.y.to_bits(),
            ],
            PathElement::Close => vec![3],
        })
        .collect()
}

/// `n` rows of operands, a seeded mix of integers, reals and zeros, as
/// PostScript array source: stride 4 rows when `turned` is false, else 6.
fn rows(n: usize, turned: bool) -> String {
    let mut state: u64 = 1587;
    let mut next = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as u32
    };
    let mut out = String::from("[");
    for _ in 0..n {
        let width = if turned { 6 } else { 4 };
        for k in 0..width {
            let r = next();
            let v = match r % 7 {
                0 => "0".to_string(),
                1 => "-0.0".to_string(),
                2 => format!("{}", (r % 200) as i32 - 100),
                _ if turned && (k == 2 || k == 3) => {
                    // a direction: a unit-ish vector component
                    format!("{:.6}", (r % 2001) as f64 / 1000.0 - 1.0)
                }
                _ => format!("{:.5}", (r % 100_000) as f64 / 397.0 - 60.0),
            };
            out.push_str(&v);
            out.push(' ');
        }
    }
    out.push(']');
    out
}

/// Under a CTM that is neither axis-aligned nor a whole scale.
const CTM: &str = "37.5 -12.25 translate 1.37 0.81 scale 23.5 rotate";

#[test]
fn axis_ovals_are_the_paths_pjoval_makes() {
    let mut it = Interp::with_page(400, 400).expect("page");
    load(&mut it);
    let rows = rows(500, false);
    it.run_str(&format!(
        "/rows {rows} def {CTM} \
         newpath 5 5 moveto 0 4 rows length 1 sub {{ rows exch 4 getinterval aload pop pjoval }} for"
    ))
    .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    let library = path_bits(&it);
    it.run_str("newpath 5 5 moveto rows 4 0.5523 .appendovals")
        .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    let native = path_bits(&it);
    // The first ellipse's moveto replaces the pending one, in both.
    assert_eq!(library.len(), 500 * 6);
    assert!(library == native, "the paths differ");
}

#[test]
fn turned_ovals_are_the_paths_dkoval_makes() {
    let mut it = Interp::with_page(400, 400).expect("page");
    load(&mut it);
    let rows = rows(500, true);
    it.run_str(&format!(
        "/rows {rows} def {CTM} newpath \
         0 6 rows length 1 sub {{ rows exch 6 getinterval aload pop \
           /dkeb exch def /dkea exch def /dkey exch def /dkex exch def \
           /dkcy exch def /dkcx exch def dkoval }} for"
    ))
    .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    let library = path_bits(&it);
    it.run_str("newpath rows 6 0.5523 .appendovals")
        .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    let native = path_bits(&it);
    assert_eq!(library.len(), 500 * 6);
    assert!(library == native, "the paths differ");
}

#[test]
fn a_packed_array_and_an_empty_one_are_taken() {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.capture_stdout();
    it.run_str(
        "true setpacking /p { 10 10 3 2 } def false setpacking \
         newpath /p load 4 0.5523 .appendovals pathbbox 4 array astore == \
         newpath [] 6 1 .appendovals { (x) = } { (x) = } { (x) = } { (x) = } pathforall count =",
    )
    .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    assert_eq!(it.captured_stdout(), b"[7.0 8.0 13.0 12.0]\n0\n");
}

/// Each call fails with `err` and leaves the operand stack (its digest
/// printed by `count` and the operands' types) and the path as they were.
#[test]
fn a_refused_call_leaves_its_operands_and_the_path() {
    for (call, err) in [
        ("(x) 4 1", "typecheck"),
        ("[1 2 3 4] 4.0 1", "typecheck"),
        ("[1 2 3 4] 4 (k)", "typecheck"),
        ("[1 2 3 4] 5 1", "rangecheck"),
        ("[1 2 3 4] 0 1", "rangecheck"),
        ("[1 2 3 4 5] 4 1", "rangecheck"),
        ("[1 2 3 4 5 6] 4 1", "rangecheck"),
        ("4 1", "stackunderflow"),
        // a bad element after a hundred good ellipses: they are taken back
        ("[ 100 { 10 10 3 2 } repeat 1 (y) 3 4 ] 4 1", "typecheck"),
        // the last of 2000 ellipses leaves the setbbox box
        (
            "[ 1999 { 10 10 3 3 } repeat 500 500 3 3 ] 4 0.5523",
            "rangecheck",
        ),
    ] {
        let mut it = Interp::with_page(100, 100).expect("page");
        it.capture_stdout();
        it.run_str(&format!(
            "/s {{ count dup {{ dup index type =only ( ) print 1 sub }} repeat pop count = }} def \
             newpath 0 0 100 100 setbbox 1 1 moveto 2 2 lineto \
             {call} s \
             {{ .appendovals }} stopped = $error /errorname get = s \
             0 {{ pop pop 1 add }} {{ pop pop 1 add }} {{ 6 {{ pop }} repeat 1 add }} {{ 1 add }} pathforall = \
             {{ 200 200 lineto }} stopped ="
        ))
        .unwrap_or_else(|e| panic!("{call}: {}", it.error_report(&e)));
        let out = String::from_utf8(it.captured_stdout().to_vec()).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[1], "true", "{call}: {out}");
        assert_eq!(lines[2], err, "{call}: {out}");
        assert_eq!(lines[0], lines[3], "{call}: operands kept: {out}");
        // The two segments before it, and the setbbox box still in force.
        assert_eq!(lines[4], "2", "{call}: path kept: {out}");
        assert_eq!(lines[5], "true", "{call}: box kept: {out}");
    }
}

fn steps(n: u64) -> Limits {
    Limits::none().with_max_steps(n)
}

/// The steps a call of `n` axis ovals costs, over the same call with none.
fn charge_of(n: usize) -> u64 {
    let run = |count: usize| {
        let mut it = Interp::with_page(100, 100).expect("page");
        it.run_str(&format!(
            "/r [ {count} {{ 10 10 3 2 }} repeat ] def newpath"
        ))
        .expect("setup");
        it.set_limits(steps(u64::MAX / 2)).expect("limits");
        it.run_str("r 4 0.5523 .appendovals").expect("runs");
        it.steps_used()
    };
    run(n) - run(0)
}

#[test]
fn every_ellipse_is_a_step() {
    // Charged in the loop (every 1024) and on the way out (the rest).
    for n in [0, 1, 1023, 1024, 1025, 2048, 5000] {
        assert_eq!(charge_of(n), n as u64, "{n} ellipses");
    }
}

#[test]
fn the_ellipses_built_before_a_failure_are_charged() {
    // The last look on an error return counts what was built: a bad
    // element in ellipse 1501 is 1500 ellipses' work (checklist item 4).
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str("/r [ 1500 { 10 10 3 2 } repeat 1 1 (z) 1 ] def /r0 [ (z) 1 1 1 ] def newpath")
        .expect("setup");
    it.set_limits(steps(u64::MAX / 2)).expect("limits");
    it.run_str("{ r0 4 1 .appendovals } stopped pop clear")
        .expect("runs");
    let base = it.steps_used();
    it.run_str("{ r 4 1 .appendovals } stopped pop clear")
        .expect("runs");
    assert_eq!(it.steps_used() - base, 1500);
}

#[test]
fn a_step_limit_stops_the_call_with_the_path_and_operands_as_they_were() {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str("/r [ 200000 { 10 10 3 2 } repeat ] def newpath 1 1 moveto 5 5 lineto")
        .expect("setup");
    let before = it.steps_used();
    it.set_limits(steps(before + 50_000)).expect("limits");
    let err = it
        .run_str("77 r 4 0.5523 .appendovals 1 pop")
        .expect_err("over the limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > before, "the call was charged");
    let report = it.error_report(&err);
    assert!(
        report.contains("OffendingCommand: .appendovals;"),
        "stopped inside the operator: {report}"
    );
    it.set_limits(Limits::none()).expect("none");
    it.capture_stdout();
    it.run_str(
        "count = 0 { pop pop 1 add } { pop pop 1 add } { 6 { pop } repeat 1 add } { 1 add } pathforall =",
    )
    .expect("state");
    assert_eq!(it.captured_stdout(), b"4\n2\n", "operands and path kept");
}

#[test]
fn a_step_limit_beats_the_error_that_ended_the_call() {
    // The bad element is past the cap: the last look finds the cap passed,
    // and that is the error, not the typecheck.
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str("/r [ 3000 { 10 10 3 2 } repeat 1 1 (z) 1 ] def newpath")
        .expect("setup");
    let before = it.steps_used();
    it.set_limits(steps(before + 2500)).expect("limits");
    let err = it
        .run_str("r 4 1 .appendovals")
        .expect_err("over the limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > before);
}
