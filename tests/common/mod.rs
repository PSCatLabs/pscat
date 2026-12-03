//! Helpers shared by the integration tests: PDF inspection, scratch
//! paths, CPU-time budgets, skip rules (gs, poppler, pipe capacity).
#![allow(dead_code)] // each test crate that mounts this module uses a subset

/// The document as text with every page content stream inflated in
/// place (content streams are Flate-compressed, issue #244), so the
/// assertions below can read operators directly. Image XObjects (dict
/// has `/Subtype /Image`) are left compressed.
pub fn pdf_text(pdf: &[u8]) -> String {
    use flate2::read::ZlibDecoder;
    use std::io::Read as _;

    let find = |hay: &[u8], needle: &[u8], from: usize| {
        hay[from..]
            .windows(needle.len())
            .position(|w| w == needle)
            .map(|i| i + from)
    };
    let mut out: Vec<u8> = Vec::new();
    let mut at = 0;
    while let Some(s) = find(pdf, b"stream\n", at) {
        let body = s + b"stream\n".len();
        // Skip "endstream" matches: a real stream keyword follows ">>\n".
        let dict_start = pdf[..s].windows(2).rposition(|w| w == b"<<").unwrap_or(0);
        let dict = String::from_utf8_lossy(&pdf[dict_start..s]).into_owned();
        if !dict.ends_with(">>\n") || dict.contains("/Subtype /Image") {
            out.extend_from_slice(&pdf[at..body]);
            at = body;
            continue;
        }
        let len: usize = dict
            .split("/Length ")
            .nth(1)
            .and_then(|r| r.split_whitespace().next())
            .and_then(|n| n.parse().ok())
            .expect("stream /Length");
        out.extend_from_slice(&pdf[at..body]);
        let raw = &pdf[body..body + len];
        if dict.contains("/Filter /FlateDecode") {
            let mut inflated = Vec::new();
            ZlibDecoder::new(raw)
                .read_to_end(&mut inflated)
                .expect("content stream inflates");
            out.extend_from_slice(&inflated);
        } else {
            out.extend_from_slice(raw);
        }
        at = body + len;
    }
    out.extend_from_slice(&pdf[at..]);
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------
// Ghostscript (issue #985)
//
// Many tests compare pscat with a real Ghostscript. Without `gs` on PATH
// they used to skip with an `eprintln!`, which libtest hides for a passing
// test, so a CI log could not say whether the parity checks ran at all.
// Every such test now starts with
//
//     if !common::gs_available() { return; }
//
// and the rule lives here:
//   - `gs` runs: true. If `PSCAT_GS_LOG` names a file, `ran <suite>::<test>` is
//     appended to it (CI counts the lines).
//   - `gs` missing, `PSCAT_REQUIRE_GS` unset: false, after a `SKIPPED` line
//     written straight to stderr (not through `eprintln!`, so libtest's
//     capture cannot swallow it) and logged as `skipped <test>`.
//   - `gs` missing, `PSCAT_REQUIRE_GS` set (CI jobs that install gs):
//     panic, so a runner image that loses gs fails instead of passing
//     every parity test as a skip.
// ---------------------------------------------------------------------

/// What a test does about Ghostscript, as a pure decision (no logging, no
/// environment) so tests/gs_helper.rs can cover every case. `Ok(true)`:
/// run the gs check. `Ok(false)`: skip. `Err`: the requirement is on and
/// gs is missing.
pub fn gs_decision(have_gs: bool, require_gs: bool) -> Result<bool, &'static str> {
    match (have_gs, require_gs) {
        (true, _) => Ok(true),
        (false, false) => Ok(false),
        (false, true) => Err(
            "PSCAT_REQUIRE_GS is set but `gs` is not runnable; this test would have been \
             skipped. Install Ghostscript on this runner, or unset PSCAT_REQUIRE_GS.",
        ),
    }
}

/// The log key for one gs probe: `<suite>::<test>`, where the suite is the
/// test binary's name without cargo's `-<hash>` suffix (`clipsave-1a2b…`
/// is `clipsave`). Pure, so tests/gs_helper.rs can cover it.
pub fn gs_log_key(exe: Option<&std::path::Path>, test: &str) -> String {
    let stem = exe
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .unwrap_or("(unknown suite)");
    let suite = match stem.rsplit_once('-') {
        Some((name, hash)) if !hash.is_empty() && hash.chars().all(|c| c.is_ascii_hexdigit()) => {
            name
        }
        _ => stem,
    };
    format!("{suite}::{test}")
}

/// True when `gs` is on PATH and runs; the one skip rule for Ghostscript
/// tests (see the section comment above).
pub fn gs_available() -> bool {
    use std::io::Write as _;
    let have = std::process::Command::new("gs")
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|o| o.status.success());
    let require = std::env::var_os("PSCAT_REQUIRE_GS").is_some_and(|v| !v.is_empty() && v != "0");
    let thread = std::thread::current();
    let test = thread.name().unwrap_or("(unnamed test)");
    // libtest's thread name omits the test binary, and every binary appends
    // to the same log, so the key carries the suite too: four suites each
    // have a `ghostscript_prints_the_pinned_lines`.
    let key = gs_log_key(std::env::current_exe().ok().as_deref(), test);
    let log = |what: &str| {
        let file = std::env::var_os("PSCAT_GS_LOG").and_then(|path| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok()
        });
        if let Some(mut f) = file {
            // One write call, so parallel test binaries cannot interleave a line.
            let _ = f.write_all(format!("{what} {key}\n").as_bytes());
        }
    };
    match gs_decision(have, require) {
        Ok(true) => {
            log("ran");
            true
        }
        Ok(false) => {
            log("skipped");
            let _ = writeln!(std::io::stderr(), "SKIPPED (gs not installed): {test}");
            false
        }
        Err(why) => panic!("{test}: {why}"),
    }
}

// ---------------------------------------------------------------------
// poppler (issue #1206)
//
// `pdftotext` and `pdftoppm` read pscat's PDFs back in tests/pdf_text.rs. They
// skipped silently in CI, as gs once did, so the same rule applies:
//   - the tool runs: true, after a `ran` line on stderr.
//   - missing, `PSCAT_REQUIRE_POPPLER` unset: false, after a `SKIPPED` line.
//   - missing, `PSCAT_REQUIRE_POPPLER` set (the Linux `cross-platform` CI job
//     installs poppler-utils): panic, so a lost install fails the job.
// Both lines go straight to stderr, not through `eprintln!`, so libtest's
// capture cannot swallow them: a CI log shows which poppler tests ran.
// ---------------------------------------------------------------------

/// What a test does about a poppler tool, as a pure decision (as
/// `gs_decision`): `Ok(true)` run the check, `Ok(false)` skip, `Err` the
/// requirement is on and the tool is missing.
pub fn poppler_decision(have_tool: bool, require: bool) -> Result<bool, &'static str> {
    match (have_tool, require) {
        (true, _) => Ok(true),
        (false, false) => Ok(false),
        (false, true) => Err(
            "PSCAT_REQUIRE_POPPLER is set but the poppler tool is not runnable; this test \
             would have been skipped. Install poppler-utils on this runner, or unset \
             PSCAT_REQUIRE_POPPLER.",
        ),
    }
}

/// True when the poppler `tool` (`pdftotext`, `pdftoppm`) runs; the one skip
/// rule for poppler tests (see the section comment above).
pub fn poppler_available(tool: &str) -> bool {
    use std::io::Write as _;
    let have = std::process::Command::new(tool)
        .arg("-v")
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|o| o.status.success());
    let require =
        std::env::var_os("PSCAT_REQUIRE_POPPLER").is_some_and(|v| !v.is_empty() && v != "0");
    let thread = std::thread::current();
    let test = thread.name().unwrap_or("(unnamed test)");
    match poppler_decision(have, require) {
        Ok(true) => {
            let _ = writeln!(std::io::stderr(), "ran ({tool} found): {test}");
            true
        }
        Ok(false) => {
            let _ = writeln!(std::io::stderr(), "SKIPPED ({tool} not installed): {test}");
            false
        }
        Err(why) => panic!("{test}: {why} (tool: {tool})"),
    }
}

// ---------------------------------------------------------------------
// Pipe capacity (issue #1646)
//
// The stdout-deadline tests fill a pipe and expect a writer to stop at the
// limit with the pipe full. They assume the pipe holds what it normally does
// (64 KiB: a Linux pipe, a macOS pipe grown from 16 KiB). A Mac short of pipe
// memory (`kern.ipc.maxpipekva`) hands out pipes of 512 bytes that cannot grow,
// while `fstat` still says 16 KiB; no test written for a normal pipe can pass
// there, and one that waits on a write the kernel will not finish never ends.
// So a test measures what a fresh pipe holds first, with a non-blocking fill:
//   - capacity at least what the test needs: true, and the test runs.
//   - less, `PSCAT_REQUIRE_PIPE_TESTS` unset: false, after a `SKIPPED` line
//     written straight to stderr (as the gs rule above) naming the capacity.
//   - less, `PSCAT_REQUIRE_PIPE_TESTS` set (CI sets it): panic, so a runner
//     whose pipes are too small fails instead of skipping every pipe test.
// ---------------------------------------------------------------------

/// What a test does about a pipe's capacity, as a pure decision (as
/// `gs_decision`): `Ok(true)` run, `Ok(false)` skip, `Err` the requirement is on
/// and the pipe holds less than the test needs.
pub fn pipe_decision(capacity: usize, needed: usize, require: bool) -> Result<bool, String> {
    if capacity >= needed {
        Ok(true)
    } else if require {
        Err(format!(
            "PSCAT_REQUIRE_PIPE_TESTS is set but a fresh pipe holds {capacity} bytes and \
             this test needs {needed}; it would have been skipped. Run it on a machine \
             whose pipes have their usual size, or unset PSCAT_REQUIRE_PIPE_TESTS."
        ))
    } else {
        Ok(false)
    }
}

/// What a normal pipe holds: 64 KiB (16 pages on Linux, the size a macOS pipe
/// grows to). Most pipe tests need it whole: they fill a pipe and expect a
/// stopped write to find it full at its largest.
pub const NORMAL_PIPE: usize = 64 << 10;

/// How many bytes `writer`'s pipe takes before it refuses one, filled
/// non-blocking (pieces of a page, then single bytes, so a macOS pipe also
/// grows to its largest). The descriptor is blocking again afterwards, as a
/// child expects it.
#[cfg(unix)]
pub fn fill_pipe(writer: &mut std::io::PipeWriter) -> usize {
    use std::io::Write as _;
    use std::os::fd::AsRawFd as _;
    let fd = writer.as_raw_fd();
    let set = |on: bool| {
        // SAFETY: plain fcntl flag changes on a descriptor the caller owns.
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
    };
    set(true);
    let mut n = 0;
    for piece in [4096usize, 1] {
        let chunk = vec![b'#'; piece];
        while let Ok(k) = writer.write(&chunk) {
            n += k;
        }
    }
    set(false);
    n
}

/// How much a fresh pipe holds on this machine right now.
#[cfg(unix)]
pub fn pipe_capacity() -> usize {
    let (_reader, mut writer) = std::io::pipe().expect("a pipe");
    fill_pipe(&mut writer)
}

/// True when `capacity` (what a pipe the test measured holds) is at least
/// `needed`; the one skip rule for pipe-capacity tests (see the section comment
/// above).
#[cfg(unix)]
pub fn pipe_holds(capacity: usize, needed: usize) -> bool {
    use std::io::Write as _;
    let require =
        std::env::var_os("PSCAT_REQUIRE_PIPE_TESTS").is_some_and(|v| !v.is_empty() && v != "0");
    let thread = std::thread::current();
    let test = thread.name().unwrap_or("(unnamed test)");
    match pipe_decision(capacity, needed, require) {
        Ok(true) => true,
        Ok(false) => {
            let _ = writeln!(
                std::io::stderr(),
                "SKIPPED (a pipe holds {capacity} bytes here, the test needs {needed}): {test}"
            );
            false
        }
        Err(why) => panic!("{test}: {why}"),
    }
}

/// [`pipe_holds`] for a fresh pipe measured now: the test's first line.
#[cfg(unix)]
pub fn pipes_hold(needed: usize) -> bool {
    pipe_holds(pipe_capacity(), needed)
}

// ---------------------------------------------------------------------
// Scratch paths (issue #487)
//
// Agents run `cargo test` in several worktrees at once, and the tests
// of one binary run on parallel threads. A fixed temp path
// (`pscat_corpus_x.png`) is then clobbered or deleted by a neighbour.
// Every test that writes a file goes through `scratch_dir`, so no test
// names a shared path. `tests/scratch_paths.rs` enforces it.
// ---------------------------------------------------------------------

/// Write `bytes` to a piped child's stdin, then close it. A child that
/// rejects its arguments exits without reading stdin, so the write can
/// hit a closed pipe (`BrokenPipe`); that is the child's business, and the
/// caller still asserts on its exit status and stderr (issue #630). Any
/// other write error is a real failure.
pub fn feed_stdin(child: &mut std::process::Child, bytes: &[u8]) {
    use std::io::Write;
    let mut stdin = child.stdin.take().expect("child stdin is piped");
    if let Err(e) = stdin.write_all(bytes) {
        assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe, "write stdin: {e}");
    }
}

/// The chunk types of a PNG file, in order, after checking its signature
/// and every chunk's length (issue #982).
pub fn png_chunk_types(png: &[u8]) -> Vec<String> {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
    let mut types = Vec::new();
    let mut at = 8;
    while at < png.len() {
        let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        types.push(String::from_utf8(png[at + 4..at + 8].to_vec()).expect("ascii chunk type"));
        at += 12 + len;
    }
    assert_eq!(at, png.len(), "chunks fill the file");
    types
}

/// The `pHYs` chunk of a PNG as `(x pixels per unit, y pixels per unit,
/// unit)`, after checking there is exactly one, that it comes straight after
/// `IHDR` (so before `IDAT`) and that the file decodes (the decoder checks
/// every CRC). Panics when it is missing.
pub fn png_phys(png: &[u8]) -> (u32, u32, u8) {
    let types = png_chunk_types(png);
    assert_eq!(
        types.iter().filter(|t| *t == "pHYs").count(),
        1,
        "exactly one pHYs: {types:?}"
    );
    assert_eq!(&types[..2], ["IHDR", "pHYs"], "pHYs right after IHDR");
    tiny_skia::Pixmap::decode_png(png).expect("the PNG decodes, CRCs included");
    // IHDR is 13 data bytes: 8 + 12 + 13 = 33 is the start of pHYs.
    let data = &png[41..50];
    assert_eq!(&png[33..37], &9u32.to_be_bytes(), "pHYs length");
    (
        u32::from_be_bytes(data[..4].try_into().unwrap()),
        u32::from_be_bytes(data[4..8].try_into().unwrap()),
        data[8],
    )
}

/// A path as it can sit inside a PostScript string literal: `/` separators.
/// Windows temp paths contain `\`, which a PostScript string reads as an
/// escape (`\U`, `\t`, ...), and Windows accepts `/` everywhere (issue #601).
pub fn ps_path(p: &std::path::Path) -> String {
    p.to_str().expect("utf-8 path").replace('\\', "/")
}

/// `pscat-mcp` reads its limits from `PSCAT_MCP_*` variables (#756). A
/// developer's own settings must not change what a test sees, so every test
/// that starts the server strips whatever the parent process carries (#800).
/// A test that wants one sets it after this call.
pub fn without_mcp_env(cmd: &mut std::process::Command) -> &mut std::process::Command {
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("PSCAT_MCP_") {
            cmd.env_remove(name);
        }
    }
    cmd
}

/// Every scratch directory of one test process lives under
/// `<temp>/pscat-test-<pid>/`; the digits are what the sweep below reads.
const SCRATCH_PREFIX: &str = "pscat-test-";

/// Set to anything but `0` or the empty string to keep this process's
/// scratch directories for debugging (issue #1481): nothing is removed at
/// exit, and a `.keep` file in the directory tells every later sweep to
/// leave it alone, so it survives until you delete it by hand.
const KEEP_VAR: &str = "PSCAT_KEEP_TEST_TMP";

/// The directory the `pscat-test-<pid>` directories sit in.
fn scratch_base() -> std::path::PathBuf {
    let base = std::env::temp_dir();
    // Some harnesses point TMPDIR into target/, which is inside the
    // checkout; `identity_check.sh` refuses a scratch dir inside either tree.
    if base.starts_with(env!("CARGO_MANIFEST_DIR")) {
        return std::path::PathBuf::from("/tmp");
    }
    base
}

/// The pid that made the scratch root, and the root.
static ROOT: std::sync::OnceLock<(u32, std::path::PathBuf)> = std::sync::OnceLock::new();

/// This process's `pscat-test-<pid>` directory, with the pid that owns it.
/// Made on the first call; see `scratch_dir` for what happens to it.
fn scratch_root() -> &'static std::path::Path {
    let (_, root) = ROOT.get_or_init(|| {
        let pid = std::process::id();
        let root = scratch_base().join(format!("{SCRATCH_PREFIX}{pid}"));
        // What an earlier process with this pid left (pids are reused, and
        // `tag-0` would otherwise open onto its files). Nobody else can
        // hold the directory: a live process owns its pid.
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("create scratch root");
        let keep = std::env::var_os(KEEP_VAR).is_some_and(|v| !v.is_empty() && v != "0");
        if keep {
            let _ = std::fs::write(root.join(".keep"), b"");
        } else {
            arm_cleanup();
        }
        (pid, root)
    });
    root
}

/// Remove the scratch root when the process ends and sweep stale ones of
/// other processes (unix; see `scratch_dir`).
#[cfg(unix)]
fn arm_cleanup() {
    // `atexit` runs when the test harness ends the process, after the last
    // test thread has finished (a `Drop` in a `static` never runs). A process
    // that is killed leaves its directory for the sweep in the next one.
    extern "C" fn remove_at_exit() {
        // Never panic here (it would abort the exit). Only the process that
        // made the directory removes it, not a `fork`ed child that calls
        // `exit`.
        if let Some((owner, root)) = ROOT.get()
            && *owner == std::process::id()
        {
            let _ = std::fs::remove_dir_all(root);
        }
    }
    // SAFETY: registers a plain function; no state is passed.
    unsafe { libc::atexit(remove_at_exit) };
    // Off the test thread: some tests measure their own CPU time.
    let base = scratch_base();
    let _ = std::thread::Builder::new()
        .name("scratch-sweep".into())
        .spawn(move || {
            sweep_stale_scratch(&base, SWEEP_MIN_AGE, SWEEP_MAX_ATTEMPTS, &process_is_alive)
        });
}

/// Windows has no `libc` here, so a Windows process leaves its directory
/// behind and nothing is swept; CI runners there are fresh machines, and a
/// developer machine can delete `pscat-test-*` by hand.
#[cfg(not(unix))]
fn arm_cleanup() {}

/// A directory this old, whose process is gone, is stale.
#[cfg(unix)]
const SWEEP_MIN_AGE: std::time::Duration = std::time::Duration::from_secs(3600);

/// One sweep removes at most this many directories (counting failures), so
/// a backlog of thousands is cleared over several test runs, not by one.
#[cfg(unix)]
const SWEEP_MAX_ATTEMPTS: usize = 200;

/// Does a process with this id exist? Only "no such process" says no;
/// anything else (a process of another user, an id that is not a plain pid)
/// says yes, so the sweep leaves that directory alone.
#[cfg(unix)]
pub fn process_is_alive(pid: u32) -> bool {
    let Ok(pid) = i32::try_from(pid) else {
        return true;
    };
    if pid <= 0 {
        return true; // 0 and negatives address process groups, not a process
    }
    // SAFETY: signal 0 sends nothing; it only checks the process exists.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// The pid in a directory named exactly `pscat-test-<digits>`, else `None`.
#[cfg(unix)]
fn scratch_dir_pid(name: &str) -> Option<u32> {
    let digits = name.strip_prefix(SCRATCH_PREFIX)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Remove the `pscat-test-<pid>` directories directly under `base` that an
/// earlier test process left behind (issue #1481); returns how many it
/// removed. It touches only a real directory (never a symlink or a file)
/// named `pscat-test-` and digits, whose pid `pid_alive` says is gone, that
/// was last changed at least `min_age` ago and holds no `.keep` file, and it
/// stops after `max_attempts` removals (failures count: parallel test
/// processes sweep the same directories, so a `NotFound` is normal). Errors
/// are ignored.
#[cfg(unix)]
pub fn sweep_stale_scratch(
    base: &std::path::Path,
    min_age: std::time::Duration,
    max_attempts: usize,
    pid_alive: &dyn Fn(u32) -> bool,
) -> usize {
    let Ok(entries) = std::fs::read_dir(base) else {
        return 0;
    };
    let (mut attempts, mut removed) = (0, 0);
    // The temp dir of a busy machine can hold thousands of entries.
    for entry in entries.take(100_000).flatten() {
        if attempts >= max_attempts {
            break;
        }
        let Some(pid) = entry.file_name().to_str().and_then(scratch_dir_pid) else {
            continue;
        };
        let path = entry.path();
        // `symlink_metadata`: a symlink named like a scratch dir is not a
        // directory here, so it (and what it points at) stays.
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_dir() || pid == std::process::id() || pid_alive(pid) {
            continue;
        }
        let old = meta
            .modified()
            .ok()
            // A modification time slightly in the future is age zero.
            .map(|m| m.elapsed().unwrap_or_default())
            .is_some_and(|age| age >= min_age);
        if !old || std::fs::symlink_metadata(path.join(".keep")).is_ok() {
            continue;
        }
        attempts += 1;
        // Does not follow symlinks inside, and a swap to a symlink at this
        // path removes the link, not its target.
        if std::fs::remove_dir_all(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// A new, already created directory that no other call shares, in this
/// process or any other: `<temp>/pscat-test-<pid>/<tag>-<n>`. `tag` only
/// helps a human reading the temp dir; put a file under it with
/// `.join(name)`.
///
/// The directory is there for the life of the process (a child a test
/// spawns can read it), and a unix process removes all of its directories
/// when it exits (issue #1481). The first call also sweeps stale
/// `pscat-test-<pid>` directories whose process is gone, on a background
/// thread (`sweep_stale_scratch`). `PSCAT_KEEP_TEST_TMP=1` keeps this
/// process's directories for debugging. A test that writes tens of MiB
/// should delete its own directory when it is done with it.
pub fn scratch_dir(tag: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = scratch_root().join(format!("{tag}-{n}"));
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

// ---------------------------------------------------------------------
// CPU-time budgets (issue #329)
//
// A render-budget or "this guard must not walk the path first" test
// measures CPU time of the test's own thread, never wall time. Wall time
// includes every moment the scheduler gave the core to someone else, so
// with several agents running gates on one machine (or a shared CI
// runner) a 1 s render read 2 s and the test went red for no reason.
//
// Thread CPU time, not process CPU time: cargo runs the tests of one
// file in parallel threads of one process, so `RUSAGE_SELF` would count
// the neighbours. The interpreter is single-threaded and the tests build
// and run it on the test thread, so the thread clock is exactly the work
// under test.
// ---------------------------------------------------------------------

use std::time::Duration;

/// CPU time this thread has consumed so far (user + system).
#[cfg(unix)]
pub fn thread_cpu_time() -> Duration {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid out-pointer; CLOCK_THREAD_CPUTIME_ID is
    // supported on Linux and macOS (10.12+).
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    assert_eq!(rc, 0, "clock_gettime(CLOCK_THREAD_CPUTIME_ID) failed");
    Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
}

/// Fallback where there is no per-thread CPU clock: wall time. Only the
/// unix runners (Linux, macOS) gate merges.
#[cfg(not(unix))]
pub fn thread_cpu_time() -> Duration {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

/// Runs `f` once and returns its value with the CPU time it used.
pub fn cpu_time_of<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let t0 = thread_cpu_time();
    let value = f();
    (value, thread_cpu_time().saturating_sub(t0))
}

/// The least CPU time `f` used over `tries` runs. One slow run (a noisy
/// neighbour, a page fault storm) costs nothing; a real slowdown shows in
/// every run. For a growth ratio between two sizes, which is profile- and
/// machine-neutral, unlike `within_cpu_budget`'s absolute figure.
pub fn best_cpu_time_of<T>(tries: usize, mut f: impl FnMut() -> T) -> Duration {
    assert!(tries >= 1);
    (0..tries)
        .map(|_| cpu_time_of(&mut f).1)
        .min()
        .expect("at least one try")
}

/// How many times slower an unoptimised build is allowed to be than the
/// optimised one the absolute budgets are written for (issue #886).
///
/// The budgets are stated for `--profile ci` (optimised, 0.25-0.7 s of
/// CPU for a render the 2 s DRYMEDIA cap covers). A plain dev-profile
/// `cargo test` runs the same PostScript 11-18x slower (the typewriter strip up to
/// 35x on a loaded machine), measured on the four CPU-budget tests that used to fail there, so the unscaled budgets failed
/// deterministically, not just under load. Dev builds get the budget
/// times this factor: the render still runs and the check still bites on
/// a catastrophic regression (a quadratic walk, a lost early exit), it
/// just no longer asserts a figure that only holds when optimised.
pub const UNOPTIMISED_BUDGET_FACTOR: u32 = 20;

/// True when this test binary was built without optimisation, that is the
/// dev profile (`target/debug/`): `cargo test` with no `--profile`.
///
/// `cfg!(debug_assertions)` cannot tell: `[profile.ci]` turns debug
/// assertions on while staying optimised. The build profile is the
/// directory the test executable lives in, `target/<profile>/deps/`
/// (with a `<triple>/` level before it when cross-compiling). Only the
/// directory named `debug` counts as unoptimised; `release`, `ci`, any
/// custom profile, and a path that cannot be read all stay strict.
pub fn unoptimised_build() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| {
            let profile_dir = exe.parent()?.parent()?;
            Some(profile_dir.file_name()? == "debug")
        })
        .unwrap_or(false)
}

/// The factor an absolute budget or deadline is stretched by in this build.
fn profile_factor() -> u32 {
    if unoptimised_build() {
        UNOPTIMISED_BUDGET_FACTOR
    } else {
        1
    }
}

/// `PSCAT_TEST_BUDGET_SCALE` multiplies every CPU budget in the suite
/// (default 1). Set it far below 1 (for example `0.001`) to confirm a
/// budget test still fails when the budget is wrong: the negative check
/// the timing-test guidance asks for.
pub fn scale_budget(budget: Duration) -> Duration {
    match std::env::var("PSCAT_TEST_BUDGET_SCALE")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
    {
        Some(k) if k.is_finite() && k >= 0.0 => budget.mul_f64(k),
        _ => budget,
    }
}

/// Best-of-`tries` CPU-time budget check. Runs `f` (which must rebuild
/// any state it mutates, and may assert on its own result) up to `tries`
/// times, stops at the first run under the (scaled) budget, and panics
/// unless the best run was under it. A slow outlier costs a retry; a real
/// regression is slow every time. Prints the per-try times so drift shows
/// before it fails. Returns the value of the fastest run.
///
/// `budget` is an absolute figure stated for the optimised `ci` profile; an
/// unoptimised build gets `UNOPTIMISED_BUDGET_FACTOR` times as much (issue
/// #886). `PSCAT_TEST_BUDGET_SCALE` multiplies on top, so the negative check
/// still fails in either profile. (`scale_budget` alone is for a bound
/// relative to a same-run baseline, which is profile-neutral.)
pub fn within_cpu_budget<T>(what: &str, budget: Duration, tries: usize, f: impl FnMut() -> T) -> T {
    within_exact_cpu_budget(what, budget * profile_factor(), tries, f)
}

/// `within_cpu_budget` without the build-profile factor: `budget` is used
/// as given (still times `PSCAT_TEST_BUDGET_SCALE`). For testing the
/// helper's own mechanics; a render budget belongs in `within_cpu_budget`.
pub fn within_exact_cpu_budget<T>(
    what: &str,
    budget: Duration,
    tries: usize,
    mut f: impl FnMut() -> T,
) -> T {
    assert!(tries >= 1);
    let budget = scale_budget(budget);
    let mut best: Option<(T, Duration)> = None;
    let mut seen = Vec::new();
    for _ in 0..tries {
        let (value, cpu) = cpu_time_of(&mut f);
        seen.push(format!("{:.3}s", cpu.as_secs_f64()));
        if best.as_ref().is_none_or(|(_, b)| cpu < *b) {
            best = Some((value, cpu));
        }
        if cpu < budget {
            break;
        }
    }
    let (value, cpu) = best.expect("at least one try");
    eprintln!(
        "{what}: cpu {:.3}s of {:.3}s budget (tries: {})",
        cpu.as_secs_f64(),
        budget.as_secs_f64(),
        seen.join(", ")
    );
    assert!(
        cpu < budget,
        "{what}: best CPU time over {} tries was {cpu:?}, over the {budget:?} budget",
        seen.len()
    );
    value
}

// ---------------------------------------------------------------------
// Child-process deadlines (issue #841)
//
// A test that spawns pscat / pscat-mcp must never wait on it without a
// deadline: a child that does not exit (a regression in the limits, or a
// test written before the feature exists) blocks `wait_with_output()`
// forever, and if the runner is interrupted the orphan keeps spinning
// (one ran for 2.8 days). Every spawn in the suite goes through here.
//
// * `Command` extension methods stand in for `output()` / `status()`:
//   `output_deadline()` / `status_deadline()` use `default_deadline()` (60 s, or
//   `PSCAT_TEST_DEADLINE_SECS`), the `*_within(d)` forms take a per-call
//   deadline. They return `io::Result` like std (a spawn error is still an
//   `Err`); a deadline is a panic, after the child has been killed.
// * `wait_with_deadline(child, d)` is the same for a child the test spawned
//   itself (and fed with `feed_stdin`).
// * `Watchdog` guards a long-lived, interactive child (the MCP server).
//
// On the deadline the child's descendants are killed too (pscat-mcp runs
// every render in a pscat child of its own), found by parent pid with
// `pgrep -P`, never by a name pattern. The child stays in the test run's
// process group on purpose: a Ctrl-C of `cargo test` still reaches it.
// std only, plus `libc` (already a dev-dependency) for the descendant kill.
// Windows: the descendant kill and `Watchdog` are no-ops there (the child
// itself is still killed by `output_*`/`status_*`/`wait_*`); only the unix
// runners (Linux, macOS) gate merges.
// ---------------------------------------------------------------------

use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::Instant;

/// Default deadline for one child (`DEFAULT_DEADLINE`, 60 s, x3 unoptimised).
/// Generous: it exists to stop a hang, not to time a render, and a loaded
/// machine (several gates at once) is slow.
/// `PSCAT_TEST_DEADLINE_SECS` overrides it for every call that does not
/// pass its own.
pub fn default_deadline() -> Duration {
    std::env::var("PSCAT_TEST_DEADLINE_SECS")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s > 0.0)
        .map(Duration::from_secs_f64)
        .unwrap_or(DEFAULT_DEADLINE * if unoptimised_build() { 3 } else { 1 })
}

/// The deadline of a call that passes none, in an optimised build. An
/// unoptimised build gets three times as much: its child pscat is 11-18x
/// slower, and several gates at once on one machine stretch wall time
/// further (issue #886).
/// An explicit `PSCAT_TEST_DEADLINE_SECS` is taken as given.
const DEFAULT_DEADLINE: Duration = Duration::from_secs(60);

/// `pid` and every process below it, found with `pgrep -P` (a no-op where
/// there is no pgrep). Parent pids only, so no other run's process matches.
#[cfg(unix)]
fn descendants(pid: u32) -> Vec<u32> {
    let mut found = Vec::new();
    let mut todo = vec![pid];
    while let Some(p) = todo.pop() {
        let Ok(out) = Command::new("pgrep").args(["-P", &p.to_string()]).output() else {
            break;
        };
        for kid in String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .filter_map(|s| s.parse::<u32>().ok())
        {
            found.push(kid);
            todo.push(kid);
        }
    }
    found
}

/// SIGKILL `pid` and its descendants (the descendants are listed first:
/// once the parent dies they are re-parented and can no longer be found).
#[cfg(unix)]
fn kill_tree(pid: u32) {
    let kids = descendants(pid);
    for p in std::iter::once(pid).chain(kids) {
        // SAFETY: plain signal send to a pid we spawned or found below it.
        unsafe { libc::kill(p as libc::pid_t, libc::SIGKILL) };
    }
}

#[cfg(not(unix))]
fn kill_tree(_pid: u32) {}

#[cfg(not(unix))]
fn descendants(_pid: u32) -> Vec<u32> {
    Vec::new()
}

/// SIGKILL these pids (a snapshot of a child's descendants).
#[cfg(unix)]
fn kill_pids(pids: &[u32]) {
    for &p in pids {
        // SAFETY: plain signal send; the pids were descendants moments ago.
        unsafe { libc::kill(p as libc::pid_t, libc::SIGKILL) };
    }
}

#[cfg(not(unix))]
fn kill_pids(_pids: &[u32]) {}

fn describe(cmd: &str) -> String {
    let one_line = cmd.replace('\n', "\\n");
    if one_line.chars().count() > 300 {
        let head: String = one_line.chars().take(300).collect();
        format!("{head}...")
    } else {
        one_line
    }
}

/// Kill `child` (and what it spawned), reap it, and fail the test.
fn kill_and_panic(child: &mut Child, what: &str, deadline: Duration) -> ! {
    kill_tree(child.id());
    let _ = child.kill();
    let _ = child.wait();
    panic!(
        "child still running after its {deadline:?} deadline, killed: {}",
        describe(what)
    );
}

/// Poll `try_wait` until the child exits or `deadline` passes. The sleep
/// grows with the elapsed time (1 ms up to 25 ms), so a short run is
/// noticed within about a millisecond and a long one costs little.
///
/// Returns the status and the descendants last seen alive (a snapshot taken
/// from 200 ms on, then once a second, so a quick child pays nothing): once
/// the child has exited its own children are re-parented and can no longer
/// be found, but a descendant that outlives it can still hold its pipes.
fn poll_exit(child: &mut Child, what: &str, deadline: Duration) -> (ExitStatus, Vec<u32>) {
    let start = Instant::now();
    let mut seen = Vec::new();
    let mut next_snapshot = Duration::from_millis(200);
    loop {
        if let Some(status) = child.try_wait().expect("try_wait") {
            return (status, seen);
        }
        let elapsed = start.elapsed();
        if elapsed >= deadline {
            kill_and_panic(child, what, deadline);
        }
        if elapsed >= next_snapshot {
            seen = descendants(child.id());
            next_snapshot = elapsed + Duration::from_secs(1);
        }
        let nap = (elapsed / 10).clamp(Duration::from_millis(1), Duration::from_millis(25));
        std::thread::sleep(nap.min(deadline - elapsed));
    }
}

/// Drain a pipe on its own thread so a full pipe can never stall the child.
fn drain<R: std::io::Read + Send + 'static>(pipe: Option<R>) -> std::sync::mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.read_to_end(&mut buf);
        }
        let _ = tx.send(buf);
    });
    rx
}

/// How long a pipe may stay open, after the child has exited, while a
/// descendant of the child that was seen alive could be the one holding it.
/// It is a verdict on a named suspect, not a clock on the machine: with no
/// such descendant there is no window at all (see `collect`).
const HELD_BY_DESCENDANT_GRACE: Duration = Duration::from_secs(2);

/// Is `pid` a live process? (A pid that cannot be signalled for want of
/// permission is alive.) Always false where there is no `kill`.
#[cfg(unix)]
fn pid_alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the pid exists.
    let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
    r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(not(unix))]
fn pid_alive(_pid: u32) -> bool {
    false
}

/// Collect a drained pipe once it reaches EOF, or `None` if it is held open
/// by a descendant that outlived the child (#1335).
///
/// When the child has exited, EOF is certain unless some other process still
/// holds the write end, and then it comes as soon as that process lets go (or
/// as soon as the drain thread gets a turn, which on a starved machine can be
/// seconds). So there is no fixed window: the wait ends at EOF. It is cut
/// short in two cases only. A descendant seen alive before the child exited is
/// still alive `HELD_BY_DESCENDANT_GRACE` after the child exited: that is the
/// runaway this check exists for. Or the whole `limit` (the test's hang guard,
/// as for the child itself) passes. The short polling interval below is not a
/// deadline; it only decides how soon those two checks run.
pub fn collect(
    rx: &std::sync::mpsc::Receiver<Vec<u8>>,
    suspects: &[u32],
    limit: Duration,
) -> Option<Vec<u8>> {
    use std::sync::mpsc::RecvTimeoutError;
    let start = Instant::now();
    let mut suspect_since: Option<Instant> = None;
    loop {
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(bytes) => return Some(bytes),
            // The drain thread ended without sending (it panicked): lost output
            // is a failure, not an empty pipe.
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if start.elapsed() >= limit {
            return None;
        }
        if suspects.iter().any(|&p| pid_alive(p)) {
            if suspect_since.get_or_insert_with(Instant::now).elapsed() >= HELD_BY_DESCENDANT_GRACE
            {
                return None;
            }
        } else {
            suspect_since = None;
        }
    }
}

/// `Child::wait_with_output` with a deadline. `child` must have been spawned
/// with whatever stdout/stderr it should have; piped ones are read on
/// threads while the child runs. A piped stdin still in `child.stdin` is
/// closed first (feed it with `feed_stdin` beforehand, which takes it).
/// Panics, after killing the child, when it has not exited by `deadline`.
pub fn wait_with_deadline(mut child: Child, deadline: Duration) -> Output {
    wait_with_deadline_named(&mut child, "(spawned by the test)", deadline)
}

/// `wait_with_deadline(child, default_deadline())`.
pub fn wait_output(child: Child) -> Output {
    wait_with_deadline(child, default_deadline())
}

fn wait_with_deadline_named(child: &mut Child, what: &str, deadline: Duration) -> Output {
    drop(child.stdin.take());
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let (status, descendants) = poll_exit(child, what, deadline);
    // One budget for both pipes: the hang guard, counted from the exit.
    let end = Instant::now() + deadline;
    let left = || end.saturating_duration_since(Instant::now());
    // `and_then`: stderr is only waited for once stdout came back, so a
    // runaway costs one suspect window, not one per pipe.
    match collect(&out, &descendants, left())
        .and_then(|stdout| Some((stdout, collect(&err, &descendants, left())?)))
    {
        Some((stdout, stderr)) => Output {
            status,
            stdout,
            stderr,
        },
        _ => {
            // A descendant of the child holds its stdout/stderr open: the
            // child exited, but the run is not over. Do not report success
            // with lost output and a runaway left behind.
            kill_pids(&descendants);
            panic!(
                "output pipes still open after the child exited, held by a descendant \
                 or by nothing that exited in time (descendants seen and killed: \
                 {descendants:?}): {}",
                describe(what)
            );
        }
    }
}

/// Drop-in replacements for `Command::output` / `status` that cannot hang.
pub trait CommandDeadline {
    /// Like `output()` (stdin null, stdout and stderr captured), killed after
    /// `deadline`.
    fn output_within(&mut self, deadline: Duration) -> std::io::Result<Output>;
    /// `output_within(default_deadline())`.
    fn output_deadline(&mut self) -> std::io::Result<Output> {
        self.output_within(default_deadline())
    }
    /// Like `output_within`, with `input` written to the child's stdin (on a
    /// thread, then closed). A child that exits without reading it is fine.
    fn output_with_input_within(
        &mut self,
        input: &[u8],
        deadline: Duration,
    ) -> std::io::Result<Output>;
    /// `output_with_input_within(input, default_deadline())`.
    fn output_with_input(&mut self, input: &[u8]) -> std::io::Result<Output> {
        self.output_with_input_within(input, default_deadline())
    }
    /// Like `status()` (stdio as configured, inherited by default), killed
    /// after `deadline`.
    fn status_within(&mut self, deadline: Duration) -> std::io::Result<ExitStatus>;
    /// `status_within(default_deadline())`.
    fn status_deadline(&mut self) -> std::io::Result<ExitStatus> {
        self.status_within(default_deadline())
    }
}

impl CommandDeadline for Command {
    fn output_within(&mut self, deadline: Duration) -> std::io::Result<Output> {
        let what = format!("{self:?}");
        self.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = self.spawn()?;
        Ok(wait_with_deadline_named(&mut child, &what, deadline))
    }

    fn output_with_input_within(
        &mut self,
        input: &[u8],
        deadline: Duration,
    ) -> std::io::Result<Output> {
        let what = format!("{self:?}");
        self.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = self.spawn()?;
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let input = input.to_vec();
        // On a thread: a child that fills its stdout pipe before it has read
        // all of a large input must not deadlock against this write. A child
        // that exits early closes the pipe (BrokenPipe), which is its
        // business: the caller asserts on status and stderr (issue #630).
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = stdin.write_all(&input);
        });
        Ok(wait_with_deadline_named(&mut child, &what, deadline))
    }

    fn status_within(&mut self, deadline: Duration) -> std::io::Result<ExitStatus> {
        let what = format!("{self:?}");
        let mut child = self.spawn()?;
        Ok(poll_exit(&mut child, &what, deadline).0)
    }
}

/// A deadline for a child the test talks to while it runs (the MCP server,
/// whose replies are read with a blocking `read_line`). When `deadline`
/// passes before the guard is dropped, the child and its descendants are
/// killed: the test's pipe reads then see EOF and it fails instead of
/// hanging. Keep the guard in the struct that owns the child and drop it
/// before reaping the child (so a reaped pid is never signalled).
pub struct Watchdog {
    cancel: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watchdog {
    pub fn new(child: &Child, deadline: Duration) -> Watchdog {
        let (cancel, rx) = std::sync::mpsc::channel::<()>();
        let pid = child.id();
        let thread = std::thread::spawn(move || {
            if rx.recv_timeout(deadline) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                eprintln!("watchdog: child {pid} still running after {deadline:?}, killing it");
                kill_tree(pid);
            }
        });
        Watchdog {
            cancel: Some(cancel),
            thread: Some(thread),
        }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        drop(self.cancel.take()); // wakes the thread at once
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The version string the binaries print (build.rs, issue #839): Cargo's
/// version, then for a build from a git checkout that is not a release tag
/// `+<7 hex digits>`, `-dirty` if tracked files were edited, or `+dirty` on a
/// tag with edits. Returns it after checking that shape.
#[allow(dead_code)] // each test crate compiles this module; not all call it
pub fn built_version() -> &'static str {
    let version = env!("PSCAT_VERSION");
    let rest = version
        .strip_prefix(env!("CARGO_PKG_VERSION"))
        .unwrap_or_else(|| panic!("{version:?} must start with the Cargo version"));
    let ok = match rest.strip_prefix('+') {
        None => rest.is_empty(),
        Some("dirty") => true,
        Some(meta) => {
            let sha = meta.strip_suffix("-dirty").unwrap_or(meta);
            sha.len() == 7 && sha.bytes().all(|b| b.is_ascii_hexdigit())
        }
    };
    assert!(ok, "unexpected build metadata in version {version:?}");
    version
}

/// Type 1 charstring encryption (key 4330), with the usual four
/// leading bytes, as hex.
pub fn t1_hex(plain: &[u8]) -> String {
    let mut r: u16 = 4330;
    let mut out = String::new();
    for &p in [0u8; 4].iter().chain(plain) {
        let c = p ^ (r >> 8) as u8;
        r = (u16::from(c).wrapping_add(r))
            .wrapping_mul(52845)
            .wrapping_add(22719);
        out.push_str(&format!("{c:02x}"));
    }
    out
}

/// A Type 1 font `/T1Probe` whose Subrs are `subr0` (encrypted, then
/// `pad` bytes of anything) and `others` more `other_len`-byte strings,
/// and whose glyph `A` calls subr 0 `calls` times, set as the font; then
/// the program `show`.
pub fn type1_probe(
    pad: usize,
    others: usize,
    other_len: usize,
    calls: usize,
    show: &str,
) -> String {
    let subr0 = t1_hex(&[11]);
    let mut glyph = vec![139, 248, 136, 13]; // 0 500 hsbw
    for _ in 0..calls {
        glyph.extend([139, 10]); // 0 callsubr
    }
    glyph.push(14); // endchar
    format!(
        "/s0 {len} string def s0 0 <{subr0}> putinterval \
         /T1Probe 10 dict dup begin /FontType 1 def /PaintType 0 def \
         /FontMatrix [0.001 0 0 0.001 0 0] def /FontBBox [0 0 1000 1000] def \
         /Encoding 256 array 0 1 255 {{ 1 index exch /.notdef put }} for dup 65 /A put def \
         /Private 3 dict dup begin /lenIV 4 def \
           /Subrs [ s0 {others} {{ {other_len} string }} repeat ] def end def \
         /CharStrings 2 dict dup begin /.notdef <{notdef}> def /A <{glyph}> def end def \
         end definefont pop /T1Probe findfont 12 scalefont setfont 10 10 moveto \
         {show}",
        len = 5 + pad,
        notdef = t1_hex(&[139, 248, 136, 13, 14]),
        glyph = t1_hex(&glyph),
    )
}
