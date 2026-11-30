//! String operators against the execution limits (#1499, after #1428 and
//! #1362). Every copy of a string's bytes is asked of `--max-memory` before it
//! is made and counted as work against `--max-steps`, a step per KiB as a file
//! read is: `token`, `cvi`, `cvr`, `putinterval` and `copy`. A refusal (an
//! access error, a name too long) comes before any of it, so it costs nothing,
//! and an operator that is stopped by a limit leaves its operands. The memory
//! limit counts the whole process's heap, so this is a test binary of its own
//! with one test, as `tests/cvs_limits.rs`.

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const MIB: usize = 1 << 20;
const BIG: &str = "16777216";

/// Run `f` while another thread watches the heap: the most it grew past
/// where it started. The refused copy of a string is freed again by the time
/// anyone looks, and a name that was interned is not, so a refusal that came
/// after the copy was made would otherwise pass as one that came before.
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

fn with(limits: Limits) -> Interp {
    let mut it = Interp::new();
    it.set_limits(limits).expect("the allocator is installed");
    it.capture_stdout();
    it
}

/// The steps `prog` costs under a limit loose enough never to stop it.
fn steps_of(prog: &str) -> u64 {
    let mut it = with(Limits::none().with_max_steps(u64::MAX / 2));
    it.run_str(prog).unwrap_or_else(|e| panic!("{prog}: {e:?}"));
    it.steps_used()
}

#[test]
fn string_copies_are_preflighted_and_charged() {
    assert!(pscat::memtrack::installed());

    // A step per KiB: a 16 MiB string costs 16384 more steps than a small one.
    // (A string of NULs is all white space to `token`, and not a number to
    // `cvi`, which raises a catchable error after the copy was made.)
    for op in ["token pop", "cvi", "cvr"] {
        let small = steps_of(&format!("{{ (7) {op} }} stopped pop clear"));
        let big = steps_of(&format!(
            "/s {BIG} string def {{ s {op} }} stopped pop clear"
        ));
        assert!(small < 100, "{op}: a short string costs few steps: {small}");
        assert!(
            big >= small + 16000,
            "{op}: a 16 MiB string is counted as work: {small} -> {big}"
        );
    }
    for (name, prog) in [
        ("putinterval", "s 0 s putinterval"),
        ("copy", "s s copy pop"),
    ] {
        let small = steps_of(&format!("/s (7) def {prog}"));
        let big = steps_of(&format!("/s {BIG} string def {prog}"));
        assert!(small < 100, "{name}: {small}");
        assert!(big >= small + 16000, "{name}: {small} -> {big}");
    }

    // Each call counts, so a loop of them meets the step cap.
    for op in [
        "token pop",
        "cvr pop",
        "cvi pop",
        "s 0 s putinterval",
        "s s copy pop",
    ] {
        let prog = if op.starts_with("s ") {
            format!("/s {BIG} string def 100 {{ {op} }} repeat")
        } else {
            format!("/s {BIG} string def 100 {{ {{ s {op} }} stopped {{ clear }} if }} repeat")
        };
        let mut it = with(Limits::none().with_max_steps(1000));
        assert_eq!(it.run_str(&prog), Err(PsError::StepsExceeded), "{prog}");
    }

    // The copy is asked of the memory cap before it is made: a 16 MiB string
    // and its 16 MiB copy do not fit in 24 MiB. The operands are still there.
    for (op, operands) in [("s token", 1), ("s 0 s putinterval", 3), ("s s copy", 2)] {
        let mut it = with(Limits::none().with_max_memory(24 * MIB));
        let prog = format!("/s {BIG} string def {op}");
        assert_eq!(it.run_str(&prog), Err(PsError::MemoryExceeded), "{prog}");
        assert_eq!(it.operand_count(), operands, "{prog}: operands left");
    }
    // With room for it the same calls succeed.
    for op in [
        "s token pop",
        "s cvr pop",
        "s 0 s putinterval",
        "s s copy pop",
    ] {
        let mut it = with(Limits::none().with_max_memory(100 * MIB));
        let prog = format!("/s {BIG} string def {{ {op} }} stopped {{ clear }} if");
        assert_eq!(it.run_str(&prog), Ok(()), "{prog}");
    }

    // `cvn` makes the text of its string and interns it (up to four times the
    // string): asked of the memory cap first, and counted as work.
    let mut it = with(Limits::none().with_max_memory(24 * MIB));
    it.run_str(&format!("/s {BIG} string def"))
        .expect("the string");
    let (peak, r) = peak_growth(|| it.run_str("s cvn"));
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(peak < 2 * MIB, "refused before the copy: grew {peak} bytes");
    assert_eq!(it.operand_count(), 1);
    let small = steps_of("{ (7) cvn } stopped pop clear");
    let big = steps_of(&format!(
        "/s {BIG} string def {{ s cvn pop }} stopped pop clear"
    ));
    assert!(big >= small + 16000, "cvn: {small} -> {big}");

    // `cvn` of a string with bytes that are not UTF-8 makes text three times
    // as long (each bad byte is U+FFFD, 3 bytes) and interns a second copy of
    // it while the first is live: the preflight counts both. 16 MiB of 0xFF is
    // 48 MiB of text, two copies of it 96 MiB, against a cap of 81 MiB that a
    // preflight of four times the string (64 MiB) passes.
    let mut it = with(Limits::none().with_max_memory(81 * MIB));
    it.run_str(&format!(
        "/s {BIG} string def s 0 255 put /n 1 def \
         24 {{ s n s 0 n getinterval putinterval /n n 2 mul def }} repeat"
    ))
    .expect("16 MiB of 0xFF");
    let (peak, r) = peak_growth(|| it.run_str("s cvn"));
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(
        peak < 2 * MIB,
        "refused before the copies: grew {peak} bytes"
    );
    assert_eq!(it.operand_count(), 1);

    // `cvs` of a name copies the name's text, so a large name (`cvn` of a 16 MiB
    // string) is charged like a large string: a step per KiB, the memory cap
    // asked first, and a name that does not fit the buffer is a `rangecheck`
    // that costs nothing.
    let named = format!("/s {BIG} string def /n s cvn def");
    let setup = steps_of(&named);
    let used = steps_of(&format!("{named} n s cvs pop"));
    assert!(used >= setup + 16000, "cvs of a name: {setup} -> {used}");
    let mut it = with(Limits::none().with_max_steps(setup + 5000));
    assert_eq!(
        it.run_str(&format!("{named} 100 {{ n s cvs pop }} repeat")),
        Err(PsError::StepsExceeded)
    );
    let mut it = with(Limits::none().with_max_steps(setup + 5000));
    assert_eq!(
        it.run_str(&format!(
            "{named} 100 {{ {{ n (ab) cvs }} stopped pop clear }} repeat"
        )),
        Ok(()),
        "a name too long for the buffer is refused for nothing"
    );
    // The string and its name are 32 MiB of heap; a third copy would be 48
    // under a 40 MiB cap. (The cap counts the growth of one run, so the setup
    // is in the same program.)
    let mut it = with(Limits::none().with_max_memory(40 * MIB));
    // (A name is interned for good, and `named` was made above: this one's
    // text differs by a byte, or making it would cost the heap nothing.)
    let fresh = format!("/s {BIG} string def s 0 77 put /n s cvn def");
    let (peak, r) = peak_growth(|| it.run_str(&format!("{fresh} n s cvs")));
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(
        peak < 40 * MIB,
        "refused before the copy: grew {} MiB",
        peak / MIB
    );
    assert_eq!(it.operand_count(), 2);

    // `search` and `anchorsearch` scan the string in place: no copy, but the
    // pass is work, a step per KiB (a hundred of them over 16 MiB are 1.6 GiB).
    for op in ["s (x) search pop pop", "s s anchorsearch pop pop pop"] {
        let small = steps_of(&format!("/s (7) def {op}"));
        let big = steps_of(&format!("/s {BIG} string def {op}"));
        assert!(small < 100, "{op}: {small}");
        assert!(big >= small + 16000, "{op}: {small} -> {big}");
        let mut it = with(Limits::none().with_max_steps(1000));
        assert_eq!(
            it.run_str(&format!("/s {BIG} string def 100 {{ {op} }} repeat")),
            Err(PsError::StepsExceeded),
            "{op}"
        );
    }

    // A string that does not fit is a `rangecheck` before the copy is asked of
    // the limits: the 16 MiB source would not fit beside itself under 24 MiB.
    for (prog, left) in [("d 0 s putinterval", 3), ("s d copy", 2)] {
        let mut it = with(Limits::none().with_max_memory(24 * MIB));
        assert_eq!(
            it.run_str(&format!(
                "/d (ab) def /s {BIG} string def \
                 {{ {prog} }} stopped {{ $error /errorname get = count = }} if"
            )),
            Ok(()),
            "{prog}"
        );
        assert_eq!(
            it.captured_stdout(),
            format!("rangecheck\n{left}\n").as_bytes(),
            "{prog}"
        );
    }

    // An access refusal comes before the copy is asked of the limits: a
    // `noaccess` source, or a `readonly` or `noaccess` destination. Each is
    // `(program, operands left, refused when merely readonly)`: a `readonly`
    // string may still be read, only a write into it refuses.
    for (prog, left, writes) in [
        ("s token", 1, false),
        ("s cvi", 1, false),
        ("s cvr", 1, false),
        ("s cvn", 1, false),
        ("s (x) search", 2, false),
        ("(x) s search", 2, false),
        ("s s anchorsearch", 2, false),
        ("s 0 get", 2, false),
        ("s 0 1 getinterval", 3, false),
        ("s (x) copy", 2, false),
        ("(x) 0 s putinterval", 3, false),
        ("(x) s copy", 2, true),
        ("s 0 (x) putinterval", 3, true),
        ("s 0 65 put", 3, true),
        ("s s cvs", 2, true),
        ("s (xx) cvs", 2, false),
        ("255 16 s cvrs", 3, true),
    ] {
        for access in ["noaccess", "readonly"] {
            if access == "readonly" && !writes {
                continue;
            }
            // Not even the memory cap is looked at: the string alone is 16 MiB
            // under a 24 MiB cap, and a copy would not fit beside it.
            let mut it = with(Limits::none().with_max_memory(24 * MIB));
            assert_eq!(
                it.run_str(&format!(
                    "/s {BIG} string {access} def {{ {prog} }} stopped {{ $error /errorname get = count = }} if"
                )),
                Ok(()),
                "{access}: {prog}"
            );
            assert_eq!(
                it.captured_stdout(),
                format!("invalidaccess\n{left}\n").as_bytes(),
                "{access}: {prog}"
            );
            // And no work is counted: a hundred refusals pass a 1000-step cap.
            let mut it = with(Limits::none().with_max_steps(1000));
            assert_eq!(
                it.run_str(&format!(
                    "/s {BIG} string {access} def 100 {{ {{ {prog} }} stopped pop clear }} repeat"
                )),
                Ok(()),
                "{access}: {prog}: refused calls cost no steps"
            );
        }
    }
}
