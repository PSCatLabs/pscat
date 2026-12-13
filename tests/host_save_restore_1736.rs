//! A run that finished is not reported as stopped, and the host's own save
//! and restore are exempt from the limits and from name lookup (#1736,
//! for psanim#276).
//!
//! The memory tests use the interpreter's own cap
//! (`Limits::max_interp_memory`), which counts this thread alone, so they
//! can share the binary with the others; the allocator has to be installed
//! for it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pscat::host::Value;
use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

/// `nap`: sleep 20 ms, past any time cap the tests set.
fn with_nap(interp: &mut Interp) {
    interp
        .register_operator("nap", |_| {
            std::thread::sleep(Duration::from_millis(20));
            Ok(())
        })
        .unwrap();
}

/// `raise`: raise the interpreter's interrupt flag, returned.
fn with_raise(interp: &mut Interp) -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    interp.set_interrupt(Some(stop.clone()));
    let s = stop.clone();
    interp
        .register_operator("raise", move |_| {
            s.store(true, Ordering::Relaxed);
            Ok(())
        })
        .unwrap();
    stop
}

fn time_cap(ms: u64) -> Limits {
    Limits::none().with_max_time(Duration::from_millis(ms))
}

// --- (1) a finished run is not stopped --------------------------------------

#[test]
fn a_run_that_finished_past_its_time_cap_succeeds() {
    let mut interp = Interp::new();
    with_nap(&mut interp);
    interp.set_limits(time_cap(5)).unwrap();
    // The time is read after the run: it has done all its work.
    interp.run_str("1 nap 2 add").unwrap();
    assert_eq!(interp.pop_int().unwrap(), 3);
    // Work left after the cap passed is still stopped, and not completed.
    let err = interp.run_str("nap { 1 pop } loop").unwrap_err();
    assert_eq!(err, PsError::TimeExceeded);
    assert!(!interp.error_details(&err).completed);
}

#[test]
fn a_run_whose_last_object_ended_a_slice_finishes_past_its_time_cap() {
    // The slice runs exactly the program's objects and returns "more" (the
    // scanner has not looked for the end yet); the next slice's look finds
    // the cap passed and nothing left, and lets the program end.
    let mut interp = Interp::new();
    with_nap(&mut interp);
    interp.set_limits(time_cap(5)).unwrap();
    interp.begin_source(b"1 nap 2 add \n% the end\n");
    assert_eq!(interp.step_n(4), Ok(true));
    assert_eq!(interp.step_n(100), Ok(false));
    assert_eq!(interp.pop_int().unwrap(), 3);
    // With an object left, the look at the end of the slice stops it.
    interp.begin_source(b"1 nap 2 add pop");
    assert_eq!(interp.step_n(4), Err(PsError::TimeExceeded));
}

#[test]
fn a_flag_raised_by_the_last_object_does_not_stop_a_finished_run() {
    let mut interp = Interp::new();
    let stop = with_raise(&mut interp);
    interp.run_str("1 2 add raise").unwrap();
    assert_eq!(interp.pop_int().unwrap(), 3);
    // The host's flag stays raised: the next run stops before it starts.
    assert!(stop.load(Ordering::Relaxed));
    assert_eq!(interp.run_str("4 5 add").unwrap_err(), PsError::Interrupted);
    assert_eq!(interp.operand_count(), 0, "nothing ran");
    // A run with work left after the flag is raised is stopped.
    stop.store(false, Ordering::Relaxed);
    let err = interp.run_str("raise { 1 pop } loop").unwrap_err();
    assert_eq!(err, PsError::Interrupted);
    assert!(!interp.error_details(&err).completed);
}

#[test]
fn a_flag_raised_by_an_object_that_ends_a_full_slice_does_not_stop_the_run() {
    // `run_str` without limits runs 4096 objects a slice: `raise` is the
    // 4096th, so the slice ends on it with the end not yet found.
    let mut interp = Interp::new();
    let stop = with_raise(&mut interp);
    let src = format!("{}1 raise\n", "1 pop ".repeat(2047));
    interp.run_str(&src).unwrap();
    assert_eq!(interp.pop_int().unwrap(), 1);
    stop.store(false, Ordering::Relaxed);
    // One more object after it is work left.
    let src = format!("{}1 raise pop\n", "1 pop ".repeat(2047));
    assert_eq!(interp.run_str(&src).unwrap_err(), PsError::Interrupted);
}

#[test]
fn a_finished_run_over_its_step_cap_still_fails_and_says_it_completed() {
    // The step count is exact (#1213): over the cap is reported, finished
    // or not, and a finish is marked.
    let mut interp = Interp::new();
    interp
        .set_limits(Limits::none().with_max_steps(10))
        .unwrap();
    let err = interp
        .run_str("1 pop 1 pop 1 pop 1 pop 1 pop 1")
        .unwrap_err();
    assert_eq!(err, PsError::StepsExceeded);
    let d = interp.error_details(&err);
    assert!(d.completed, "eleven objects, all ran: {d:?}");
    assert_eq!(interp.pop_int().unwrap(), 1, "the last object ran");
    // Finishing inside the slice, loop iterations included.
    let err = interp.run_str("100 { } repeat").unwrap_err();
    assert_eq!(err, PsError::StepsExceeded);
    assert!(interp.error_details(&err).completed);
    // Stopped part way: not completed.
    let err = interp.run_str("{ 1 pop } loop").unwrap_err();
    assert_eq!(err, PsError::StepsExceeded);
    assert!(!interp.error_details(&err).completed);
    // Another kind of error is never completed, and the mark does not
    // outlive the run that set it.
    interp.set_limits(Limits::none()).unwrap();
    let err = interp.run_str("1 0 div").unwrap_err();
    assert!(!interp.error_details(&err).completed);
}

#[test]
fn the_engine_plumbing_under_a_tiny_step_cap_says_it_completed() {
    // psanim#276: `cleardictstack restore save` under a frame's step cap.
    // All three ran, so the new save is on the stack and the old one is
    // spent; the error says so.
    let mut interp = Interp::new();
    interp.run_str("save").unwrap();
    interp.set_limits(Limits::none().with_max_steps(2)).unwrap();
    let err = interp.run_str("cleardictstack restore save").unwrap_err();
    assert_eq!(err, PsError::StepsExceeded);
    assert!(interp.error_details(&err).completed);
    assert_eq!(interp.operand_count(), 1);
    let save = interp.pop_value().unwrap();
    assert!(matches!(&save, Value::Other(o) if o.type_name() == "savetype"));
    interp.host_restore(&save).unwrap();
}

// --- (2) the host's save and restore -------------------------------------------

/// The integer `name` is defined as.
fn int(interp: &Interp, name: &str) -> i64 {
    match interp.lookup(name) {
        Some(Value::Int(n)) => n,
        other => panic!("{name} is {other:?}"),
    }
}

/// The value of `n` in the interpreter.
fn n(interp: &mut Interp) -> i64 {
    int(interp, "n")
}

#[test]
fn host_save_and_restore_run_after_a_spent_step_budget() {
    let mut interp = Interp::new();
    interp.run_str("/n 1 def").unwrap();
    let setup = interp.host_save().unwrap();
    interp
        .set_limits(Limits::none().with_max_steps(1000))
        .unwrap();
    let err = interp.run_str("/n 2 def { 1 pop } loop").unwrap_err();
    assert_eq!(err, PsError::StepsExceeded);
    let used = interp.steps_used();
    assert!(used > 1000, "{used}");
    interp.clear_dict_stack();
    interp.host_restore(&setup).unwrap();
    let again = interp.host_save().unwrap();
    assert_eq!(n(&mut interp), 1);
    assert_eq!(interp.steps_used(), used, "charged nothing");
    interp.host_restore(&again).unwrap();
}

#[test]
fn host_save_and_restore_run_after_the_time_cap_and_under_a_raised_flag() {
    let mut interp = Interp::new();
    with_nap(&mut interp);
    let stop = with_raise(&mut interp);
    stop.store(false, Ordering::Relaxed);
    interp.run_str("/n 1 def").unwrap();
    let setup = interp.host_save().unwrap();
    // 15 ms: under `nap`'s 20 ms sleep, so the cap still expires inside the
    // loop, but far enough above the setup's cost that a loaded runner does
    // not stop the run before the second gsave (the 5 ms cap flaked on macOS).
    interp.set_limits(time_cap(15)).unwrap();
    // The clock has run out; the run is stopped with a graphics state and
    // a clip of its own in force.
    let err = interp
        .run_str("/n 2 def gsave 10 10 20 20 rectclip gsave nap { 1 pop } loop")
        .unwrap_err();
    assert_eq!(err, PsError::TimeExceeded);
    assert_eq!(interp.gsave_depth(), 2);
    assert!(interp.clip_coverage().is_some());
    stop.store(true, Ordering::Relaxed);
    interp.clear_dict_stack();
    interp.host_restore(&setup).unwrap();
    let again = interp.host_save().unwrap();
    assert_eq!(n(&mut interp), 1);
    assert_eq!(interp.gsave_depth(), 0, "the save's graphics state is back");
    assert!(interp.clip_coverage().is_none(), "and its clip");
    interp.host_restore(&again).unwrap();
    assert!(stop.load(Ordering::Relaxed), "the flag is the host's");
}

#[test]
fn a_program_that_redefines_save_restore_and_cleardictstack_is_not_consulted() {
    let mut interp = Interp::new();
    interp
        .run_str(
            "/n 1 def /hits 0 def
             /save { /hits hits 1 add def } def
             /restore { /hits hits 1 add def } def
             /cleardictstack { /hits hits 1 add def } def",
        )
        .unwrap();
    let setup = interp.host_save().unwrap();
    interp.run_str("/n 2 def 10 dict begin /n 3 def").unwrap();
    interp.clear_dict_stack();
    interp.host_restore(&setup).unwrap();
    let again = interp.host_save().unwrap();
    assert_eq!(
        n(&mut interp),
        1,
        "userdict's n, with the dictionary closed"
    );
    assert_eq!(int(&interp, "hits"), 0, "never called");
    interp.host_restore(&again).unwrap();
    // The program's own names still run as the program defined them.
    interp.run_str("save").unwrap();
    assert_eq!(int(&interp, "hits"), 1);
}

#[test]
fn a_spent_or_wrong_save_is_a_clean_error() {
    let mut interp = Interp::new();
    let outer = interp.host_save().unwrap();
    let inner = interp.host_save().unwrap();
    interp.host_restore(&outer).unwrap();
    // Spent by its own restore, or discarded by an older one's.
    assert_eq!(interp.host_restore(&outer), Err(PsError::InvalidRestore));
    assert_eq!(interp.host_restore(&inner), Err(PsError::InvalidRestore));
    assert_eq!(interp.host_restore(&Value::Int(3)), Err(PsError::Typecheck));
    let mut other = Interp::new();
    let foreign = other.host_save().unwrap();
    assert_eq!(interp.host_restore(&foreign), Err(PsError::InvalidAccess));
    // A program's restore of the host's save spends it too.
    let save = interp.host_save().unwrap();
    interp.push_value(&save).unwrap();
    interp.run_str("restore").unwrap();
    assert_eq!(interp.host_restore(&save), Err(PsError::InvalidRestore));
    // The interpreter is fine afterwards.
    interp.run_str("1 2 add").unwrap();
    assert_eq!(interp.pop_int().unwrap(), 3);
}

#[test]
fn host_save_and_restore_do_not_restart_the_memory_count() {
    // `set_limits` would start the interpreter's own count again; the host's
    // save and restore leave it, so what the program holds still counts.
    const CAP: usize = 8 << 20;
    let mut interp = Interp::new();
    interp
        .set_limits(Limits::none().with_max_interp_memory(CAP))
        .unwrap();
    interp.run_str("/big 6000000 string def").unwrap();
    let used = interp.interp_memory_used().unwrap();
    assert!(used >= 6_000_000, "{used}");
    for _ in 0..3 {
        let save = interp.host_save().unwrap();
        interp.host_restore(&save).unwrap();
    }
    let after = interp.interp_memory_used().unwrap();
    assert!(after >= 6_000_000, "the count kept the string: {after}");
    let err = interp.run_str("/more 3000000 string def").unwrap_err();
    assert_eq!(err, PsError::MemoryExceeded);
    // What a restore frees is counted as freed.
    let save = interp.host_save().unwrap();
    interp.run_str("/spare 1000000 string def").unwrap();
    let with_spare = interp.interp_memory_used().unwrap();
    interp.host_restore(&save).unwrap();
    let freed = interp.interp_memory_used().unwrap();
    assert!(freed + 900_000 < with_spare, "{with_spare} then {freed}");
}

#[test]
fn host_save_and_restore_work_from_a_host_operator() {
    // Called from inside a run, at the point the program has reached.
    let mut interp = Interp::new();
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let s = slot.clone();
    interp
        .register_operator("hostsave", move |i| {
            *s.borrow_mut() = Some(i.host_save()?);
            Ok(())
        })
        .unwrap();
    let s = slot.clone();
    interp
        .register_operator("hostrestore", move |i| {
            let save = s.borrow_mut().take().expect("saved first");
            i.host_restore(&save)
        })
        .unwrap();
    interp
        .run_str("/n 1 def hostsave /n 2 def hostrestore n")
        .unwrap();
    assert_eq!(interp.pop_int().unwrap(), 1);
}

#[test]
fn the_checkpoint_idiom_from_the_host_ignores_a_redefined_grestoreall() {
    // `cleardictstack grestoreall save`, as host calls.
    let mut interp = Interp::new();
    interp
        .run_str("/grestoreall { /hits 1 def } def gsave gsave 3 setlinewidth")
        .unwrap();
    interp.set_limits(Limits::none().with_max_steps(1)).unwrap();
    assert_eq!(interp.gsave_depth(), 2);
    interp.clear_dict_stack();
    interp.grestore_all();
    let save = interp.host_save().unwrap();
    assert_eq!(interp.gsave_depth(), 0);
    assert!(interp.lookup("hits").is_none(), "never called");
    interp.host_restore(&save).unwrap();
}

#[test]
fn a_host_call_after_a_finished_over_cap_run_is_not_marked_completed() {
    let mut interp = Interp::new();
    interp
        .set_limits(Limits::none().with_max_steps(10))
        .unwrap();
    let err = interp
        .run_str("1 pop 1 pop 1 pop 1 pop 1 pop 1")
        .unwrap_err();
    assert!(interp.error_details(&err).completed);
    let save = interp.host_save().unwrap();
    interp.host_restore(&save).unwrap();
    let err = interp.host_restore(&save).unwrap_err();
    assert_eq!(err, PsError::InvalidRestore);
    assert!(!interp.error_details(&err).completed);
    // A limit error handed back later is not the finished run's either.
    assert!(!interp.error_details(&PsError::StepsExceeded).completed);
}
