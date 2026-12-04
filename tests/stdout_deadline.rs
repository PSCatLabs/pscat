//! A program's write to stdout or stderr is held to `--max-time` (#1457).
//!
//! A write to a pipe nobody drains used to block in `write_all` with no
//! deadline, so `--max-time` could not end a program stuck on a slow
//! consumer. Each test here bounds its own run: the child is waited on with
//! the deadline helpers in `tests/common`, which kill it and fail the test
//! instead of hanging the suite. Unix only: the timed write is built on
//! `poll(2)`/`fstat(2)`, and on Windows a write still blocks as before.
//!
//! The tests that fill a pipe expect it to hold what a pipe normally does
//! (64 KiB). A Mac short of pipe memory hands out pipes of 512 bytes (#1646):
//! each such test measures a pipe first and skips with a `SKIPPED` line, or
//! fails when `PSCAT_REQUIRE_PIPE_TESTS` is set (CI), see `common::pipe_holds`.
//!
//! Under a limit that is not reached, nothing may change: the bytes, their
//! order against stderr, where a write error surfaces. The differential
//! tests run each program with and without `--max-time` and compare.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_pscat");

/// The hang guard for one child. Generous: it stops a hang, it does not time
/// the run (a stopped write ends well inside it).
const GUARD: Duration = Duration::from_secs(30);

/// Four MiB: far more than any pipe or socket buffer holds by default, so a
/// write of it blocks once the buffer is full.
const BIG: usize = 4 << 20;

/// The time limits a run that must stop tries in turn: the first is long
/// enough for any program below to fill a pipe on an idle machine; a loaded
/// one gets the next, so a stop always comes while a write is waiting (the
/// test checks the descriptor is full), never before the write began.
const STOP_AFTER: [&str; 3] = ["0.5", "2", "8"];

/// The two files every differential program writes through.
const FILES: &str = "/f (%stdout) (w) file def /e (%stderr) (w) file def ";

fn spawn(args: &[&str], stdout: Stdio, stderr: Stdio) -> Child {
    Command::new(BIN)
        .args(args)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .expect("spawn pscat")
}

fn set_nonblocking(fd: &impl AsRawFd, on: bool) {
    let fd = fd.as_raw_fd();
    // SAFETY: plain fcntl flag changes on a descriptor the test owns.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        assert!(flags >= 0);
        let flags = if on {
            flags | libc::O_NONBLOCK
        } else {
            flags & !libc::O_NONBLOCK
        };
        assert!(libc::fcntl(fd, libc::F_SETFL, flags) == 0);
    }
}

/// Run `program` with a short `--max-time` and stdout a pipe the test never
/// reads while the child runs, until a run's stop comes with the pipe full
/// (each of [`STOP_AFTER`] in turn). Returns the child's stderr, its exit code
/// and what the pipe held when it exited.
fn undrained_pipe(program: &str, capacity: usize) -> (String, Option<i32>, Vec<u8>) {
    let mut last = None;
    for limit in STOP_AFTER {
        let (mut reader, writer) = std::io::pipe().expect("a pipe for the child's stdout");
        let child = spawn(
            &["--max-time", limit, "-e", program],
            writer.into(),
            Stdio::piped(),
        );
        let out = common::wait_with_deadline(child, GUARD);
        // The child has exited and the test's copy of the write end went
        // with the `Command`, so this reads what the pipe held, then EOF.
        let mut held = Vec::new();
        reader.read_to_end(&mut held).expect("read the pipe");
        let full = full(held.len(), capacity);
        last = Some((
            String::from_utf8_lossy(&out.stderr).into_owned(),
            out.status.code(),
            held,
        ));
        if full {
            break;
        }
    }
    last.expect("at least one run")
}

/// Full, give or take one write's worth: the writer was waiting on it.
fn full(held: usize, capacity: usize) -> bool {
    held + 4096 >= capacity
}

fn assert_stopped_by_time(what: &str, stderr: &str, code: Option<i32>) {
    assert!(
        stderr.contains("limitexceeded (time)"),
        "{what}: expected the time limit, got status {code:?}, stderr {stderr}"
    );
    assert_eq!(code, Some(1), "{what}: {stderr}");
}

/// Every writer that sends a program's output to stdout stops at the time
/// limit when the reader never drains the pipe. The pipe is full when the
/// child exits (the stop was a write waiting on it), and holds the start of
/// the output: what was written stays written.
#[test]
fn every_stdout_writer_stops_at_max_time_on_an_undrained_pipe() {
    let capacity = common::pipe_capacity();
    if !common::pipe_holds(capacity, common::NORMAL_PIPE) {
        return;
    }
    let big = BIG.to_string();
    let cases: Vec<(&str, String, &[u8])> = vec![
        ("=", format!("{big} string ="), b"\0"),
        // `==` bounds one string (#703): a loop of them.
        ("==", "{ 1000 string == } loop".into(), b""),
        ("print", format!("{big} string print"), b"\0"),
        (
            "write",
            "/f (%stdout) (w) file def { f 65 write } loop".into(),
            b"A",
        ),
        (
            "writestring",
            format!("(%stdout) (w) file {big} string writestring"),
            b"\0",
        ),
        (
            "writehexstring",
            format!("(%stdout) (w) file {big} string writehexstring"),
            b"0",
        ),
        (
            "flushfile",
            "/f (%stdout) (w) file def { f (AAAA) writestring f flushfile } loop".into(),
            b"A",
        ),
        ("flush", "{ (AAAA) print flush } loop".into(), b"A"),
        // `stack` and `pstack` bound what one call prints (#703), so a
        // loop of them, not one big operand, passes the pipe's size.
        (
            "stack",
            "{ 1 1 1000 { } for stack clear } loop".into(),
            b"0123456789\n",
        ),
        (
            "pstack",
            "{ 1 1 1000 { } for pstack clear } loop".into(),
            b"0123456789\n",
        ),
        (
            "printobject",
            "{ 60000 string 0 printobject } loop".into(),
            b"",
        ),
    ];
    for (what, program, alphabet) in cases {
        let (stderr, code, held) = undrained_pipe(&program, capacity);
        assert_stopped_by_time(what, &stderr, code);
        assert!(
            full(held.len(), capacity),
            "{what}: the pipe holds {} of {capacity} bytes: the stop was not a blocked write",
            held.len()
        );
        assert!(held.len() < BIG, "{what}: the whole output was written");
        if !alphabet.is_empty() {
            assert!(
                held.iter().all(|b| alphabet.contains(b)),
                "{what}: the pipe holds bytes that are not the output's start"
            );
        }
    }
}

/// The same for a stdout that is a stream socket (libuv gives children
/// socketpairs for stdio).
#[test]
fn a_stdout_socket_nobody_reads_stops_at_max_time() {
    // What a fresh pair holds on this machine.
    let capacity = {
        let (_ours, mut theirs) = UnixStream::pair().expect("a socket pair");
        theirs.set_nonblocking(true).expect("non-blocking");
        let mut n = 0;
        for piece in [4096usize, 1] {
            let chunk = vec![b'#'; piece];
            while let Ok(k) = theirs.write(&chunk) {
                n += k;
            }
        }
        n
    };
    let mut last = None;
    for limit in STOP_AFTER {
        let (mut ours, theirs) = UnixStream::pair().expect("a socket pair");
        let child = spawn(
            &["--max-time", limit, "-e", &format!("{BIG} string =")],
            Stdio::from(OwnedFd::from(theirs)),
            Stdio::piped(),
        );
        let out = common::wait_with_deadline(child, GUARD);
        let mut held = Vec::new();
        ours.read_to_end(&mut held).expect("read the socket");
        let done = full(held.len(), capacity);
        last = Some((out, held));
        if done {
            break;
        }
    }
    let (out, held) = last.expect("at least one run");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_stopped_by_time("= to a socket", &stderr, out.status.code());
    assert!(
        full(held.len(), capacity),
        "the socket holds {} of {capacity} bytes: the stop was not a blocked write",
        held.len()
    );
    assert!(held.len() < BIG && held.iter().all(|&b| b == 0));
}

/// A datagram socket keeps its message boundaries under a limit: one write
/// of 2048 bytes is one datagram of 2048 bytes, as without one.
#[test]
fn a_datagram_stdout_gets_the_same_datagrams_under_a_time_limit() {
    for flags in [&[][..], &["--max-time", "30"][..]] {
        let (ours, theirs) = UnixDatagram::pair().expect("a datagram socket pair");
        let mut args = flags.to_vec();
        args.extend(["-e", "(%stdout) (w) file 2048 string writestring"]);
        let child = spawn(&args, Stdio::from(OwnedFd::from(theirs)), Stdio::piped());
        let out = common::wait_with_deadline(child, GUARD);
        assert!(out.status.success(), "{flags:?}");
        ours.set_nonblocking(true).expect("non-blocking");
        let mut sizes = Vec::new();
        let mut buf = vec![0u8; 1 << 16];
        while let Ok(n) = ours.recv(&mut buf) {
            sizes.push(n);
        }
        assert_eq!(sizes, [2048], "{flags:?}: the datagrams received");
    }
}

/// `(%stderr)` is held to the limit too. The reader here is slow, not absent
/// (64 KiB per 10 ms): the CLI's own error report after the stop is written
/// to the same stderr and needs a reader to finish. Unbounded, the 16 MiB
/// write would go through in full at that pace (2.6 s); stopped at the limit,
/// a part of it does. The program's own bytes (NULs) must have arrived: the
/// stop came while the write was under way.
#[test]
fn a_stderr_write_to_a_slow_reader_stops_at_max_time() {
    for limit in ["0.3", "1"] {
        let (zeros, total, tail, code) = stderr_to_slow_reader(limit);
        if zeros == 0 && limit != "1" {
            continue;
        }
        assert!(tail.contains("limitexceeded (time)"), "{tail}");
        assert_eq!(code, Some(1));
        assert!(zeros > 0, "none of the program's bytes reached stderr");
        assert!(total < 16 << 20, "the whole stderr write went through");
        return;
    }
}

fn stderr_to_slow_reader(limit: &str) -> (usize, usize, String, Option<i32>) {
    let (mut reader, writer) = std::io::pipe().expect("a pipe for the child's stderr");
    let child = spawn(
        &[
            "--max-time",
            limit,
            "-e",
            "(%stderr) (w) file 16777216 string writestring",
        ],
        Stdio::null(),
        writer.into(),
    );
    let slow = std::thread::spawn(move || {
        let mut total = 0usize;
        let mut zeros = 0usize;
        let mut tail = Vec::new();
        let mut buf = vec![0u8; 64 << 10];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    zeros += buf[..n].iter().filter(|&&b| b == 0).count();
                    total += n;
                    tail.extend_from_slice(&buf[..n]);
                    let keep = tail.len().saturating_sub(4096);
                    tail.drain(..keep);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        (zeros, total, tail)
    });
    let out = common::wait_with_deadline(child, GUARD);
    let (zeros, total, tail) = slow.join().expect("the reader thread");
    (
        zeros,
        total,
        String::from_utf8_lossy(&tail).into_owned(),
        out.status.code(),
    )
}

/// With no time limit (no flag, or `--max-time 0`) a write still blocks until
/// the reader drains the pipe, and then delivers every byte.
#[test]
fn with_no_time_limit_a_write_waits_for_the_reader() {
    for flags in [&[][..], &["--max-time", "0"][..]] {
        let (mut reader, writer) = std::io::pipe().expect("a pipe for the child's stdout");
        let mut args = flags.to_vec();
        let program = format!("{BIG} string =");
        args.extend(["-e", program.as_str()]);
        let mut child = spawn(&args, writer.into(), Stdio::null());
        let guard = common::Watchdog::new(&child, GUARD);
        std::thread::sleep(Duration::from_millis(300));
        let early = child.try_wait().expect("try_wait");
        let drained = std::thread::spawn(move || {
            let mut all = Vec::new();
            let _ = reader.read_to_end(&mut all);
            all
        });
        drop(guard);
        let out = common::wait_with_deadline(child, GUARD);
        let all = drained.join().expect("the reader thread");
        assert!(early.is_none(), "{flags:?}: exited before the reader read");
        assert!(out.status.success(), "{flags:?}");
        assert_eq!(all.len(), BIG + 1, "{flags:?}");
    }
}

/// Run `pscat <flags> <args>` with stdout and stderr the same drained pipe
/// (`2>&1`), `stdin` fed to it, and return the merged bytes and the status.
fn merged(flags: &[&str], args: &[&str], stdin: &[u8]) -> (Vec<u8>, Option<i32>) {
    let (mut reader, writer) = std::io::pipe().expect("a pipe for the child's output");
    let err = writer.try_clone().expect("a second write end");
    let mut all_args = flags.to_vec();
    all_args.extend_from_slice(args);
    let mut child = Command::new(BIN)
        .args(&all_args)
        .stdin(Stdio::piped())
        .stdout(writer)
        .stderr(err)
        .spawn()
        .expect("spawn pscat");
    let drained = std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = reader.read_to_end(&mut all);
        all
    });
    common::feed_stdin(&mut child, stdin);
    let out = common::wait_with_deadline(child, GUARD);
    (
        drained.join().expect("the reader thread"),
        out.status.code(),
    )
}

/// Programs whose stdout and stderr bytes interleave in a way only std's
/// line buffering decides: the capacity (1024 bytes), a write that fills it
/// exactly, one that overflows it, a newline in the middle, every writer, an
/// error report, `quit`, `stop`, a caught error.
fn order_programs() -> Vec<String> {
    let mut p: Vec<String> = [
        // The cases Codex reported (#1465).
        "f 2000 string writestring e (B) writestring",
        "f (A) writestring 1 1 10000 { pop } for e (B) writestring",
        "f (A) writestring nosuchoperator",
        // std's LineWriter edges, pinned on the base binary.
        "f 1023 string writestring e (E) writestring",
        "f 1024 string writestring e (E) writestring",
        "f 1025 string writestring e (E) writestring",
        "f 1023 string writestring f 0 write e (E) writestring",
        "f 1023 string writestring f 0 write f 0 write e (E) writestring",
        "f 1022 string writestring f 0 write f 0 write e (E) writestring",
        "f 10 string writestring f (\\n) writestring f 5 string writestring e (E) writestring",
        "f 1000 string writestring f 100 string writestring e (E) writestring",
        "f (ab\\ncd) writestring e (E) writestring f (ef\\n) writestring e (F) writestring",
        // Every writer, each followed by a stderr byte.
        "(x) print e (E) writestring",
        "42 = e (E) writestring",
        "(abc) == e (E) writestring",
        "1 2 stack e (E) writestring",
        "1 2 pstack e (E) writestring",
        "f 65 write e (E) writestring",
        "f (ab) writehexstring e (E) writestring",
        "f (q) writestring f flushfile e (E) writestring",
        "f (q) writestring flush e (E) writestring",
        "(q) 0 printobject e (E) writestring",
        "f (q) writestring f (r) 0 writeobject e (E) writestring",
        // Ends: quit, stop, a caught and an uncaught error, handleerror.
        "f (A) writestring e (B) writestring quit",
        "f (A) writestring stop",
        "{ f (A) writestring nosuch } stopped pop e (B) writestring f (C) writestring",
        "{ nosuch } stopped pop f (A) writestring handleerror f (B) writestring",
    ]
    .iter()
    .map(|s| format!("{FILES}{s}"))
    .collect();
    // Long output with partial lines, across many slices.
    p.push(format!(
        "{FILES}1 1 3000 {{ dup = (x) print f 65 write e (.) writestring }} for (tail) print f 66 write"
    ));
    p
}

/// Under a limit that is not reached, stdout and stderr merged into one pipe
/// (`2>&1`) carry the same bytes in the same order as without a limit, for
/// `-e`, for a program file, and at the REPL prompt.
#[test]
fn a_timed_run_merges_stdout_and_stderr_as_an_unlimited_one_does() {
    let dir = common::scratch_dir("stdout-deadline-order");
    for (i, program) in order_programs().iter().enumerate() {
        let file = dir.join(format!("p{i}.ps"));
        std::fs::write(&file, program).expect("write the program");
        let file = file.to_str().expect("a UTF-8 path");
        let runs: [(&str, Vec<&str>, Vec<u8>); 3] = [
            ("-e", vec!["-e", program.as_str()], Vec::new()),
            ("file", vec!["--headless", file], Vec::new()),
            (
                "REPL",
                vec![],
                program.replace("} ", "}\n").replace(' ', "\n").into_bytes(),
            ),
        ];
        for (how, args, stdin) in runs {
            let plain = merged(&[], &args, &stdin);
            let timed = merged(&["--max-time", "60"], &args, &stdin);
            assert!(
                timed.0 == plain.0,
                "{how}: {program}\n timed: {:?}\n plain: {:?}",
                String::from_utf8_lossy(&timed.0),
                String::from_utf8_lossy(&plain.0)
            );
            assert_eq!(timed.1, plain.1, "{how}: exit status of {program}");
        }
    }
}

/// A program that mixes the writers: `=` lines, `print` with no newline,
/// single bytes through `%stdout`, `stack`, `flush`, and a last partial line
/// before an error.
const MIXED: &str = "/f (%stdout) (w) file def \
    1 1 20000 { dup = (x) print f 65 write ( ) print } for \
    1 1 3000 { f exch 256 mod write } for flush \
    1 2 3 stack pop pop pop \
    (tail) print f 66 write nosuchoperator";

/// What a run of [`MIXED`] writes to stdout as a pipe the test drains.
fn mixed_output(flags: &[&str]) -> Vec<u8> {
    let mut args = flags.to_vec();
    args.extend(["-e", MIXED]);
    let out = common::wait_with_deadline(spawn(&args, Stdio::piped(), Stdio::piped()), GUARD);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("undefined"), "{flags:?}: {stderr}");
    out.stdout
}

/// Under a time limit that is not reached, a drained stdout gets exactly what
/// an unlimited run writes, the unfinished last line included; to a stream
/// socket too.
#[test]
fn a_timed_run_writes_what_an_unlimited_one_does() {
    let plain = mixed_output(&[]);
    assert!(plain.len() > 200_000, "the output passes any pipe buffer");
    assert!(plain.ends_with(b"tailB"));
    assert_eq!(mixed_output(&["--max-time", "60"]), plain);

    let (mut ours, theirs) = UnixStream::pair().expect("a socket pair");
    let child = spawn(
        &["--max-time", "60", "-e", MIXED],
        Stdio::from(OwnedFd::from(theirs)),
        Stdio::piped(),
    );
    let drained = std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = ours.read_to_end(&mut all);
        all
    });
    let out = common::wait_with_deadline(child, GUARD);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(drained.join().expect("the reader thread"), plain);
}

/// Run pscat with `args` and stdout a pipe whose reader is closed before the
/// spawn, until `seen_closed` accepts the result (at most four tries).
///
/// Why more than once: on macOS std makes a pipe with `pipe()` and only then
/// sets close-on-exec, so a child another test spawns in between inherits
/// the read end and keeps it open while it runs. The child under test then
/// writes into a pipe that still has a reader, which looks like a lost
/// `EPIPE`. A real loss fails every try.
fn with_closed_stdout(
    args: &[&str],
    seen_closed: impl Fn(&std::process::Output) -> bool,
) -> std::process::Output {
    let mut last = None;
    for _ in 0..4 {
        let (reader, writer) = std::io::pipe().expect("a pipe for the child's stdout");
        drop(reader);
        let out = common::wait_with_deadline(spawn(args, writer.into(), Stdio::piped()), GUARD);
        if seen_closed(&out) {
            return out;
        }
        last = Some(out);
    }
    last.expect("at least one run")
}

/// A reader that went away is still the quiet SIGPIPE exit (#1059) under a
/// time limit: the timed write reports `EPIPE` as the plain one does. The
/// reader is closed before the spawn (`notes/1294-closed-stdout-tests.md`).
#[test]
fn a_closed_stdout_under_a_time_limit_ends_quietly() {
    for program in ["(x) print", "1048576 string ="] {
        let out = with_closed_stdout(&["--max-time", "30", "-e", program], |out| {
            out.status.code() == Some(141)
        });
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.is_empty(), "{program}: {stderr}");
        assert_eq!(
            out.status.code(),
            Some(141),
            "{program}: the SIGPIPE status"
        );
    }
}

/// A write that fails because the reader went away fails inside the
/// operator that wrote, so `stopped` catches it as `ioerror`, under a limit
/// as without one.
#[test]
fn stopped_catches_a_write_error_under_a_time_limit() {
    let program = format!(
        "{FILES}{{ f 2000 string writestring }} stopped \
         {{ e (caught) writestring }} {{ e (missed) writestring }} ifelse"
    );
    for flags in [&[][..], &["--max-time", "30"][..]] {
        let mut args = flags.to_vec();
        args.extend(["-e", program.as_str()]);
        let out = with_closed_stdout(&args, |out| out.stderr == b"caught");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(stderr, "caught", "{flags:?}");
    }
}

/// A flush that failed and was caught leaves its bytes in the line buffer, as
/// std keeps them, so the CLI's last flush fails again and the run ends with
/// the quiet SIGPIPE status: under a limit as without one (Codex round 2,
/// R1).
#[test]
fn a_caught_flush_failure_still_fails_the_final_flush() {
    let program = format!(
        "{FILES}f (A) writestring {{ f (\\n) writestring }} stopped \
         {{ e (caught) writestring }} if"
    );
    let mut seen = Vec::new();
    for flags in [&[][..], &["--max-time", "30"][..]] {
        let mut args = flags.to_vec();
        args.extend(["-e", program.as_str()]);
        let out = with_closed_stdout(&args, |out| out.status.code() == Some(141));
        seen.push((
            String::from_utf8_lossy(&out.stderr).into_owned(),
            out.status.code(),
        ));
    }
    assert_eq!(
        seen[0],
        ("caught".to_string(), Some(141)),
        "without a limit"
    );
    assert_eq!(seen[1], seen[0], "with --max-time 30");
}

/// Output a pipe can hold is still written in full when nobody reads until
/// the child exits: under the time limit as without it. (macOS starts a pipe
/// at 16 KiB and grows it to 64 KiB on a write that does not fit; the timed
/// path must let it grow, not stop at the first 16 KiB.)
#[test]
fn output_that_fits_the_pipe_is_written_in_full_under_a_time_limit() {
    let capacity = common::pipe_capacity();
    if !common::pipe_holds(capacity, common::NORMAL_PIPE) {
        return;
    }
    let len = capacity * 3 / 4;
    let lines = len / 6;
    for (program, expect) in [
        (format!("{len} string print"), len),
        (format!("1 1 {lines} {{ 10000 add = }} for"), lines * 6),
    ] {
        for flags in [&[][..], &["--max-time", "30"][..]] {
            let (mut reader, writer) = std::io::pipe().expect("a pipe for the child's stdout");
            let mut args = flags.to_vec();
            args.extend(["-e", program.as_str()]);
            let child = spawn(&args, writer.into(), Stdio::piped());
            let out = common::wait_with_deadline(child, GUARD);
            let mut held = Vec::new();
            reader.read_to_end(&mut held).expect("read the pipe");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{program} {flags:?}: {stderr}");
            assert_eq!(held.len(), expect, "{program} {flags:?}");
        }
    }
}

/// A write stopped while it waits on a full pipe is an operator error like
/// any other: the operand stack is restored. The pipe is full before the
/// child starts; 1024 bytes fill std's line buffer (no output yet, as without
/// a limit), and the next byte must flush it, so that `write` is the one
/// that waits and is stopped.
#[test]
fn a_stopped_write_restores_its_operands() {
    let (mut reader, mut writer) = std::io::pipe().expect("a pipe for the child's stdout");
    let prefilled = common::fill_pipe(&mut writer);
    if !common::pipe_holds(prefilled, common::NORMAL_PIPE) {
        return;
    }
    let program = format!("{FILES}f 1023 string writestring f 65 write 1 2 f 66 write");
    let child = spawn(
        &["--max-time", "0.3", "--pstack-on-error", "-e", &program],
        writer.into(),
        Stdio::piped(),
    );
    let out = common::wait_with_deadline(child, GUARD);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("limitexceeded (time); OffendingCommand: write"),
        "{stderr}"
    );
    assert!(
        stderr.contains("Operand stack (4): 1 2 -file- 66"),
        "{stderr}"
    );
    let mut held = Vec::new();
    reader.read_to_end(&mut held).expect("read the pipe");
    // Only the prefill: the flush was blocked from its first byte.
    assert_eq!(held.len(), prefilled, "the child's bytes got through");
}

/// A run that finishes with a partial line buffered and a pipe that is
/// nearly full but still takes it: no limit is reached and the line arrives,
/// as without a limit. (On Linux `poll` calls this pipe full: 15 full pages
/// and part of a 16th fill its slots, while its last page takes the byte.)
#[test]
fn a_nearly_full_pipe_at_the_end_of_a_run_still_takes_the_line() {
    let capacity = common::pipe_capacity();
    if !common::pipe_holds(capacity, common::NORMAL_PIPE) {
        return;
    }
    let prefill = capacity - 2000;
    for flags in [&[][..], &["--max-time", "0.3"][..]] {
        let (mut reader, mut writer) = std::io::pipe().expect("a pipe for the child's stdout");
        set_nonblocking(&writer, true);
        let page = vec![b'#'; 4096];
        let mut left = prefill;
        while left > 0 {
            let n = left.min(4096);
            writer.write_all(&page[..n]).expect("prefill");
            left -= n;
        }
        set_nonblocking(&writer, false);
        let mut args = flags.to_vec();
        let program = format!("{FILES}f (A) writestring");
        args.extend(["-e", program.as_str()]);
        let out = common::wait_with_deadline(spawn(&args, writer.into(), Stdio::piped()), GUARD);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{flags:?}: {stderr}");
        let mut held = Vec::new();
        reader.read_to_end(&mut held).expect("read the pipe");
        assert_eq!(held.len(), prefill + 1, "{flags:?}");
        assert_eq!(held.last(), Some(&b'A'), "{flags:?}");
    }
}

/// A run that ends with a partial line in std's buffer and a full pipe:
/// without a limit the process would wait at exit for a reader; under one the
/// run ends at its limit (the bytes that cannot be written are dropped), it
/// does not hang. Whether the program finished, or was stopped by the limit
/// at a slice's start or end with the line still buffered.
#[test]
fn a_full_pipe_at_the_end_of_a_run_does_not_outlast_the_limit() {
    for program in [
        "f (A) writestring",
        "f (A) writestring { } loop",
        "f (A) writestring { 1 pop } loop",
    ] {
        let (_reader, mut writer) = std::io::pipe().expect("a pipe for the child's stdout");
        if !common::pipe_holds(common::fill_pipe(&mut writer), common::NORMAL_PIPE) {
            return;
        }
        let child = spawn(
            &["--max-time", "0.3", "-e", &format!("{FILES}{program}")],
            writer.into(),
            Stdio::piped(),
        );
        let out = common::wait_with_deadline(child, GUARD);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("limitexceeded (time)"),
            "{program}: {stderr}"
        );
        assert_eq!(out.status.code(), Some(1), "{program}: {stderr}");
    }
}

/// The time a run that must stop at its limit may take past it here:
/// process start, the polling interval, the end-of-run grace and a loaded
/// machine. Far under the hang guard, so a hang is told from a slow stop.
const STOP_SLACK: Duration = Duration::from_secs(3);

/// Run `-e program` under `--max-time limit` with `stdout`, and return the
/// stderr, the exit code and how long the run took.
fn timed_run(limit: &str, program: &str, stdout: Stdio) -> (String, Option<i32>, Duration) {
    let started = std::time::Instant::now();
    let child = spawn(
        &["--max-time", limit, "-e", program],
        stdout,
        Stdio::piped(),
    );
    let out = common::wait_with_deadline(child, GUARD);
    (
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code(),
        started.elapsed(),
    )
}

/// A write far bigger than the pipe, stdout a pipe nobody reads: the run
/// ends at its limit. Not gated on the pipe's size: a Mac out of pipe memory
/// hands out pipes that hold 512 bytes while `fstat` says 16 KiB, and there
/// this is the regression test for #1694 (the write of the "free" 16 KiB
/// slept in the kernel past `--max-time`; reproduced on a Mac in that state).
/// On a normal pipe it pins the same stop.
#[test]
fn a_big_write_to_an_undrained_pipe_of_any_size_stops_at_max_time() {
    let capacity = common::pipe_capacity();
    let (_reader, writer) = std::io::pipe().expect("a pipe for the child's stdout");
    let (stderr, code, took) = timed_run("0.5", "100000 string =", writer.into());
    assert_stopped_by_time(
        &format!("a fresh pipe holding {capacity} bytes"),
        &stderr,
        code,
    );
    assert!(
        took < Duration::from_millis(500) + STOP_SLACK,
        "a fresh pipe holding {capacity} bytes: took {took:?}"
    );
}

/// A finished run with a partial line buffered and stdout a stream socket
/// filled to `EAGAIN`, blocking again, whose reader stays open and never
/// reads: the run ends at its limit with `limitexceeded (time)` and the line
/// dropped. It hung at 512fc628 (macOS: the room check called a full socket
/// roomy and the exit flush waited forever; #1465 confirmation round).
#[test]
fn a_full_socket_at_the_end_of_a_run_does_not_outlast_the_limit() {
    let (mut ours, theirs) = UnixStream::pair().expect("a socket pair");
    theirs.set_nonblocking(true).expect("non-blocking");
    let mut prefilled = 0;
    {
        let mut theirs = &theirs;
        for piece in [4096usize, 1] {
            let chunk = vec![b'#'; piece];
            while let Ok(k) = theirs.write(&chunk) {
                prefilled += k;
            }
        }
    }
    theirs.set_nonblocking(false).expect("blocking again");
    let (stderr, code, took) = timed_run(
        "0.2",
        &format!("{FILES}f (A) writestring"),
        Stdio::from(OwnedFd::from(theirs)),
    );
    assert_stopped_by_time("a full socket at the end", &stderr, code);
    assert!(took < STOP_SLACK, "took {took:?}");
    let mut held = Vec::new();
    ours.read_to_end(&mut held).expect("read the socket");
    assert_eq!(held.len(), prefilled, "the partial line was dropped");
    assert!(held.iter().all(|&b| b == b'#'));
}

/// A Linux pipe whose page slots are all in use, after a partial read of the
/// first page: `FIONREAD` is 100 bytes under the pipe's size, but no slot is
/// free and a one-byte write blocks. The run still ends at its limit with
/// the line dropped (512fc628 called it room, by code reading).
#[cfg(target_os = "linux")]
#[test]
fn a_partly_read_full_pipe_at_the_end_of_a_run_does_not_outlast_the_limit() {
    let (mut reader, mut writer) = std::io::pipe().expect("a pipe for the child's stdout");
    set_nonblocking(&writer, true);
    let page = vec![b'#'; 4096];
    let mut prefilled = 0;
    while let Ok(k) = writer.write(&page) {
        prefilled += k;
    }
    set_nonblocking(&writer, false);
    let mut first = [0u8; 100];
    reader.read_exact(&mut first).expect("a partial read");
    let (stderr, code, took) =
        timed_run("0.2", &format!("{FILES}f (A) writestring"), writer.into());
    assert_stopped_by_time("a partly read full pipe at the end", &stderr, code);
    assert!(took < STOP_SLACK, "took {took:?}");
    let mut held = Vec::new();
    reader.read_to_end(&mut held).expect("read the pipe");
    assert_eq!(held.len(), prefilled - 100, "the partial line was dropped");
    assert!(held.iter().all(|&b| b == b'#'));
}

/// A run stopped by its time limit with a partial line buffered still sends
/// it to a reader that takes it, as an unlimited run's exit flush does: the
/// send after the deadline gets the end-of-run grace, not nothing.
#[test]
fn a_run_stopped_at_its_limit_still_sends_its_last_line_to_a_drained_pipe() {
    for stdout in ["pipe", "socket"] {
        let (stdio, reader): (Stdio, Box<dyn Read + Send>) = if stdout == "pipe" {
            let (reader, writer) = std::io::pipe().expect("a pipe");
            (writer.into(), Box::new(reader))
        } else {
            let (ours, theirs) = UnixStream::pair().expect("a socket pair");
            (Stdio::from(OwnedFd::from(theirs)), Box::new(ours))
        };
        let drained = std::thread::spawn(move || {
            let mut reader = reader;
            let mut all = Vec::new();
            let _ = reader.read_to_end(&mut all);
            all
        });
        let (stderr, code, _) = timed_run(
            "0.2",
            &format!("{FILES}f (A) writestring {{ }} loop"),
            stdio,
        );
        assert_stopped_by_time(stdout, &stderr, code);
        assert_eq!(drained.join().expect("the reader"), b"A", "{stdout}");
    }
}

/// What the CLI writes to stderr after a run (`--profile`'s table, the error
/// report and `--pstack-on-error`, `--lint`'s verdict, `pscat: wrote FILE`,
/// `--progress`, a sweep frame's failure and its progress line) comes in the same place against a
/// run's last unflushed stdout bytes with a time limit as without one. The
/// tails are `writestring`s with no newline, so they sit in std's buffer
/// until the CLI flushes it (Codex, round 4 C1: with `--max-time` the tail
/// came before the profile table at 5be900ef).
#[test]
fn what_the_cli_prints_after_a_run_keeps_its_place_under_a_time_limit() {
    let dir = common::scratch_dir("stdout-deadline-after-run");
    let png = dir.join("out.png");
    let png = png.to_str().expect("a UTF-8 path");
    let sheet = dir.join("sheet.png");
    let sheet = sheet.to_str().expect("a UTF-8 path");
    let tail = format!("{FILES}f (TAIL) writestring");
    let failing = format!("{FILES}f (TAIL) writestring 1 2 nosuchoperator");
    let sweep_src = dir.join("sweep.ps");
    std::fs::write(
        &sweep_src,
        format!("{FILES}f (T) writestring N 2 eq {{ nosuchoperator }} if"),
    )
    .expect("write the sweep program");
    let sweep_src = sweep_src.to_str().expect("a UTF-8 path");
    let cases: Vec<Vec<&str>> = vec![
        vec!["--profile", "-e", &tail],
        vec!["--profile", "-e", &failing],
        vec!["--pstack-on-error", "-e", &failing],
        vec!["--lint", "-e", &tail],
        vec!["--png", png, "-e", &tail],
        vec!["--png", png, "-e", &failing],
        vec!["--progress", "--png", png, "-e", &tail],
        vec!["--sweep", "N=1,2,3", "--contact-sheet", sheet, sweep_src],
    ];
    for args in cases {
        let plain = merged(&[], &args, b"");
        let timed = merged(&["--max-time", "60"], &args, b"");
        assert!(
            timed.0 == plain.0,
            "{args:?}\n timed: {:?}\n plain: {:?}",
            String::from_utf8_lossy(&timed.0),
            String::from_utf8_lossy(&plain.0)
        );
        assert_eq!(timed.1, plain.1, "exit status of {args:?}");
    }
}

/// Stdout a pipe that already holds its fill, which the test starts reading
/// after `drain_after`: returns a stdout for the child and a thread that
/// gives back everything read.
fn pipe_drained_after(drain_after: Duration) -> (Stdio, usize, std::thread::JoinHandle<Vec<u8>>) {
    let (mut reader, mut writer) = std::io::pipe().expect("a pipe for the child's stdout");
    let prefilled = common::fill_pipe(&mut writer);
    let drained = std::thread::spawn(move || {
        std::thread::sleep(drain_after);
        let mut all = Vec::new();
        let _ = reader.read_to_end(&mut all);
        all
    });
    (writer.into(), prefilled, drained)
}

/// A sweep frame's stdout is the process's stdout. A frame that finishes
/// with a partial line its full pipe does not take within `--max-time` loses
/// it, and the run says so: `limitexceeded (time)` and exit 1, not a silent
/// success (Codex, round 4 C2). Within the limit the line arrives and the
/// sweep succeeds. Either way the sweep's own progress line on stdout
/// (`pscat: sweep: 1/1 seed=1`), a plain write the reader takes after a
/// second, follows.
#[test]
fn a_sweep_frames_stdout_is_held_to_the_limit_and_a_drop_is_reported() {
    if !common::pipes_hold(common::NORMAL_PIPE) {
        return;
    }
    let dir = common::scratch_dir("stdout-deadline-sweep");
    let src = dir.join("frame.ps");
    std::fs::write(&src, "(%stdout) (w) file (A) writestring").expect("write the program");
    let src = src.to_str().expect("a UTF-8 path");
    let sheet = dir.join("sheet.png");
    let sheet = sheet.to_str().expect("a UTF-8 path");
    for (limit, dropped) in [("0.2", true), ("5", false)] {
        let (stdout, prefilled, drained) = pipe_drained_after(Duration::from_secs(1));
        if !common::pipe_holds(prefilled, common::NORMAL_PIPE) {
            return;
        }
        let child = spawn(
            &[
                "--sweep-seed",
                "1",
                "--max-time",
                limit,
                "--contact-sheet",
                sheet,
                src,
            ],
            stdout,
            Stdio::piped(),
        );
        let out = common::wait_with_deadline(child, GUARD);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let held = drained.join().expect("the reader");
        assert!(held[..prefilled].iter().all(|&b| b == b'#'));
        let after = String::from_utf8_lossy(&held[prefilled..]);
        if dropped {
            assert_stopped_by_time("a sweep frame's dropped line", &stderr, out.status.code());
            assert_eq!(after, "pscat: sweep: 1/1 seed=1\n", "the line was dropped");
        } else {
            assert!(out.status.success(), "{limit}: {stderr}");
            assert_eq!(after, "Apscat: sweep: 1/1 seed=1\n", "{limit}");
        }
    }
}
