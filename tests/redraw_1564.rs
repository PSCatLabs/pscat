//! The `/redraw` convention (#1564), through the public host API: inputs
//! set by name, one job per call on a fresh page, what a call leaves behind
//! (nothing), and what an error, a limit, an interrupt or a panic leaves.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pscat::host::Value;
use pscat::{Interp, Limits, PsError};

/// A 40x20 page and a bar whose length is the `value` input, so the frames
/// of different inputs differ and the same input draws the same pixels.
const BAR: &str = "/value 0 def
    /redraw { 0.2 0.5 0.8 setrgbcolor 0 0 value 40 mul 20 rectfill } def";

fn bar() -> Interp {
    let mut interp = Interp::with_page(40, 20).expect("valid page size");
    interp.run_str(BAR).expect("setup");
    interp
}

fn frame(interp: &mut Interp, value: f64) -> Vec<u8> {
    interp
        .redraw(&[("value", Value::Real(value))])
        .unwrap_or_else(|e| panic!("redraw({value}): {e:?}"))
        .rgba8()
}

/// The VM save level, as `vmstatus` reports it.
fn save_level(interp: &mut Interp) -> i64 {
    interp.run_str("vmstatus pop pop").expect("vmstatus");
    interp.pop_int().expect("level")
}

/// What a call must leave as it found it.
#[derive(Debug, PartialEq)]
struct Shape {
    gsave_depth: usize,
    dicts: usize,
    save_level: i64,
    operands: usize,
}

fn shape(interp: &mut Interp) -> Shape {
    Shape {
        gsave_depth: interp.gsave_depth(),
        dicts: interp.dict_stack_len(),
        save_level: save_level(interp),
        operands: interp.operand_count(),
    }
}

#[test]
fn three_inputs_make_three_frames_and_a_repeat_is_pixel_identical() {
    let mut interp = bar();
    let (a, b, c) = (
        frame(&mut interp, 0.25),
        frame(&mut interp, 0.5),
        frame(&mut interp, 1.0),
    );
    // The fourth call repeats the first, after two others: a call that left
    // anything behind would show here, which two calls in a row would not.
    let a_again = frame(&mut interp, 0.25);
    assert_ne!(a, b);
    assert_ne!(b, c);
    assert_ne!(a, c);
    assert_eq!(a, a_again);
    // And it is what a fresh interpreter draws for that input.
    assert_eq!(a, frame(&mut bar(), 0.25));
    // The picture is the input: 10, 20 and 40 of 40 columns, 20 rows.
    let blue = |f: &[u8]| f.chunks(4).filter(|p| p[0] == 51).count();
    assert_eq!((blue(&a), blue(&b), blue(&c)), (200, 400, 800));
}

#[test]
fn inputs_override_the_programs_defaults_and_stay_defined() {
    let mut interp = bar();
    let before = frame(&mut interp, 0.0);
    assert!(
        before.chunks(4).all(|p| p[0] == 255),
        "default 0: a blank page"
    );
    interp
        .redraw(&[("value", Value::Int(1))])
        .expect("redraw with an integer");
    assert_eq!(interp.lookup("value").and_then(|v| v.as_i64()), Some(1));
    // The host's `redraw_named` needs no inputs to draw again.
    interp.redraw_named("redraw", &[]).expect("same input");
    assert_eq!(
        interp
            .canvas_premultiplied_rgba8()
            .chunks(4)
            .filter(|p| p[0] == 51)
            .count(),
        800
    );
}

/// What the program did to VM, the graphics state and the stacks is undone.
#[test]
fn a_call_leaves_no_trace_of_what_the_program_did() {
    let mut interp = Interp::with_page(40, 20).expect("valid page size");
    interp
        .run_str(
            "/value 0 def  /count 0 def  /table [ 0 0 ] def  /buf (aaaa) def
             /redraw {
               /count count 1 add def  table 0 count put  /scratch 1 def
               buf 0 66 put
               gsave gsave 7 setlinewidth  5 dict begin  1 2 3
               /Helvetica findfont 12 scalefont setfont
               0.2 0.5 0.8 setrgbcolor 0 0 value 40 mul 20 rectfill
             } def",
        )
        .expect("setup");
    let at_rest = shape(&mut interp);
    let first = frame(&mut interp, 0.5);
    for _ in 0..3 {
        assert_eq!(frame(&mut interp, 0.5), first);
    }
    assert_eq!(shape(&mut interp), at_rest);
    interp.run_str("count table 0 get").expect("read back");
    assert_eq!(
        interp.pop_int(),
        Ok(0),
        "the array's contents were rolled back"
    );
    assert_eq!(interp.pop_int(), Ok(0), "so was the counter");
    assert!(interp.lookup("scratch").is_none(), "and a name it defined");
    // The one thing a restore does not undo in VM: string contents.
    assert_eq!(
        interp
            .lookup("buf")
            .and_then(|v| v.as_text().map(str::to_owned)),
        Some("Baaa".to_string()),
        "a string's bytes persist (HANDOFF: strings are not journaled)"
    );
    // The graphics state of the next job is the fresh one: line width 1.
    interp
        .run_str("/redraw { currentlinewidth /width exch def 1 setlinewidth } def")
        .expect("redefine");
    interp.redraw(&[]).expect("redraw");
    assert!(
        interp.lookup("width").is_none(),
        "rolled back with the rest"
    );
}

#[test]
fn a_job_starts_from_a_fresh_page_and_graphics_state() {
    let mut interp = Interp::with_page(20, 20).expect("valid page size");
    interp.capture_stdout();
    interp
        .run_str(
            "/redraw { currentlinewidth = currentrgbcolor pop pop = matrix currentmatrix 0 get =
                      3 setlinewidth 1 0 0 setrgbcolor 2 2 scale 0 0 20 20 rectfill } def",
        )
        .expect("setup");
    // The job before this one left the page red, and setup left it scaled.
    interp
        .run_str("0 0 1 setrgbcolor 3 setlinewidth 5 5 scale")
        .expect("dirty");
    interp.redraw(&[]).expect("first");
    interp.redraw(&[]).expect("second");
    let out = String::from_utf8(interp.captured_stdout().to_vec()).expect("text");
    assert_eq!(out, "1.0\n0.0\n1.0\n1.0\n0.0\n1.0\n");
}

#[test]
fn random_numbers_carry_on_between_calls_so_a_program_seeds_itself() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let make = |seen: &Rc<RefCell<Vec<i64>>>| {
        let mut interp = Interp::with_page(4, 4).expect("valid page size");
        let log = seen.clone();
        interp
            .register_operator("note", move |i| {
                log.borrow_mut().push(i.pop_int()?);
                Ok(())
            })
            .expect("register");
        interp
    };
    let mut interp = make(&seen);
    interp
        .run_str("7 srand /redraw { rand note } def")
        .expect("setup");
    interp.redraw(&[]).expect("one");
    interp.redraw(&[]).expect("two");
    let by_calls = seen.borrow().clone();
    assert_ne!(by_calls[0], by_calls[1], "the generator advances");
    seen.borrow_mut().clear();
    let mut plain = make(&seen);
    plain.run_str("7 srand rand note rand note").expect("plain");
    assert_eq!(*seen.borrow(), by_calls);
}

#[test]
fn a_refused_input_defines_nothing() {
    let mut other = Interp::new();
    other.run_str("/foreign { 1 } def").expect("setup");
    let foreign = other.lookup("foreign").expect("a procedure");
    assert!(matches!(foreign, Value::Other(_)));

    let mut interp = bar();
    let err = interp
        .redraw(&[("first", Value::Int(1)), ("second", foreign.clone())])
        .unwrap_err();
    assert_eq!(err, PsError::InvalidAccess);
    assert!(
        interp.lookup("first").is_none(),
        "the earlier input is not set"
    );
    assert_eq!(
        interp.redraw_init(&[("first", Value::Int(1)), ("second", foreign)]),
        Err(PsError::InvalidAccess)
    );
    assert!(interp.lookup("first").is_none());
}

#[test]
fn a_missing_or_wrong_procedure_is_refused_before_the_page_is_touched() {
    let mut interp = Interp::with_page(10, 10).expect("valid page size");
    interp
        .run_str("0 0 1 setrgbcolor 0 0 10 10 rectfill /notproc 5 def")
        .expect("paint");
    let painted = interp.canvas_premultiplied_rgba8().to_vec();
    assert_eq!(
        interp.redraw(&[]).unwrap_err(),
        PsError::Undefined("redraw".into())
    );
    assert_eq!(interp.redraw_named("notproc", &[]), Err(PsError::Typecheck));
    // A literal array is not a procedure either.
    interp.run_str("/lit [ 1 2 ] def").expect("lit");
    assert_eq!(interp.redraw_named("lit", &[]), Err(PsError::Typecheck));
    assert_eq!(interp.canvas_premultiplied_rgba8(), painted);
}

#[test]
fn an_error_is_reported_as_the_programs_and_the_state_is_cleaned_up() {
    let mut interp = Interp::with_page(40, 20).expect("valid page size");
    interp
        .run_str(
            "/fail false def /value 0 def
             /redraw {
               gsave 5 dict begin /scratch 1 def
               0.2 0.5 0.8 setrgbcolor 0 0 value 40 mul 20 rectfill
               fail { 1 2 3 nosuchoperator } if
               end grestore
             } def",
        )
        .expect("setup");
    let at_rest = shape(&mut interp);
    let good = frame(&mut interp, 0.5);

    let err = interp
        .redraw(&[("fail", Value::Bool(true)), ("value", Value::Real(0.5))])
        .unwrap_err();
    assert_eq!(err, PsError::Undefined("nosuchoperator".into()));
    let details = interp.error_details(&err);
    assert_eq!(details.name, "undefined");
    assert_eq!(details.command.as_deref(), Some("nosuchoperator"));
    assert!(
        details
            .backtrace
            .iter()
            .any(|f| f.procedure.as_deref() == Some("redraw")),
        "the backtrace names the procedure: {:?}",
        details.backtrace
    );
    // The partial picture stays on the canvas; the operands stay for the host.
    assert_eq!(interp.operand_count(), at_rest.operands + 3);
    let partial = interp.canvas_premultiplied_rgba8().to_vec();
    assert!(partial.chunks(4).any(|p| p[0] == 51));
    interp.clear_operands();
    // Everything else is as after a success, and the next call is fine.
    assert_eq!(shape(&mut interp), at_rest);
    assert!(interp.lookup("scratch").is_none());
    for _ in 0..3 {
        let _ = interp.redraw(&[("fail", Value::Bool(true))]);
        interp.clear_operands();
    }
    assert_eq!(shape(&mut interp), at_rest);
    assert_eq!(
        interp
            .redraw(&[("fail", Value::Bool(false)), ("value", Value::Real(0.5))])
            .expect("recovered")
            .rgba8(),
        good
    );
    assert_eq!(shape(&mut interp), at_rest);
}

/// An uncaught error does not unwind the dictionary stack, so a program
/// whose setup left `redraw` in an open dictionary must still find it.
#[test]
fn a_failing_call_does_not_lose_a_procedure_defined_in_an_open_dictionary() {
    let mut interp = Interp::with_page(10, 10).expect("valid page size");
    interp
        .run_str(
            "10 dict begin /fail true def /redraw { fail { nosuchop } if 0 0 5 5 rectfill } def",
        )
        .expect("setup leaves its dictionary open");
    let dicts = interp.dict_stack_len();
    assert!(interp.redraw(&[]).is_err());
    interp.clear_operands();
    assert_eq!(interp.dict_stack_len(), dicts);
    interp
        .redraw(&[("fail", Value::Bool(false))])
        .expect("the procedure is still there");
    assert_eq!(interp.dict_stack_len(), dicts);
}

#[test]
fn a_limit_stops_a_call_and_the_next_call_gets_a_fresh_budget() {
    let mut interp = Interp::with_page(40, 20).expect("valid page size");
    interp
        .run_str(
            "/spin false def /value 0 def
             /redraw {
               gsave /scratch 1 def
               spin { 1 1 100000000 { pop } for } if
               0.2 0.5 0.8 setrgbcolor 0 0 value 40 mul 20 rectfill grestore
             } def",
        )
        .expect("setup");
    let at_rest = shape(&mut interp);
    interp
        .set_limits(Limits::none().with_max_steps(10_000))
        .expect("limits");
    let err = interp.redraw(&[("spin", Value::Bool(true))]).unwrap_err();
    assert_eq!(err, PsError::StepsExceeded);
    assert!(interp.steps_used() > 0, "the call was charged");
    interp.clear_operands();
    assert_eq!(shape(&mut interp), at_rest);
    assert!(interp.lookup("scratch").is_none());
    // The budget is one call's: a cheap call after the stopped one runs.
    let page = interp
        .redraw(&[("spin", Value::Bool(false)), ("value", Value::Real(1.0))])
        .expect("within budget");
    assert!(page.rgba8().chunks(4).any(|p| p[0] == 51));
    assert!(interp.steps_used() > 0 && interp.steps_used() < 10_000);
}

#[test]
fn an_interrupt_stops_a_call_and_it_can_be_lowered_and_called_again() {
    let mut interp = bar();
    let at_rest = shape(&mut interp);
    let flag = Arc::new(AtomicBool::new(true));
    interp.set_interrupt(Some(flag.clone()));
    assert_eq!(interp.redraw(&[]).unwrap_err(), PsError::Interrupted);
    // Lowered first: `shape` runs a program of its own.
    flag.store(false, Ordering::Relaxed);
    assert_eq!(shape(&mut interp), at_rest);
    interp
        .redraw(&[("value", Value::Real(0.5))])
        .expect("lowered");
    assert_eq!(shape(&mut interp), at_rest);
}

#[test]
fn a_job_that_restores_an_older_save_is_an_error_not_a_panic() {
    let mut interp = Interp::with_page(10, 10).expect("valid page size");
    interp
        .run_str("/outer save def /redraw { outer restore } def")
        .expect("setup");
    // The job's own save is discarded by the older restore, so the restore
    // that ends the job is `invalidrestore`.
    assert_eq!(interp.redraw(&[]).unwrap_err(), PsError::InvalidRestore);
    interp.clear_operands();
    interp
        .run_str("1 1 add pop")
        .expect("the interpreter still runs");
}

#[test]
fn init_runs_when_the_host_calls_it_and_what_it_defines_stays() {
    let mut interp = Interp::with_page(20, 10).expect("valid page size");
    assert_eq!(interp.redraw_init(&[]), Ok(false), "no /init: not an error");
    interp
        .run_str(
            "/n 0 def /init { /n n 1 add def /table [ 10 20 ] def 1 2 3 } def
             /redraw { 0 0 table 0 get 20 div 20 mul 10 rectfill } def",
        )
        .expect("setup");
    let at_rest = shape(&mut interp);
    assert_eq!(interp.redraw_init(&[("k", Value::Int(7))]), Ok(true));
    assert_eq!(interp.lookup("n").and_then(|v| v.as_i64()), Some(1));
    assert_eq!(interp.lookup("k").and_then(|v| v.as_i64()), Some(7));
    // Not a job: no restore, so `redraw` (a job) cannot undo it either.
    let page = interp.redraw(&[]).expect("redraw after init");
    assert_eq!(interp.lookup("n").and_then(|v| v.as_i64()), Some(1));
    assert!(page.rgba8().chunks(4).any(|p| p[0] == 0));
    assert_eq!(
        shape(&mut interp),
        at_rest,
        "init's leftover operands were cut"
    );

    interp.run_str("/init 5 def").expect("not a procedure");
    assert_eq!(interp.redraw_init(&[]), Err(PsError::Typecheck));
    interp
        .run_str("/init { nosuchop } def")
        .expect("failing init");
    assert_eq!(
        interp.redraw_init(&[]),
        Err(PsError::Undefined("nosuchop".into()))
    );
}

/// A program that calls `showpage` is outside the convention; this pins what
/// the docs say happens: the call works, the picture is still the canvas,
/// and the page it emitted is kept by the interpreter.
#[test]
fn showpage_in_a_job_keeps_the_picture_and_adds_a_page() {
    let mut interp = Interp::with_page(10, 10).expect("valid page size");
    interp
        .run_str("/redraw { 0 0 5 5 rectfill showpage } def")
        .expect("setup");
    let one = interp.redraw(&[]).expect("redraw");
    assert!(
        one.rgba8().chunks(4).any(|p| p[0] == 0),
        "the picture is returned"
    );
    let after_one = interp.page_count();
    interp.redraw(&[]).expect("again");
    assert!(
        interp.page_count() > after_one,
        "a page per call, as documented"
    );
}

#[test]
fn the_page_has_the_interpreters_scale() {
    let mut interp = Interp::with_page_scaled(10, 5, 2.0).expect("valid page size");
    interp
        .run_str("/redraw { 0 0 10 5 rectfill } def")
        .expect("setup");
    let page = interp.redraw(&[]).expect("redraw");
    assert_eq!((page.width(), page.height()), (20, 10));
    assert_eq!(page.rgba8(), interp.pages()[0].rgba8());
}

#[test]
fn a_panic_in_the_program_comes_back_as_an_error_and_poisons_that_interpreter() {
    std::thread::spawn(|| {
        let mut interp = bar();
        interp
            .register_operator("explode", |_| panic!("host bug 1564"))
            .expect("register");
        interp.run_str("/redraw { explode } def").expect("setup");
        let err = interp.redraw(&[]).unwrap_err();
        assert_eq!(err, PsError::Panicked("host bug 1564".into()));
        assert_eq!(interp.poisoned(), Some("host bug 1564"));
        assert_eq!(interp.redraw(&[]).unwrap_err(), err);
        assert_eq!(interp.redraw_init(&[]).unwrap_err(), err);
        drop(interp);
        assert_eq!(frame(&mut bar(), 1.0).len(), 40 * 20 * 4);
    })
    .join()
    .expect("test thread");
}

#[test]
fn init_closes_a_dictionary_it_leaves_open_and_a_failing_one_leaves_the_stacks_sane() {
    let mut interp = Interp::with_page(10, 10).expect("valid page size");
    interp
        .run_str("/init { 5 dict begin /kept 1 def 7 8 } def")
        .expect("setup");
    let at_rest = shape(&mut interp);
    assert_eq!(interp.redraw_init(&[]), Ok(true));
    assert_eq!(shape(&mut interp), at_rest);
    interp
        .run_str("/init { 5 dict begin 7 8 nosuchop } def")
        .expect("failing init");
    assert!(interp.redraw_init(&[]).is_err());
    assert_eq!(interp.dict_stack_len(), at_rest.dicts);
}

#[test]
fn the_allocation_mode_a_job_sets_is_undone_and_quit_ends_only_that_call() {
    let mut interp = Interp::with_page(10, 10).expect("valid page size");
    interp.capture_stdout();
    interp
        .run_str("/redraw { currentglobal = true setglobal } def")
        .expect("setup");
    interp.redraw(&[]).expect("one");
    interp.redraw(&[]).expect("two");
    assert_eq!(interp.captured_stdout(), b"false\nfalse\n");

    let mut interp = Interp::with_page(10, 10).expect("valid page size");
    interp.capture_stdout();
    interp
        .run_str("/redraw { (hi) = quit (after) = } def")
        .expect("setup");
    interp.redraw(&[]).expect("quit is not an error");
    interp.redraw(&[]).expect("and the next call runs");
    assert_eq!(interp.captured_stdout(), b"hi\nhi\n");
}

#[test]
fn a_library_loaded_inside_redraw_is_rolled_back_and_loaded_again_each_call() {
    let mut interp = Interp::with_page(10, 10).expect("valid page size");
    interp.capture_stdout();
    interp
        .add_virtual_file("lib1.ps", b"(loading) = /loaded 1 def")
        .expect("virtual file");
    interp
        .run_str("/redraw { (lib1.ps) run } def")
        .expect("setup");
    interp.redraw(&[]).expect("one");
    assert!(interp.lookup("loaded").is_none());
    interp.redraw(&[]).expect("two");
    assert_eq!(interp.captured_stdout(), b"loading\nloading\n");
}

#[test]
fn a_job_that_ends_the_hosts_dictionary_gets_it_back() {
    let mut interp = Interp::with_page(10, 10).expect("valid page size");
    interp
        .run_str("10 dict begin /redraw { end end } def")
        .expect("setup leaves its dictionary open");
    let dicts = interp.dict_stack_len();
    assert_eq!(interp.redraw(&[]).unwrap_err(), PsError::DictStackUnderflow);
    interp.clear_operands();
    assert_eq!(interp.dict_stack_len(), dicts);
    // `redraw` is still there to be called (and fails the same way).
    assert_eq!(interp.redraw(&[]).unwrap_err(), PsError::DictStackUnderflow);
}

#[test]
fn a_refused_call_sets_no_input() {
    let mut interp = Interp::with_page(10, 10).expect("valid page size");
    interp.run_str("/notproc 5 def").expect("setup");
    let inputs = [("a", Value::Int(1))];
    assert_eq!(
        interp.redraw_named("missing", &inputs).unwrap_err(),
        PsError::Undefined("missing".into())
    );
    assert_eq!(
        interp.redraw_named("notproc", &inputs),
        Err(PsError::Typecheck)
    );
    assert!(interp.lookup("a").is_none(), "no input is set by a refusal");
    interp
        .run_str("/init 5 def")
        .expect("init that is no procedure");
    assert_eq!(interp.redraw_init(&inputs), Err(PsError::Typecheck));
    assert!(interp.lookup("a").is_none());
    // No /init at all is not a refusal: the inputs are set.
    let mut plain = Interp::new();
    assert_eq!(plain.redraw_init(&inputs), Ok(false));
    assert!(plain.lookup("a").is_some());
}

#[test]
fn init_is_held_to_the_limits_and_the_interrupt_flag_too() {
    let mut interp = Interp::with_page(10, 10).expect("valid page size");
    interp
        .run_str("/init { gsave 1 1 100000000 { pop } for grestore } def")
        .expect("setup");
    interp
        .set_limits(Limits::none().with_max_steps(10_000))
        .expect("limits");
    assert_eq!(interp.redraw_init(&[]), Err(PsError::StepsExceeded));
    assert!(interp.steps_used() > 0);
    interp.clear_operands();
    interp.set_limits(Limits::none()).expect("limits");
    interp.run_str("/init { } def").expect("quick init");
    let flag = Arc::new(AtomicBool::new(true));
    interp.set_interrupt(Some(flag.clone()));
    assert_eq!(interp.redraw_init(&[]), Err(PsError::Interrupted));
    flag.store(false, Ordering::Relaxed);
    assert_eq!(interp.operand_count(), 0, "no stranded procedure");
    assert_eq!(interp.redraw_init(&[]), Ok(true));
}

/// The stack is compared element by element, not by its top: a job that
/// replaces a lower dictionary and puts the original top back is undone too.
#[test]
fn a_job_that_swaps_a_lower_dictionary_gets_the_original_back() {
    let mut interp = Interp::with_page(10, 10).expect("valid page size");
    interp
        .run_str(
            "/A 5 dict def A /m 1 put  /X 5 dict def X /m 2 put  /B 5 dict def
             A begin B begin  /redraw { end end X begin B begin } def",
        )
        .expect("setup");
    let dicts = interp.dict_stack_len();
    interp.redraw(&[]).expect("redraw");
    assert_eq!(interp.dict_stack_len(), dicts);
    interp.run_str("m").expect("m");
    assert_eq!(interp.pop_int(), Ok(1), "A is below B again, not X");
}

#[test]
fn a_refused_input_sets_none_of_them_even_with_a_good_procedure() {
    let mut other = Interp::new();
    other.run_str("/foreign { 1 } def").expect("setup");
    let foreign = other.lookup("foreign").expect("a procedure");
    let mut interp = bar();
    assert_eq!(
        interp
            .redraw_named("redraw", &[("good", Value::Int(1)), ("bad", foreign)])
            .unwrap_err(),
        PsError::InvalidAccess
    );
    assert!(interp.lookup("good").is_none());
}

/// A program may define any name it likes, `exec` included (#1626): the
/// host runs the procedure itself, not the text `exec`.
const OWN_EXEC: &str = "/exec {} def /value 1 def
    /init { /ready true def } def
    /redraw { 0.2 0.5 0.8 setrgbcolor 0 0 value 40 mul 20 rectfill } def";

#[test]
fn a_program_that_defines_its_own_exec_is_still_drawn_and_initialised() {
    let mut interp = Interp::with_page(40, 20).expect("valid page size");
    interp.run_str(OWN_EXEC).expect("setup");
    let plain = frame(&mut bar(), 1.0);
    assert_eq!(interp.redraw_init(&[]), Ok(true));
    interp
        .run_str("ready")
        .expect("/init ran its own procedure");
    assert_eq!(interp.pop_bool(), Ok(true));
    let drawn = interp
        .redraw(&[("value", Value::Real(1.0))])
        .expect("redraw");
    assert_eq!(drawn.rgba8(), plain, "the bar is drawn, not a blank page");
    interp.redraw_named("redraw", &[]).expect("redraw_named");
    assert_eq!(interp.operand_count(), 0, "the program's /exec ran nothing");
}

#[test]
fn a_program_exec_that_fails_or_prints_is_not_run_in_place_of_the_procedure() {
    let mut interp = Interp::with_page(40, 20).expect("valid page size");
    interp
        .run_str("/exec { nosuchname } def /redraw { 1 setgray 0 0 40 20 rectfill } def")
        .expect("setup");
    // Were `exec` looked up, this would fail with `undefined: nosuchname`.
    let page = interp
        .redraw(&[])
        .expect("redraw ignores the program's /exec");
    assert!(
        page.rgba8().iter().all(|&b| b == 255),
        "a white page, drawn"
    );
}

#[test]
fn a_limited_call_still_counts_its_steps_without_the_exec_word() {
    let mut interp = bar();
    interp
        .set_limits(Limits::none().with_max_steps(1_000_000))
        .expect("limits");
    interp
        .redraw(&[("value", Value::Real(0.5))])
        .expect("redraw");
    assert!(interp.steps_used() > 0, "the procedure's steps are charged");
    interp
        .run_str("1 2 add pop")
        .expect("a later run is unharmed");
}

#[test]
fn an_interrupt_before_the_first_step_leaves_no_queued_procedure_behind() {
    let mut interp = Interp::with_page(10, 10).expect("valid page size");
    interp.run_str("/redraw { 42 } def").expect("setup");
    let flag = Arc::new(AtomicBool::new(true));
    interp.set_interrupt(Some(flag.clone()));
    assert_eq!(interp.redraw(&[]).unwrap_err(), PsError::Interrupted);
    flag.store(false, Ordering::Relaxed);
    interp.run_str("1 pop").expect("a later program");
    assert_eq!(interp.operand_count(), 0, "the procedure did not run later");
}
