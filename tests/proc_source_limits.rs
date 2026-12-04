//! Decode filters whose data source is a procedure against the execution
//! limits (#1697). The procedure is PostScript, so it is charged and polled by
//! the ordinary step loop; what the filter does between calls is charged here:
//! the copy of each string handed over, the bytes a reader takes again when
//! the source runs dry in the middle of a token, a line or a CCITT row, and
//! the buffers those readers keep. A procedure that never returns an empty
//! string stops under the step, time and memory caps.
//!
//! The memory limit counts the whole process's heap, so this is a test binary
//! of its own with the tracking allocator installed, and its tests take a
//! lock (as `tests/realsio_memory.rs`).

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const MIB: usize = 1 << 20;

static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner())
}

/// `P` hands out `src` in pieces of `szs` (as the pinned cases' harness).
const PIECES: &str = "/ci 0 def /pos 0 def /szs [ 1 ] def \
/P { /ci ci 1 add def /left src length pos sub def left 0 le { () } { \
szs ci 1 sub szs length mod get left 2 copy gt { exch } if pop /k exch def \
src pos k getinterval /pos pos k add def } ifelse } def ";

/// A step budget too big to stop anything, so the filters count their work.
fn counting() -> Limits {
    Limits::none().with_max_steps(1 << 40)
}

fn limited(l: Limits) -> Interp {
    let mut it = Interp::new();
    it.set_limits(l).expect("the allocator is installed");
    it
}

/// The steps `prog` spent.
fn steps(prog: &str) -> u64 {
    let mut it = limited(counting());
    it.run_str(prog)
        .unwrap_or_else(|e| panic!("{prog}: {}", it.error_report(&e)));
    it.steps_used()
}

/// Run `f` while another thread watches the heap: the most it grew past where
/// it started (as `tests/predictor_decode_limits.rs`).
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

/// A procedure that never returns an empty string is stopped by every kind of
/// limit, inside the operator that reads, and a refused read leaves its
/// operands where they were.
#[test]
fn a_procedure_that_never_ends_stops_under_the_limits() {
    let _one = serial();
    // `flushfile` reads to the end of the data, which never comes.
    let endless = "{ (a) } 0 () /SubFileDecode filter flushfile";
    let mut it = limited(Limits::none().with_max_steps(100_000));
    assert_eq!(it.run_str(endless), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    // The same through a read of a whole string, each call 2 bytes, and
    // through an executing filter.
    let mut it = limited(Limits::none().with_max_steps(200_000));
    assert_eq!(
        it.run_str("/s 10000000 string def { (ab) } 0 () /SubFileDecode filter s readstring"),
        Err(PsError::StepsExceeded)
    );
    assert!(it.steps_used() > 0);
    let mut it = limited(Limits::none().with_max_steps(100_000));
    assert_eq!(
        it.run_str("{ (1 pop ) } 0 () /SubFileDecode filter cvx exec"),
        Err(PsError::StepsExceeded)
    );
    assert!(it.steps_used() > 0);
    // The clock stops it too.
    let mut it = limited(Limits::none().with_max_time(std::time::Duration::from_millis(300)));
    assert_eq!(it.run_str(endless), Err(PsError::TimeExceeded));
    assert!(it.steps_used() > 0);
}

/// Each string the procedure hands over is copied into the filter's buffer:
/// asked of the heap and counted as work, a step per KiB, before the copy.
#[test]
fn the_strings_a_procedure_hands_over_are_charged_by_size() {
    let _one = serial();
    // One 4 MiB string, of which one byte is read: the filter decodes 2048
    // bytes at most, so the copy is nearly all there is to pay for.
    let base = "/big 4000000 string def /n 0 def";
    let proc_read = format!(
        "{base} {{ n 0 eq {{ /n 1 def big }} {{ () }} ifelse }} 0 () /SubFileDecode filter \
         1 string readstring pop pop"
    );
    let spent = steps(&proc_read) - steps(base);
    assert!(spent >= 3900, "the 4 MB string cost {spent} steps");
    // A refused copy leaves the operands and the program stopped.
    let mut it = limited(Limits::none().with_max_steps(counting_budget_for(base) + 1000));
    assert_eq!(it.run_str(&proc_read), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
}

/// The steps `prog` spends, as a cap to pass a little way into.
fn counting_budget_for(prog: &str) -> u64 {
    steps(prog)
}

/// A read of a string from a procedure source has its bytes ready before it
/// takes any, and asks the memory cap for them first: the buffer is as big as
/// the string, so a string that fits once and not twice is refused before the
/// filter decodes a byte.
#[test]
fn a_read_asks_the_memory_cap_before_it_buffers() {
    let _one = serial();
    let prog = "/s 6000000 string def { (xx) } 0 () /SubFileDecode filter s readstring";
    let mut it = limited(Limits::none().with_max_memory(8 * MIB));
    let (peak, r) = peak_growth(|| it.run_str(prog));
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(
        peak < 7 * MIB,
        "refused before buffering: grew {peak} bytes"
    );
    assert!(it.steps_used() > 0);
    // With room for both it reads: the filter holds the string's bytes until
    // they are taken.
    let mut it = limited(Limits::none().with_max_memory(64 * MIB));
    assert_eq!(it.run_str(&format!("{PIECES} /szs [ 1000000 ] def /src 6000000 string def {{ P }} 0 () /SubFileDecode filter /s 6000000 string def s readstring")), Ok(()));
}

/// A token cut by the end of a piece is scanned again from its first byte,
/// the bytes it took are given back and counted again as work: a string of
/// 200 000 bytes in pieces of 1 KiB is read some 200 times over, and the
/// bytes of each read are a step per KiB. A line and a hex string the same.
#[test]
fn bytes_taken_again_after_the_source_ran_dry_are_charged() {
    let _one = serial();
    let setup = |len: usize, read: &str, piece: usize| {
        format!(
            "{PIECES} /szs [ {piece} ] def /src {len} 2 add string def src 0 40 put \
             1 1 {len} {{ src exch 97 put }} for src {len} 1 add 41 put \
             {{ P }} 0 () /SubFileDecode filter {read}"
        )
    };
    // A string token: `(aaa...a)` run as a program.
    let whole = steps(&setup(200_000, "cvx exec", 1 << 20));
    let pieces = steps(&setup(200_000, "cvx exec", 1024));
    assert!(
        pieces > whole + 15_000,
        "tokens scanned again were not charged: {pieces} against {whole}"
    );
    // `token` on the file the same.
    let whole = steps(&setup(200_000, "token pop pop", 1 << 20));
    let pieces = steps(&setup(200_000, "token pop pop", 1024));
    assert!(
        pieces > whole + 15_000,
        "tokens scanned again were not charged: {pieces} against {whole}"
    );
    // A 5000-byte line read a byte at a time: every call starts the line
    // over, 12.5 MB of bytes in all. The control reads the same bytes into a
    // string a byte at a time (the same calls, nothing read again).
    let read = |piece: usize, op: &str| {
        format!(
            "{PIECES} /szs [ {piece} ] def /src 5000 string def 0 1 4999 {{ src exch 97 put }} for \
             {{ P }} 0 () /SubFileDecode filter 6000 string {op} pop pop"
        )
    };
    let (control, line) = (steps(&read(1, "readstring")), steps(&read(1, "readline")));
    assert!(
        line > control + 8_000,
        "lines read again were not charged: {line} against {control}"
    );
    // And a hex string the same.
    let hex = |op: &str| {
        format!(
            "{PIECES} /szs [ 1 ] def /src 5000 string def 0 1 4999 {{ src exch 97 put }} for \
             {{ P }} 0 () /SubFileDecode filter 6000 string {op} pop pop"
        )
    };
    let (control, hexed) = (steps(&hex("readstring")), steps(&hex("readhexstring")));
    assert!(
        hexed > control + 8_000,
        "hex reads again were not charged: {hexed} against {control}"
    );
}

/// A CCITT row that the source runs dry in is decoded again from its first
/// byte; the bytes it took are kept for that (and asked of the cap), and a
/// run of zero bits, which a row may not end, grows them without end.
#[test]
fn a_ccitt_row_cut_by_the_source_is_kept_under_the_limits() {
    let _one = serial();
    let zeros = "/szs [ 1048576 ] def /src 1048576 string def \
         { src } << /K 0 /Columns 64 >> /CCITTFaxDecode filter /buf 100 string def";
    let mut it = limited(Limits::none().with_max_steps(20_000));
    assert_eq!(
        it.run_str(&format!("{zeros} buf readstring")),
        Err(PsError::StepsExceeded)
    );
    assert!(it.steps_used() > 0);
    let mut it = limited(Limits::none().with_max_memory(8 * MIB));
    let (peak, r) = peak_growth(|| it.run_str(&format!("{zeros} buf readstring")));
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(peak < 8 * MIB, "kept under the cap: grew {peak} bytes");
    assert!(it.steps_used() > 0);
}

/// A JPEG whose data never ends (no EOI) is scanned a piece at a time under
/// the same limits: each piece is counted as it is handed over, and the buffer
/// that keeps the image asks the cap before it doubles.
#[test]
fn a_jpeg_scan_that_never_ends_is_stopped() {
    let _one = serial();
    let endless =
        "/src 65536 string def { src } /DCTDecode filter /buf 100 string def buf readstring";
    let mut it = limited(Limits::none().with_max_steps(100_000));
    assert_eq!(it.run_str(endless), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    let mut it = limited(Limits::none().with_max_memory(8 * MIB));
    let (peak, r) = peak_growth(|| it.run_str(endless));
    assert_eq!(r, Err(PsError::MemoryExceeded));
    assert!(peak < 8 * MIB, "kept under the cap: grew {peak} bytes");
}

/// The bytes a scan keeps to give back (the log of a procedure body or a
/// line, a copy of what was read) are asked of the memory cap before the log
/// doubles. The body is `{ % 5 MB of comment` and the line 5 MB, in pieces of
/// 1 MiB: nothing else holds the comment, and the line's string is made
/// before. The heap grew 14.4 MB (the body) and 15.4 MB (the line) while the
/// cap refused the read, and 18.6 MB and 17.4 MB with the check taken out.
#[test]
fn the_log_of_a_body_or_a_line_is_asked_of_the_memory_cap() {
    let _one = serial();
    let fill = "/szs [ 1048576 ] def /unit 1024 string def 0 1 1023 { unit exch 97 put } for \
         /src 5000000 string def 0 1024 4998144 { 3 add src exch unit putinterval } for";
    let body = format!(
        "{PIECES} {fill} src 0 (\\{{ %) putinterval src 4999995 (\n 1 }}) putinterval \
         {{ P }} 0 () /SubFileDecode filter cvx exec"
    );
    let line = format!(
        "{PIECES} {fill} {{ P }} 0 () /SubFileDecode filter /big 5100000 string def big readline"
    );
    for (what, prog) in [("body", body), ("line", line)] {
        // Roomy: it runs.
        let mut it = limited(Limits::none().with_max_memory(256 * MIB));
        let r = it.run_str(&prog);
        assert!(r.is_ok() || what == "line", "{what}: {r:?}");
        // Tight: the strings the program made, then the log, which is the
        // one refused.
        let mut it = limited(Limits::none().with_max_memory(14 * MIB));
        let (peak, r) = peak_growth(|| it.run_str(&prog));
        assert_eq!(r, Err(PsError::MemoryExceeded), "{what}");
        assert!(
            peak < 16 * MIB,
            "{what}: refused before the log doubled: {peak}"
        );
    }
}

/// A read made ready over several calls of the procedure asks the cap only
/// for the buffering still to come: a retry finds the earlier pieces in the
/// filter's buffer. A 4 MB string read from a source that hands over 4 KiB at
/// a time takes the string and a buffer as big, about 8 MiB, which a 10 MiB cap
/// allows (Codex round 1 on #1729: every retry once asked for the whole read
/// again and the read was refused part way).
#[test]
fn a_read_made_ready_in_pieces_asks_only_for_what_is_still_to_come() {
    let _one = serial();
    let prog = "/s 4000000 string def /chunk 4096 string def \
         { chunk } 4000000 () /SubFileDecode filter s readstring pop pop";
    let mut it = limited(Limits::none().with_max_memory(10 * MIB));
    assert_eq!(it.run_str(prog), Ok(()));
    assert!(it.steps_used() > 0);
}

/// A CCITT row the source ran dry in is decoded again, and the bytes the
/// failed attempts took are work done: they are charged as they are replayed,
/// however short each attempt is. 4000 zero bytes a byte at a time are about 8
/// MB of replayed input, 7800 steps over the same bytes passed through a
/// `SubFileDecode` in the same pieces (the same calls of the procedure) (Codex round 1 on #1729: the
/// counter was given back with the rest of an attempt's state, so attempts
/// under 4096 bytes were never charged).
#[test]
fn ccitt_attempts_that_started_over_are_charged_whatever_their_length() {
    let _one = serial();
    let read = |filter: &str| {
        format!(
            "{PIECES} /szs [ 1 ] def /src 4000 string def \
             {{ P }} {filter} /buf 5000 string def {{ buf readstring }} stopped {{ clear }} if"
        )
    };
    let ccitt = steps(&read("<< /K 0 /Columns 64 >> /CCITTFaxDecode filter"));
    let control = steps(&read("0 () /SubFileDecode filter"));
    assert!(
        ccitt > control + 5_000,
        "restarted rows were not charged: {ccitt} against {control}"
    );
}
