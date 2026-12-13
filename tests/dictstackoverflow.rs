//! `begin` past `MaxDictStack` raises `dictstackoverflow` (#1789). Before,
//! the parameter read back 500 and nothing enforced it, so an endless
//! `begin` loop ran until a step or time budget stopped it. gs 10.07 raises
//! the error at a depth of 510, pushes an array snapshot and resets the
//! dictionary stack; these tests pin pscat's own behaviour (the issue's):
//! a bound of 500, the value the parameter reports, permanent dictionaries
//! included, and the dictionary left on the operand stack, both stacks as
//! they were.

use pscat::{Interp, Limits, PsError};

/// Run `src` and give back what it printed. A step limit is always set, so
/// a `begin` loop that stops raising the error ends in `limitexceeded` and
/// fails the test, rather than hanging it.
fn printed(src: &str) -> String {
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_steps(20_000))
        .expect("no memory limit");
    it.capture_stdout();
    it.run_str(src)
        .unwrap_or_else(|e| panic!("{src:?} failed: {e}"));
    String::from_utf8_lossy(it.captured_stdout())
        .trim()
        .to_string()
}

#[test]
fn an_endless_begin_loop_raises_dictstackoverflow_and_changes_nothing() {
    // The refused `begin` leaves its dictionary operand, the dictionary
    // stack stops at 500, and a handler can unwind it with `end`.
    let out = printed(
        "{ { 1 dict begin } loop } stopped \
         { $error /errorname get == countdictstack == count == type == } if \
         { countdictstack 3 le { exit } if end } loop countdictstack ==",
    );
    assert_eq!(out, "/dictstackoverflow\n500\n1\ndicttype\n3");
}

#[test]
fn the_last_begin_that_fits_is_the_500th_dictionary() {
    // 3 permanent dictionaries, so 497 `begin`s fit and the 498th fails.
    assert_eq!(
        printed("497 { 1 dict begin } repeat countdictstack =="),
        "500"
    );
    assert_eq!(
        printed(
            "497 { 1 dict begin } repeat \
             { 1 dict begin } stopped { $error /errorname get == } if \
             countdictstack == count =="
        ),
        "/dictstackoverflow\n500\n1"
    );
    // `end` makes room again.
    assert_eq!(
        printed("497 { 1 dict begin } repeat end 1 dict begin countdictstack =="),
        "500"
    );
}

#[test]
fn an_uncaught_overflow_is_the_error_and_leaves_the_stacks_as_they_were() {
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_steps(20_000))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("497 { 1 dict begin } repeat 1 dict begin"),
        Err(PsError::DictStackOverflow)
    );
    assert_eq!(PsError::DictStackOverflow.name(), "dictstackoverflow");
    assert_eq!(PsError::DictStackOverflow.to_string(), "dictstackoverflow");
    assert_eq!(it.operand_stack().len(), 1);
    assert_eq!(it.dict_stack_len(), 500);
}

#[test]
fn the_error_round_trips_through_errordict_and_stopped() {
    assert_eq!(
        printed(
            "497 { 1 dict begin } repeat \
             { 1 dict { errordict /dictstackoverflow get exec } stopped \
               { $error /errorname get == } if } stopped pop"
        ),
        "/dictstackoverflow"
    );
    // The same name comes back after a `stop` re-raises it at the top.
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_steps(20_000))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("497 { 1 dict begin } repeat { 1 dict begin } stopped { stop } if"),
        Err(PsError::DictStackOverflow)
    );
}

#[test]
fn the_parameter_reports_the_bound() {
    assert_eq!(printed("currentuserparams /MaxDictStack get =="), "500");
}

#[test]
fn a_step_limit_does_not_have_to_stop_the_loop() {
    // Under a step budget the loop ends in the PostScript error, well inside
    // the budget, not in `limitexceeded`; and steps were counted.
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_steps(1_000_000))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("{ 1 dict begin } loop"),
        Err(PsError::DictStackOverflow)
    );
    assert!(it.steps_used() > 0);
    assert!(it.steps_used() < 100_000, "{}", it.steps_used());
}

#[test]
fn begin_still_checks_its_operand_first() {
    let mut it = Interp::new();
    assert_eq!(
        it.run_str("497 { 1 dict begin } repeat 1 begin"),
        Err(PsError::Typecheck)
    );
    assert_eq!(it.run_str("clear begin"), Err(PsError::StackUnderflow));
}

#[test]
fn eexec_pushes_systemdict_under_the_same_bound() {
    // Room for it: the string runs and the dictionary stack is as it was.
    assert_eq!(
        printed("496 { 1 dict begin } repeat (0000) eexec countdictstack =="),
        "499"
    );
    // No room: refused with the string still on the stack.
    assert_eq!(
        printed(
            "497 { 1 dict begin } repeat \
             (0000) { eexec } stopped { $error /errorname get == } if \
             countdictstack == count =="
        ),
        "/dictstackoverflow\n500\n1"
    );
}

/// Run `src` under `.kernelmode` `mode` with a step limit.
fn in_kernel_mode(mode: &str, src: &str) -> (Result<(), PsError>, Interp) {
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_steps(5_000_000))
        .expect("no memory limit");
    let r = it.run_str(&format!("/{mode} .kernelmode {src}"));
    assert!(it.steps_used() > 0, "{mode}");
    (r, it)
}

/// Codex round 1 on PR #1794: a compiled kernel has no dictionary stack of
/// its own, so a `begin` in its procedure used to succeed under `/auto` and
/// `/strict` where the interpreter raised `dictstackoverflow`. The
/// interpreter's own run holds the host's dictionaries, one more for each
/// pixel's fallback call, and the procedure's. A kernel whose `begin`s could
/// pass 500 is left to the interpreter: `/auto` gives the interpreter's
/// error, `/strict` (which refuses what does not compile) its own.
#[test]
fn a_kernel_begin_past_the_bound_is_the_interpreters_error_in_every_mode() {
    // 3 + 496 host dictionaries, 1 per pixel, 1 in the procedure: 501.
    let src = "496 { 1 dict begin } repeat 1 1 [1 0 0 -1 0 1] \
               { 0 dict begin pop pop 0 end } 1 kernelimage";
    for mode in ["interpret", "auto"] {
        let (r, _) = in_kernel_mode(mode, src);
        assert_eq!(r, Err(PsError::DictStackOverflow), "{mode}");
    }
    let (r, _) = in_kernel_mode("strict", src);
    match r {
        Err(PsError::Undefined(m)) => assert!(m.contains("not compiled"), "{m}"),
        other => panic!("strict: {other:?}"),
    }
    // Nested `begin`s in the procedure count too: 3 + 494 host, 1 per pixel
    // and 2 in the procedure is 500 and fits,
    // one more does not.
    let nested = |host: u32, begins: &str, ends: &str| {
        format!(
            "{host} {{ 1 dict begin }} repeat 1 1 [1 0 0 -1 0 1] \
             {{ {begins} pop pop 0 {ends} }} 1 kernelimage"
        )
    };
    let two = ("0 dict begin 0 dict begin", "end end");
    let three = ("0 dict begin 0 dict begin 0 dict begin", "end end end");
    for mode in ["interpret", "auto", "strict"] {
        let (r, it) = in_kernel_mode(mode, &nested(494, two.0, two.1));
        assert_eq!(r, Ok(()), "{mode} at the bound");
        assert_eq!(it.dict_stack_len(), 497, "{mode}");
    }
    for mode in ["interpret", "auto"] {
        let (r, _) = in_kernel_mode(mode, &nested(494, three.0, three.1));
        assert_eq!(r, Err(PsError::DictStackOverflow), "{mode} past the bound");
    }
}
