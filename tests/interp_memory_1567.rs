//! A memory limit per interpreter (#1567): `Limits::max_interp_memory`
//! counts what one interpreter allocates while it runs, so a host with many
//! interpreters in one process can stop a heavy one and leave the others
//! alone. `Limits::max_memory`, the process-wide count, is the backstop.
//!
//! The process-wide count is in here too (the contrast cases), so every test
//! takes the file's lock first, as `realsio_memory.rs` does.

use pscat::{Interp, Limits, PsError};

mod common;

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const MIB: usize = 1 << 20;

static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner())
}

/// An interpreter with its own cap of `mib` MiB, stdout captured.
fn own(mib: usize) -> Interp {
    let mut it = Interp::with_page(64, 64).expect("valid page size");
    it.capture_stdout();
    it.set_limits(Limits::none().with_max_interp_memory(mib * MIB))
        .expect("the allocator is installed");
    it
}

/// The operand stack as text.
fn stack(it: &Interp) -> Vec<String> {
    it.operand_stack().iter().map(|o| o.repr()).collect()
}

/// A program that keeps `mib` MiB in 64 KiB strings under `/name`, so no
/// single allocation is big: only the look between slices can stop it.
fn keep(name: &str, mib: usize) -> String {
    format!(
        "/{name} [ 1 1 {} {{ pop 65536 string }} for ] def",
        mib * 16
    )
}

/// The acceptance case: two interpreters on one thread, one over its limit
/// and one under. Only the first stops, and both keep their state.
#[test]
fn two_interpreters_on_one_thread_have_their_own_budgets() {
    let _serial = serial();
    assert!(pscat::memtrack::installed());

    let mut small = own(8);
    small
        .run_str("/smallState1567 (kept) def 7")
        .expect("small starts");
    // The contrast: a process-wide cap of the same size, set at the same
    // time, sees the other interpreter's memory as its own.
    let mut shared = Interp::with_page(64, 64).expect("valid page size");
    shared
        .set_limits(Limits::none().with_max_memory(8 * MIB))
        .expect("the allocator is installed");

    // The big one holds 24 MiB: well under its own 64 MiB, three times the
    // small one's cap.
    let mut big = own(64);
    big.run_str(&keep("bigKeep1567", 24))
        .expect("under its own cap");
    assert!(big.steps_used() > 0);

    // The process-wide cap is past: the shared interpreter is stopped by
    // memory that is not its own...
    assert_eq!(
        shared.run_str("1 1 100 { pop } for"),
        Err(PsError::MemoryExceeded)
    );
    // ...and the small one is not.
    small
        .run_str("/smallNew1567 1000 array def 1 1 100 { pop } for")
        .expect("the big one's memory is not the small one's");
    assert!(small.steps_used() > 0);
    assert_eq!(stack(&small), ["7"]);

    // The small one passes its own cap, one big allocation (refused before
    // it is made) and many small ones (stopped at the look between slices).
    assert_eq!(
        small.run_str("(x) 9000000 string"),
        Err(PsError::MemoryExceeded)
    );
    assert!(small.steps_used() > 0);
    assert_eq!(stack(&small), ["7", "(x)", "9000000"], "operands kept");
    assert_eq!(
        small.run_str(&keep("smallKeep1567", 12)),
        Err(PsError::MemoryExceeded)
    );
    assert!(small.steps_used() > 0);

    // Each kept its state: the small one's definitions, the big one's
    // memory; the big one runs on.
    small.set_limits(Limits::none()).expect("no limits");
    small
        .run_str("clear smallState1567 smallNew1567 length /smallKeep1567 where")
        .expect("small's state");
    assert_eq!(stack(&small), ["(kept)", "1000", "false"]);
    big.run_str("bigKeep1567 length bigKeep1567 0 get length")
        .expect("big runs on");
    assert_eq!(stack(&big), ["384", "65536"]);
}

/// Two programs run by turns with `step_n`, as a host drawing frames
/// does: each counts only its own slices.
#[test]
fn programs_run_by_turns_count_their_own_slices() {
    let _serial = serial();
    let mut light = own(4);
    let mut heavy = own(64);
    light.begin_source(b"1 1 2000 { pop /lightTmp1567 100 array def } for (light) print");
    heavy.begin_source(keep("heavyKeep1567", 24).as_bytes());
    let (mut light_running, mut heavy_running) = (true, true);
    while light_running || heavy_running {
        if heavy_running {
            heavy_running = heavy.step_n(50).expect("heavy is under its cap");
        }
        if light_running {
            light_running = light.step_n(50).expect("light is under its cap");
        }
    }
    assert_eq!(light.captured_stdout(), b"light");
    assert!(light.steps_used() > 0);

    // Now the light one goes over by turns, and only it stops.
    let mut light = own(4);
    let mut heavy = own(64);
    light.begin_source(keep("lightKeep1567", 8).as_bytes());
    heavy.begin_source(keep("heavyKeep1567b", 16).as_bytes());
    let mut light_err = None;
    let (mut light_running, mut heavy_running) = (true, true);
    while light_running || heavy_running {
        if heavy_running {
            heavy_running = heavy.step_n(50).expect("heavy is under its cap");
        }
        if light_running {
            match light.step_n(50) {
                Ok(more) => light_running = more,
                Err(e) => {
                    light_err = Some(e);
                    light_running = false;
                }
            }
        }
    }
    assert_eq!(light_err, Some(PsError::MemoryExceeded));
    assert!(light.steps_used() > 0);
    heavy
        .run_str("heavyKeep1567b length")
        .expect("heavy finished");
    assert_eq!(stack(&heavy), ["256"]);
}

/// Between runs an interpreter's count is frozen: the host's reads that
/// ask the memory cap (the shown text, the hit regions, the PDF) are not
/// refused for what another interpreter did meanwhile.
#[test]
fn a_parked_interpreter_is_not_charged_for_another() {
    let _serial = serial();
    let mut parked = own(4);
    parked.set_text_recording(true);
    parked.enable_pdf();
    parked
        .run_str(
            "/Helvetica 12 selectfont 5 30 moveto (Parked) show \
             0 0 moveto 20 0 rlineto 0 20 rlineto closepath /box1567 hitregion",
        )
        .expect("parked draws");
    let mut other = own(64);
    other
        .run_str(&keep("otherKeep1567", 24))
        .expect("under its own cap");

    assert_eq!(parked.shown_text().expect("not refused").len(), 1);
    assert_eq!(
        parked.hit_regions_at(5.0, 60.0).expect("not refused"),
        ["box1567"]
    );
    let pdf = parked
        .pdf_document_limited()
        .expect("pdf is on")
        .expect("not refused");
    assert!(pdf.starts_with(b"%PDF"));
    parked.run_str("1 1 add pop").expect("still runs");
}

/// A show paused partway by a small `step_n` is not charged, when it
/// resumes, for what another interpreter did meanwhile (each step of a show
/// frame takes the interpreter's probe as it is then).
#[test]
fn a_paused_show_resumes_under_its_own_count() {
    let _serial = serial();
    let mut paused = own(4);
    // Recording the text makes the show ask its own copy of the cap at
    // every glyph (`shown_text_reserve`).
    paused.set_text_recording(true);
    let text = "Resume ".repeat(200);
    paused.begin_source(
        format!("/Helvetica 4 selectfont 0 10 moveto ({text}) show (shown) print").as_bytes(),
    );
    let shown = |it: &Interp| -> usize {
        it.shown_text()
            .expect("a read")
            .iter()
            .map(|t| t.text.len())
            .sum()
    };
    while shown(&paused) < 10 {
        assert!(paused.step_n(1).expect("starts"), "still running");
    }
    assert!(
        shown(&paused) < text.len(),
        "paused partway through the show"
    );
    let mut other = own(64);
    other
        .run_str(&keep("otherKeep1567b", 24))
        .expect("under its own cap");
    while paused.step_n(8).expect("resumes under its cap") {}
    assert_eq!(paused.captured_stdout(), b"shown");
}

/// Interpreters on separate threads count separately and exactly: the one
/// over its cap stops while the other, under its own, runs to the end, at
/// the same time.
#[test]
fn interpreters_on_separate_threads_count_separately() {
    let _serial = serial();
    let start = std::sync::Arc::new(std::sync::Barrier::new(2));
    let spawn = |cap: usize, mib: usize, name: &'static str| {
        let start = start.clone();
        std::thread::spawn(move || {
            let mut it = own(cap);
            start.wait();
            let r = it.run_str(&keep(name, mib));
            (r, it.steps_used())
        })
    };
    let over = spawn(8, 24, "threadOver1567");
    let under = spawn(64, 24, "threadUnder1567");
    let (over, over_steps) = over.join().expect("over thread");
    let (under, under_steps) = under.join().expect("under thread");
    assert_eq!(over, Err(PsError::MemoryExceeded));
    assert_eq!(under, Ok(()));
    assert!(over_steps > 0 && under_steps > 0);
}

/// A whole-file read of a FIFO takes its chunks from a helper thread; the
/// copy this thread keeps still counts (`memtrack::adopt`). Mutation-checked:
/// without the adopt, the read below runs to the end.
#[cfg(unix)]
#[test]
fn a_fifo_read_counts_against_the_reader() {
    let _serial = serial();
    let dir = common::scratch_dir("interp-memory-fifo");
    let fifo = dir.join("feed.ps");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo runs");
    assert!(made.success());
    let writer = {
        let fifo = fifo.clone();
        std::thread::spawn(move || {
            use std::io::Write;
            // 6 MiB of blank lines; the reader may stop early.
            if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(&fifo) {
                let line = [b' '; 65535];
                for _ in 0..96 {
                    if f.write_all(&line).and_then(|_| f.write_all(b"\n")).is_err() {
                        return;
                    }
                }
            }
        })
    };
    // The buffer doubles as it fills, and asks the cap for each doubling.
    // Counted, its 4 MiB plus the next 4 MiB pass 6 MiB; were the chunks'
    // frees to cancel the copy out, only the 8 MiB doubling would, and the
    // 6 MiB would be read whole.
    let mut it = own(6);
    let r = it.run_str(&format!("({}) run", fifo.display()));
    // A writer the read abandoned gets a broken pipe and stops.
    writer.join().expect("writer");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(it.steps_used() > 0);
}

/// Run `f` while another thread watches the process heap: the most it grew
/// past where it started, and `f`'s result (as `limits_memory.rs` does).
fn peak_growth<R>(f: impl FnOnce() -> R) -> (usize, R) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let base = pscat::memtrack::live_bytes();
    let (stop, peak) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicUsize::new(0)),
    );
    let watcher = {
        let (stop, peak) = (stop.clone(), peak.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let grown = pscat::memtrack::live_bytes().saturating_sub(base);
                peak.fetch_max(grown, Ordering::Relaxed);
                std::thread::sleep(std::time::Duration::from_micros(100));
            }
        })
    };
    let r = f();
    stop.store(true, Ordering::Relaxed);
    watcher.join().expect("watcher");
    (peak.load(Ordering::Relaxed), r)
}

/// `check_alloc` asks the interpreter's own cap before a big allocation is
/// made: 10 million array slots (well over 100 MB) are refused under 8 MiB
/// and never taken. Mutation-checked: asking only the process cap lets the
/// array be made and then stopped at the next look, with the peak to show.
#[test]
fn a_refused_allocation_is_never_made() {
    let _serial = serial();
    let mut it = own(8);
    it.run_str("(y)").expect("setup");
    let (peak, r) = peak_growth(|| it.run_str("10000000 array"));
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(peak < 32 * MIB, "the heap grew {peak} bytes");
    assert!(it.steps_used() > 0);
    assert_eq!(stack(&it), ["(y)", "10000000"]);
}

/// The count is exact: what a run keeps shows up in `interp_memory_used`,
/// and what it frees comes off again.
#[test]
fn the_count_follows_what_a_run_keeps() {
    let _serial = serial();
    let mut it = own(64);
    assert_eq!(Interp::new().interp_memory_used(), None);
    let start = it.interp_memory_used().expect("the cap is set");
    it.run_str(&keep("countKeep1567", 8))
        .expect("under the cap");
    let kept = it.interp_memory_used().expect("the cap is set") - start;
    assert!((8 * MIB..10 * MIB).contains(&kept), "kept {kept}");
    // Another interpreter's run changes nothing here.
    let mut other = own(64);
    other
        .run_str(&keep("countOther1567", 8))
        .expect("under its cap");
    assert_eq!(it.interp_memory_used(), Some(start + kept));
    it.run_str("currentdict /countKeep1567 undef")
        .expect("freed");
    let after = it.interp_memory_used().expect("the cap is set");
    assert!(after < start + MIB, "{after} left of {}", start + kept);
}

/// The shading kernel's worker threads merge lists that this thread frees,
/// and free the spawn bookkeeping this thread made: both are squared with
/// the interpreter's thread, so its count neither falls nor creeps up, run
/// after run. Mutation-checked both ways: without the carry the count falls
/// by the retired-pixel lists (about 1 MB a run here); without squaring the
/// spawn bookkeeping it climbs about 1.3 KB a run (with 10 workers).
#[test]
fn kernel_workers_do_not_drift_the_count() {
    let _serial = serial();
    let mut it = own(256);
    it.quiet_stderr();
    // Nearly every pixel overflows a 64-bit integer, which retires it to
    // the interpreter: the workers list each one.
    let prog = "/auto .kernelmode gsave 256 256 scale \
                256 256 [256 0 0 256 0 0] { /j exch def /i exch def \
                /x i 1000000000 mul def x x mul 0 mul 0.5 add } 1 kernelimage grestore";
    // The first runs fill the caches the later ones reuse.
    for _ in 0..3 {
        it.run_str(prog).expect("the kernel runs");
    }
    let before = it.interp_memory_used().expect("the cap is set") as i64;
    for _ in 0..50 {
        it.run_str(prog).expect("the kernel runs");
    }
    let after = it.interp_memory_used().expect("the cap is set") as i64;
    assert!(
        (after - before).abs() < 32 * 1024,
        "the count moved from {before} to {after} over 50 runs that keep nothing"
    );
}
