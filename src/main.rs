use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pscat::gfx::{self, PageSizeSource};
use pscat::repl::LineBuffer;
use pscat::spool::Watcher;
use pscat::window::{WindowOptions, run_interactive, run_spool_with_limits, run_windowed};
use pscat::{Interp, Limits, PsError};

// Counts live heap bytes so `--max-memory` can be enforced (issue #604). A
// thread-local add per allocation or free, folded into one shared count
// every 64 KiB (#844).
#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

// `println!` and `print!` for this binary and the modules below it (macros
// are in scope for every `mod` declared after them): the std ones panic when
// stdout's reader has gone, so `pscat --capabilities | head -c 5` died with
// a panic message (#1059). These end the process quietly instead, as the
// Unix tools do (`stdout_text`).
macro_rules! println {
    () => { $crate::stdout_text(format_args!("\n")) };
    ($($arg:tt)*) => {
        $crate::stdout_text(format_args!("{}\n", format_args!($($arg)*)))
    };
}
macro_rules! print {
    ($($arg:tt)*) => { $crate::stdout_text(format_args!($($arg)*)) };
}

// The MCP server, shared with the pscat-mcp binary (#569).
#[path = "mcp_server.rs"]
mod mcp_server;
mod subcmd;
// `--bands N` (#736).
mod bands;

/// The exit status of a process whose stdout reader went away: 128 + SIGPIPE,
/// what a shell reports for a tool that `SIGPIPE` killed, so `set -o pipefail`
/// sees the same as with any other Unix tool.
const EXIT_STDOUT_CLOSED: u8 = 141;

/// The exit status after pscat panicked inside an interpreter (#1560): what
/// a Rust program that panics on its main thread exits with.
const EXIT_PANIC: u8 = 101;

/// The hook the CLI's panic tests use (#1582): with the environment variable
/// `PSCAT_TEST_PANIC_OPERATOR` set, a build with debug assertions (a debug
/// build, or `--profile ci`, never a release one) has an operator,
/// `__testpanic`, that panics on purpose, so a test can drive the real
/// binary through a contained panic. No other build has it, and without the
/// variable no build does, so it changes no render.
#[cfg(debug_assertions)]
fn register_test_panic_operator(interp: &mut Interp) {
    if env::var_os("PSCAT_TEST_PANIC_OPERATOR").is_some() {
        let _ = interp.register_operator("__testpanic", |_| panic!("test panic (#1582)"));
    }
}

/// Whether this process has contained a panic in an interpreter (#1560),
/// the condition `main` exits 101 for. A run that panicked writes no PNG,
/// SVG, PDF, `--text-json` or `--profile-json PATH` file (#1582, #1668): a page the panic cut short looks
/// like a render, and a script that checks only for the file would take it
/// for one. A program's own error is different: its partial canvas is kept
/// on purpose, as a picture of where it died.
fn panicked() -> bool {
    pscat::contained_panics() > 0
}

/// Set once a `println!`/`print!` of this binary found its reader gone.
static STDOUT_CLOSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A run found the reader of stdout gone: `main` will exit with
/// [`EXIT_STDOUT_CLOSED`].
fn note_stdout_closed() {
    STDOUT_CLOSED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether a write of this binary has found the reader of stdout gone.
fn stdout_is_closed() -> bool {
    STDOUT_CLOSED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Flush stdout, noting a reader that has gone like [`stdout_text`].
fn flush_stdout() {
    // A timed run's held-back stdout first (#1457); its failure is this
    // flush's, as it would be from std's buffer.
    if let Err(e) = pscat::hand_over_stdout().and_then(|()| io::stdout().flush())
        && e.kind() == io::ErrorKind::BrokenPipe
    {
        note_stdout_closed();
    }
}

/// End the process after `--help`, `--version`, `--fonts` or `--capabilities`
/// printed: success, or [`EXIT_STDOUT_CLOSED`] if the reader went away.
fn exit_after_printing() -> ! {
    let closed = STDOUT_CLOSED.load(std::sync::atomic::Ordering::Relaxed);
    std::process::exit(if closed {
        i32::from(EXIT_STDOUT_CLOSED)
    } else {
        0
    });
}

/// What `println!`/`print!` write (see the macros above). Rust ignores
/// `SIGPIPE`, so a write to a closed pipe fails with `EPIPE` instead of
/// killing us, and the std macros turn that into a panic. Here it is
/// remembered and the text dropped, and `main` ends with
/// [`EXIT_STDOUT_CLOSED`] once the run is over: not at the first failed
/// write, because the paths that follow (flushing the files a program left
/// open, writing the page) still have to happen. Any other write error is a
/// real failure and panics as the std macros do.
fn stdout_text(args: std::fmt::Arguments<'_>) {
    use std::sync::atomic::Ordering::Relaxed;
    if STDOUT_CLOSED.load(Relaxed) {
        return;
    }
    // Program stdout a timed run held back comes before the CLI's own
    // (#1457), as it does without a limit, and a failure to send it fails
    // this write, as std's buffered bytes would.
    if let Err(e) = pscat::hand_over_stdout().and_then(|()| io::stdout().lock().write_fmt(args)) {
        if e.kind() != io::ErrorKind::BrokenPipe {
            panic!("failed printing to stdout: {e}");
        }
        note_stdout_closed();
    }
}

/// Interpreter steps per rendered frame in the windowed modes. Named
/// so `--selftest`'s runs-alone check can tell "the user asked for a
/// speed" from the default it would silently ignore.
const DEFAULT_STEPS_PER_FRAME: usize = 100;

struct Options {
    file: Option<PathBuf>,
    eval: Option<String>,
    headless: bool,
    png: Option<PathBuf>,
    steps_per_frame: usize,
    page: (u32, u32),
    /// `--bbox` (#921): take the page from the `%%BoundingBox` of any file,
    /// not only an EPSF one.
    bbox: bool,
    /// The default user-space point at the page's lower-left corner: a
    /// bounding box's lower-left, else `(0, 0)`.
    page_origin: (f32, f32),
    /// Where `page` came from: `--page`, a bounding box, or the default.
    page_source: PageSizeSource,
    /// `--max-pixels N` (#909): the most device pixels the page may have,
    /// the first one and any the program's `setpagedevice` asks for.
    max_pixels: Option<u64>,
    /// Device resolution; 72 means one pixel per point.
    dpi: f32,
    /// Write the page(s) as SVG (implies headless).
    svg: Option<PathBuf>,
    /// Write the document as PDF (implies headless).
    pdf: Option<PathBuf>,
    /// Print the operand stack after an error (REPL and headless).
    pstack_on_error: bool,
    /// Watch a directory and render whatever lands there (Stage 10).
    spool: Option<PathBuf>,
    /// Screen raster output like a mono laser printer (Stage 10).
    halftone: bool,
    /// Transparent page background instead of opaque white (issue #146).
    transparent: bool,
    /// `--svg-text`: standard-font text as SVG `<text>` (#1119).
    svg_text: bool,
    /// `--meta KEY=VALUE` (#1071): entries added to what each written file
    /// says about where it came from (a PNG `iTXt` chunk, an SVG `<metadata>`
    /// child, a PDF Info entry), on top of the default `pscat X.Y.Z`.
    meta: pscat::Metadata,
    /// `--no-meta` (#1071): write none of it, not even `pscat X.Y.Z`.
    no_meta: bool,
    /// `--pdf-text`: text as PDF text objects in embedded fonts (#1193),
    /// the default since #1026; kept so scripts that name it still run.
    pdf_text: bool,
    /// `--text-as-paths`: every PDF glyph as its outline (#1026).
    text_as_paths: bool,
    /// The windowed REPL: type PostScript, watch it draw (Stage 8's
    /// last sliver).
    interactive: bool,
    /// Self-check/lint mode (issue #17): print diagnostics for common
    /// silent-failure mistakes after a headless run.
    lint: bool,
    /// Make `--lint`'s findings fatal instead of advisory (issue #95,
    /// Phase A mechanism 2). Always implies `lint`, so every place
    /// that refuses `--lint` refuses this too without naming it
    /// separately.
    lint_strict: bool,
    /// Run a library's `%%SelfTest` blocks and exit (issue #95, Phase
    /// A mechanism 1).
    selftest: Option<PathBuf>,
    /// Print a file's `%%SelfTest` block names and exit — parser-backed
    /// discovery for `scripts/selftest.sh`.
    selftest_list: Option<PathBuf>,
    /// Every option flag actually seen on the command line.
    ///
    /// The self-test modes run alone, and checking that by comparing
    /// each option against its default silently accepted an explicitly
    /// passed default (`--page 612x792`, `--dpi 72`) — accepted and
    /// ignored, the same silent-no-op class this feature exists to
    /// close (Codex review, round 7). Recording what was *supplied*
    /// also means a flag added later is refused by default rather than
    /// quietly ignored until someone notices.
    seen_flags: Vec<String>,
    /// Reseed with each value in turn, once per sweep frame (issue
    /// #21): overrides every `srand` call transparently, so it works
    /// on found art unmodified.
    sweep_seed: Option<Vec<i64>>,
    /// Predefine `/NAME <value> def` in userdict before each sweep
    /// frame (issue #21): opt-in, the source must look `/NAME` up
    /// itself (e.g. `/NAME where { pop NAME } { 0 } ifelse`).
    sweep_param: Option<(String, Vec<SweepValue>)>,
    /// Composite every sweep frame into one grid PNG.
    contact_sheet: Option<PathBuf>,
    /// Explicit (cols, rows) for --contact-sheet; default is a
    /// square-ish grid sized to the sweep count.
    grid: Option<(u32, u32)>,
    /// `--max-steps`, `--max-time`, `--max-memory` (issue #604): none by
    /// default, so a bare run is unlimited exactly as before.
    limits: Limits,
    /// `--clock fixed:MS` (#1566): `realtime` and `usertime` both read this
    /// many milliseconds. `None` is the wall clock. A plain integer, not a
    /// `ClockSource` (which holds an `Rc`), so the options cross threads.
    clock_fixed: Option<i64>,
    /// `--cmyk formula|ink` (#1717): how DeviceCMYK becomes RGB.
    cmyk: pscat::cmyk::CmykModel,
    /// `--call NAME` (#1564): after the program has run, run its procedure
    /// `NAME` as one job of the `/redraw` convention (its `/init` first).
    call: Option<String>,
    /// `--define NAME=VALUE`, repeatable (#1564): the inputs `--call` sets.
    /// Plain data, not `host::Value` (which holds an `Rc`), so the options
    /// cross threads.
    defines: Vec<(String, InputValue)>,
    /// `--hit X,Y`, repeatable (#1565): device points whose hit regions are
    /// printed after the run (and after `--call`).
    hits: Vec<(f64, f64)>,
    /// `--text-json FILE` (#1563): after the run (and `--call`), write the
    /// text the page drew, with device boxes, to FILE as JSON (#1652: with
    /// each page's text too).
    text_json: Option<PathBuf>,
    /// `--allow-write DIR`, repeatable (issue #740): the directories a
    /// program may write files in. None by default.
    allow_write: Vec<PathBuf>,
    /// `--max-write-bytes N` (issue #762): the most bytes a program may write
    /// to disk files. `None` when not given, which is `DEFAULT_MAX_WRITE_BYTES`
    /// if `--allow-write` is; `Some(None)` is `0`, no cap.
    max_write_bytes: Option<Option<u64>>,
    /// `--read-root DIR` (repeatable) and `--confine-reads` (issue #763):
    /// `Some` confines the program's reads to these directories (none: only
    /// the embedded `lib/`). `None` by default, so reads stay open.
    read_roots: Option<Vec<PathBuf>>,
    /// `--progress` (issue #741): a headless run prints
    /// `pscat: progress pages=N` to stderr each time a page is finished,
    /// which is how pscat-mcp's `render_status` counts pages.
    progress: bool,
    /// `--exit-with-parent PID` (issue #741, Unix): exit as soon as PID is
    /// no longer this process's parent, so a pscat-mcp server that is
    /// killed leaves no render running behind it. The parent names itself
    /// because it can die before this process first looks.
    exit_with_parent: Option<u32>,
    /// `--bands N` (issue #736): render the PNG on N threads, as horizontal
    /// bands taken from a work queue (#844), and stitch them (`bands.rs`).
    bands: Option<u32>,
    /// `--band-rows R` (issue #844): the height of each queued band in
    /// device rows, instead of `bands.rs`'s default split.
    band_rows: Option<u32>,
    /// `--profile` (issue #737): a headless run reports, on stderr, each
    /// named procedure's call count and inclusive and exclusive time.
    profile: bool,
    /// `--profile-top N`: rows to show (default 20; 0 = all).
    profile_top: Option<usize>,
    /// `--profile-json`: the same report as one line of JSON (implies
    /// `--profile`).
    profile_json: bool,
    /// `--profile-json PATH`: write that JSON to PATH (through the write
    /// roots) instead of stderr.
    profile_json_path: Option<String>,
    /// `--profile-graph`: also report caller -> callee edges (implies
    /// `--profile`).
    profile_graph: bool,
    /// `--profile-ops`: also time each built-in operator (implies
    /// `--profile`).
    profile_ops: bool,
}

impl Options {
    /// The defaults a bare `pscat` run starts from. The `handwrite`, `typewrite`
    /// and `photo-etch` subcommands (`subcmd/`) start from the same place.
    fn new() -> Self {
        Options {
            file: None,
            eval: None,
            headless: false,
            png: None,
            steps_per_frame: DEFAULT_STEPS_PER_FRAME,
            page: gfx::DEFAULT_PAGE,
            bbox: false,
            page_origin: (0.0, 0.0),
            page_source: PageSizeSource::Default,
            max_pixels: None,
            dpi: 72.0,
            svg: None,
            pdf: None,
            pstack_on_error: false,
            spool: None,
            halftone: false,
            transparent: false,
            svg_text: false,
            meta: pscat::Metadata::default(),
            no_meta: false,
            pdf_text: false,
            text_as_paths: false,
            interactive: false,
            lint: false,
            lint_strict: false,
            selftest: None,
            selftest_list: None,
            seen_flags: Vec::new(),
            sweep_seed: None,
            sweep_param: None,
            contact_sheet: None,
            grid: None,
            limits: Limits::none(),
            clock_fixed: None,
            cmyk: pscat::cmyk::CmykModel::Formula,
            call: None,
            defines: Vec::new(),
            hits: Vec::new(),
            text_json: None,
            allow_write: Vec::new(),
            max_write_bytes: None,
            read_roots: None,
            progress: false,
            exit_with_parent: None,
            bands: None,
            band_rows: None,
            profile: false,
            profile_top: None,
            profile_json: false,
            profile_json_path: None,
            profile_graph: false,
            profile_ops: false,
        }
    }

    /// Take the page from `source`'s bounding box unless `--page` set it
    /// (#921): an EPSF file's box always, any file's with `--bbox`. A box
    /// that cannot be used is a warning, and the page stays as it was.
    fn resolve_page(&mut self, source: &[u8]) {
        if self.page_source == PageSizeSource::Explicit {
            return;
        }
        // A text-only run (`--headless` with no output file) draws no page.
        let draws =
            !self.headless || self.png.is_some() || self.svg.is_some() || self.pdf.is_some();
        if draws
            && !self.bbox
            && let Some(ignored) = pscat::bbox::ignored_box(source)
            && (ignored.width, ignored.height) != self.page
        {
            // The documented rule, said out loud: a half-blank page is
            // easy to take for a bug in the art (#1036).
            eprintln!(
                "pscat: note: %%BoundingBox {}x{} ignored (not EPSF); pass --bbox or --page",
                ignored.width, ignored.height
            );
        }
        match pscat::bbox::page_box(source, self.bbox) {
            Ok(Some(found)) => {
                self.page = (found.width, found.height);
                self.page_origin = (found.llx, found.lly);
                self.page_source = PageSizeSource::BoundingBox;
            }
            Ok(None) => {}
            Err(why) => eprintln!(
                "pscat: warning: ignoring the bounding box ({why}); using a {}x{} page",
                self.page.0, self.page.1
            ),
        }
    }

    /// What every file this run writes records about where it came from
    /// (#1071): `--no-meta` for nothing, else `pscat X.Y.Z` and any `--meta`.
    fn metadata(&self) -> pscat::Metadata {
        if self.no_meta {
            pscat::Metadata::none()
        } else {
            self.meta.clone()
        }
    }

    /// Device pixels per point at `--dpi`: the scale every canvas of this
    /// run is made at, and what the PNG's `pHYs` chunk records (#982).
    fn scale(&self) -> f32 {
        self.dpi / 72.0
    }

    /// A fresh interpreter on this run's page: its size at `--dpi`, the
    /// bounding box's origin, where the size came from, and the
    /// `--max-pixels` cap for any page `setpagedevice` makes (#909). An
    /// error when the page is too large at this dpi or over the cap.
    fn new_interp(&self) -> Result<Interp, String> {
        let (w, h) = self.page;
        let scale = self.scale();
        self.check_pixel_cap()?;
        let mut interp = Interp::with_page_scaled(w, h, scale)
            .ok_or_else(|| format!("unusable page size {w}x{h}"))?;
        // A timed run's buffered stdout leaves at this binary's own flushes
        // (`stdout_text`, `flush_stdout`), as std's buffer does, not when a
        // sweep frame's or band worker's interpreter is dropped (#1457).
        interp.leave_stdout_to_process();
        let gfx = interp.gfx_mut();
        gfx.set_page_origin(self.page_origin.0, self.page_origin.1);
        gfx.set_page_size_source(self.page_source);
        interp.set_max_page_pixels(self.max_pixels);
        // Every interpreter a run builds (plain, sweep frame, band) comes
        // through here, so `--clock fixed:N` holds for all of them.
        if let Some(ms) = self.clock_fixed {
            interp.set_clock_source(pscat::host::ClockSource::fixed(ms));
        }
        interp.gfx_mut().set_cmyk_model(self.cmyk);
        if self.lint {
            interp.trace_operator_shadows();
            interp.trace_stack_leaks();
            interp.trace_utf8_text();
        }
        #[cfg(debug_assertions)]
        register_test_panic_operator(&mut interp);
        // `currentfilename` (#1056) answers with the file as given; `-e`
        // wins over a file argument, `-` is stdin, which has no name, and an
        // `--interactive` file is a prelude whose name would otherwise
        // answer for every line typed after it.
        if self.eval.is_none()
            && !self.interactive
            && let Some(path) = self.file.as_deref().filter(|p| !is_stdin(p))
        {
            // The interpreter keeps a file's name as text, so a name that
            // is not UTF-8 reads with replacement characters in
            // `currentfilename`; the file itself is opened by its bytes.
            interp.set_main_file_name(Some(&path.to_string_lossy()));
        }
        Ok(interp)
    }

    /// `--max-pixels` against the first page, before any canvas (an
    /// interpreter or a sizing probe) is made: `with_page_scaled`'s
    /// rounding, as the MCP server repeats it.
    fn check_pixel_cap(&self) -> Result<(), String> {
        let Some(max) = self.max_pixels else {
            return Ok(());
        };
        let scale = self.dpi / 72.0;
        let px = |pt: u32| ((pt as f32 * scale).round() as u64).max(1);
        let (pw, ph) = (px(self.page.0), px(self.page.1));
        if pw.saturating_mul(ph) > max {
            return Err(pscat::limits::pixel_cap_message(pw, ph, max));
        }
        Ok(())
    }

    /// Put `--max-steps`/`--max-time`/`--max-memory`, `--allow-write` and
    /// `--read-root` on a fresh interpreter.
    fn apply_limits(&self, interp: &mut Interp) -> Result<(), String> {
        // `set_limits` refuses only when the tracking allocator is missing,
        // and this binary declares it.
        interp
            .set_limits(self.limits)
            .expect("pscat installs the tracking allocator");
        if let Some(dirs) = &self.read_roots {
            interp
                .set_read_roots(dirs)
                .map_err(|e| format!("--read-root: {e}"))?;
        }
        self.apply_write_policy(interp)
    }

    /// `--allow-write` and `--max-write-bytes` on a fresh interpreter. Each
    /// `--bands` band calls it too, then hands every band one shared count.
    fn apply_write_policy(&self, interp: &mut Interp) -> Result<(), String> {
        interp
            .set_write_roots(&self.allow_write)
            .map_err(|e| format!("--allow-write: {e}"))?;
        // A program allowed to write gets a byte cap unless it was lifted
        // with `--max-write-bytes 0` (issue #762).
        if !self.allow_write.is_empty() || self.max_write_bytes.is_some() {
            interp.set_max_write_bytes(
                self.max_write_bytes
                    .unwrap_or(Some(DEFAULT_MAX_WRITE_BYTES)),
            );
        }
        Ok(())
    }
}

/// The self-test modes take a file of their own and produce no page,
/// so pairing them with anything else would silently ignore one of the
/// two. Checked against the flags actually *supplied* rather than
/// against each option's resulting value, so an explicitly passed
/// default is refused too (Codex review, round 7).
fn runs_alone(mode: &str, options: &Options) -> Result<(), String> {
    if options.file.is_some() {
        return Err(format!(
            "{mode} runs alone (no file argument or other mode flags)"
        ));
    }
    let extra: Vec<&str> = options
        .seen_flags
        .iter()
        .map(String::as_str)
        .filter(|f| *f != mode)
        .collect();
    if extra.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{mode} runs alone (no file argument or other mode flags); got {}",
            extra.join(" ")
        ))
    }
}

/// `--max-write-bytes`'s default when `--allow-write` is given (issue #762):
/// 1 GiB, as the memory cap `Limits::untrusted` uses. Large enough for any
/// gallery piece's output, small enough that a runaway loop does not fill a
/// disk before the time it is allowed runs out.
const DEFAULT_MAX_WRITE_BYTES: u64 = 1 << 30;

/// A byte count: digits with an optional `k`, `m` or `g` (binary
/// multiples, any case). `None` for anything else or an overflow.
fn parse_byte_count(s: &str) -> Option<u64> {
    let (digits, shift) = match s.as_bytes().last()?.to_ascii_lowercase() {
        b'k' => (&s[..s.len() - 1], 10),
        b'm' => (&s[..s.len() - 1], 20),
        b'g' => (&s[..s.len() - 1], 30),
        _ => (s, 0),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()?.checked_mul(1 << shift)
}

fn main() -> ExitCode {
    let code = run_cli();
    // Short text without a newline is still buffered here, and Rust's own
    // flush at exit would lose the failure; find it now.
    flush_stdout();
    // A panic inside an interpreter came back as an error (#1560), which
    // the run reported; the process still exits as the crash it is, so a
    // script cannot mistake a pscat bug for a program's error.
    if pscat::contained_panics() > 0 {
        return ExitCode::from(EXIT_PANIC);
    }
    if STDOUT_CLOSED.load(std::sync::atomic::Ordering::Relaxed) {
        return ExitCode::from(EXIT_STDOUT_CLOSED);
    }
    // A run that finished under `--max-time` with a partial line its stdout
    // did not take within the limit: the line was dropped where it would
    // have been flushed, after everything else, so the limit is reported
    // here (#1457).
    if pscat::stdout_dropped_at_limit() {
        eprintln!(
            "pscat: limitexceeded (time): the program's last stdout bytes were not taken \
             within --max-time and were dropped"
        );
        return ExitCode::FAILURE;
    }
    code
}

fn run_cli() -> ExitCode {
    // `pscat fonts ...` is its own small CLI (src/fontpacks/cli.rs).
    let argv: Vec<OsString> = env::args_os().skip(1).collect();
    if argv.first().is_some_and(|a| a == "fonts") {
        return match text_args(&argv[1..]) {
            Ok(rest) => pscat::fontpacks::cli::main(&rest),
            Err(e) => usage_failure("fonts", e),
        };
    }
    // `pscat mcp ...` is pscat-mcp: the MCP Registry's cargo entry runs the
    // crate's own binary, `pscat`, so the server answers here too (#569).
    if argv.first().is_some_and(|a| a == "mcp") {
        return match text_args(&argv[1..]) {
            Ok(rest) => mcp_server::run(rest.into_iter()),
            Err(e) => usage_failure("mcp", e),
        };
    }
    // `pscat handwrite|typewrite|photo-etch|chalk ...`: self-contained subcommands
    // with their own options (subcmd/); everything else is the flag CLI.
    if let Some(code) = subcmd::dispatch(&argv) {
        return code;
    }
    let mut options = match parse_args(argv) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("pscat: {}", e.msg);
            print_usage();
            return ExitCode::from(e.code);
        }
    };
    if let Some(parent) = options.exit_with_parent {
        exit_with_parent(parent);
    }

    if let Some(path) = &options.selftest_list {
        if let Err(msg) = runs_alone("--selftest-list", &options) {
            eprintln!("pscat: {msg}");
            return ExitCode::FAILURE;
        }
        // Deliberately quiet and exit-0 even for a file with no blocks:
        // this answers "which files have blocks", where none is a
        // legitimate answer. `--selftest` on an explicitly named file
        // is the opposite — there, no blocks is a failure.
        return match pscat::selftest::list_blocks(std::path::Path::new(path)) {
            Ok(names) => {
                for name in names {
                    println!("{name}");
                }
                ExitCode::SUCCESS
            }
            Err(msg) => {
                eprintln!("pscat: selftest: {msg}");
                ExitCode::FAILURE
            }
        };
    }

    if let Some(path) = &options.selftest {
        if let Err(msg) = runs_alone("--selftest", &options) {
            eprintln!("pscat: {msg}");
            return ExitCode::FAILURE;
        }
        return run_selftest(std::path::Path::new(path));
    }

    if options.svg_text && options.svg.is_none() {
        eprintln!("pscat: --svg-text needs --svg output");
        return ExitCode::FAILURE;
    }
    if (options.no_meta || !options.meta.entries().is_empty())
        && options.png.is_none()
        && options.svg.is_none()
        && options.pdf.is_none()
        && options.contact_sheet.is_none()
    {
        eprintln!("pscat: --meta and --no-meta need --png, --svg or --pdf output");
        return ExitCode::FAILURE;
    }
    if options.pdf_text && options.pdf.is_none() {
        eprintln!("pscat: --pdf-text needs --pdf output");
        return ExitCode::FAILURE;
    }
    if options.text_as_paths && options.pdf.is_none() {
        eprintln!("pscat: --text-as-paths needs --pdf output");
        return ExitCode::FAILURE;
    }
    if options.pdf_text && options.text_as_paths {
        eprintln!("pscat: --pdf-text and --text-as-paths contradict each other; give one");
        return ExitCode::FAILURE;
    }

    if options.transparent {
        // The window shows an opaque canvas, and --halftone screens the
        // raster by luminance (transparent black would screen as ink);
        // refuse rather than misrender silently.
        if options.halftone || options.spool.is_some() || options.interactive {
            eprintln!("pscat: --transparent doesn't combine with --halftone/--spool/--interactive");
            return ExitCode::FAILURE;
        }
        if options.png.is_none()
            && options.svg.is_none()
            && options.pdf.is_none()
            && options.contact_sheet.is_none()
        {
            eprintln!("pscat: --transparent needs --png, --svg, --pdf or --contact-sheet output");
            return ExitCode::FAILURE;
        }
    }

    if let Err(msg) = check_profile_options(&options) {
        eprintln!("pscat: {msg}");
        return ExitCode::FAILURE;
    }
    // `--bbox` only chooses a page, and `--page` always wins (#921); a
    // window or spool run has no single file to take a box from.
    if options.bbox
        && (options.page_source == PageSizeSource::Explicit
            || options.spool.is_some()
            || options.interactive)
    {
        eprintln!("pscat: --bbox doesn't combine with --page/--spool/--interactive");
        return ExitCode::FAILURE;
    }
    // A spool job's interpreter is made by the window, which has no clock
    // setting to pass it.
    if options.clock_fixed.is_some() && options.spool.is_some() {
        eprintln!("pscat: --clock doesn't combine with --spool");
        return ExitCode::FAILURE;
    }
    // Nor a CMYK model: a spooled job chooses one with `UseFastColor`.
    if options.cmyk != pscat::cmyk::CmykModel::Formula && options.spool.is_some() {
        eprintln!("pscat: --cmyk doesn't combine with --spool");
        return ExitCode::FAILURE;
    }
    if let Err(msg) = check_call_options(&options) {
        eprintln!("pscat: {msg}");
        return ExitCode::FAILURE;
    }
    if let Err(msg) = check_hit_options(&options) {
        eprintln!("pscat: {msg}");
        return ExitCode::FAILURE;
    }
    // A spool job's canvas is made per job by the window; it takes no cap.
    if options.max_pixels.is_some() && options.spool.is_some() {
        eprintln!("pscat: --max-pixels doesn't combine with --spool");
        return ExitCode::FAILURE;
    }
    if options.bbox && options.file.is_none() && options.eval.is_none() {
        eprintln!("pscat: --bbox needs a file, - or -e");
        return ExitCode::FAILURE;
    }

    if let Some(threads) = options.bands {
        return bands::run(&mut options, threads);
    }
    if options.band_rows.is_some() {
        eprintln!("pscat: --band-rows needs --bands");
        return ExitCode::FAILURE;
    }

    if options.sweep_seed.is_some() || options.sweep_param.is_some() {
        if options.sweep_seed.is_some() && options.sweep_param.is_some() {
            eprintln!(
                "pscat: --sweep-seed and --sweep are mutually exclusive (one sweep axis per run)"
            );
            return ExitCode::FAILURE;
        }
        if options.eval.is_some()
            || options.interactive
            || options.svg.is_some()
            || options.pdf.is_some()
            || options.lint
            || options.spool.is_some()
        {
            eprintln!(
                "pscat: --sweep-seed/--sweep run a file or stdin headlessly \
                 (drop -e/--interactive/--svg/--pdf/--lint/--spool)"
            );
            return ExitCode::FAILURE;
        }
        if options.file.is_none() {
            eprintln!("pscat: --sweep-seed/--sweep need a file or - argument");
            return ExitCode::FAILURE;
        }
        if options.png.is_none() && options.contact_sheet.is_none() {
            eprintln!(
                "pscat: --sweep-seed/--sweep need --png and/or --contact-sheet to write output"
            );
            return ExitCode::FAILURE;
        }
        if options.grid.is_some() && options.contact_sheet.is_none() {
            // --grid shapes the contact sheet; nothing reads it
            // without one (cross-model review, PR #66: this used to
            // validate cleanly and then silently do nothing).
            eprintln!("pscat: --grid needs --contact-sheet");
            return ExitCode::FAILURE;
        }
        // Read (and dispatch) before constructing the normal-path
        // Interp below -- see read_source's doc comment for why.
        let path = options.file.as_deref().expect("checked above");
        return match read_source(path) {
            Ok(source) => {
                options.resolve_page(&source);
                run_sweep(&options, &source)
            }
            Err(e) => {
                eprintln!("pscat: {e}");
                ExitCode::FAILURE
            }
        };
    } else if options.contact_sheet.is_some() || options.grid.is_some() {
        // Neither flag does anything without a sweep axis (cross-model
        // review, PR #66: `--contact-sheet` with no `--sweep-seed`/
        // `--sweep` silently exited clean without writing anything).
        eprintln!("pscat: --contact-sheet/--grid need --sweep-seed or --sweep");
        return ExitCode::FAILURE;
    }

    if let Some(dir) = &options.spool {
        if options.file.is_some()
            || options.eval.is_some()
            || options.headless
            || options.interactive
            || options.png.is_some()
            || options.svg.is_some()
            || options.pdf.is_some()
            || options.lint
        {
            eprintln!("pscat: --spool runs alone (no file argument or other mode flags)");
            return ExitCode::FAILURE;
        }
        if !options.allow_write.is_empty() {
            eprintln!(
                "pscat: --allow-write doesn't apply to --spool (spooled jobs never write files)"
            );
            return ExitCode::FAILURE;
        }
        if options.read_roots.is_some() {
            eprintln!("pscat: --read-root/--confine-reads don't apply to --spool");
            return ExitCode::FAILURE;
        }
        let watcher = match Watcher::new(dir) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("pscat: cannot watch {}: {e}", dir.display());
                return ExitCode::FAILURE;
            }
        };
        let window_options = WindowOptions {
            title: format!("pscat spool — {}", dir.display()),
            steps_per_frame: options.steps_per_frame,
            halftone: options.halftone,
        };
        return match run_spool_with_limits(
            watcher,
            options.page,
            options.dpi / 72.0,
            window_options,
            options.limits,
        ) {
            Ok(()) => ExitCode::SUCCESS,
            Err(msg) => {
                eprintln!("pscat: {msg}");
                ExitCode::FAILURE
            }
        };
    }

    // The program is read before the interpreter is made, because its
    // bounding box can choose the page (#921). An `--interactive` prelude is
    // read below: the window keeps the page it was given.
    let source = match (&options.eval, &options.file) {
        (Some(expr), _) => Some(expr.as_bytes().to_vec()),
        (None, Some(path)) if !options.interactive => match read_source(path) {
            Ok(source) => Some(source),
            Err(e) => {
                eprintln!("pscat: {e}");
                return ExitCode::FAILURE;
            }
        },
        _ => None,
    };
    if let Some(source) = &source {
        options.resolve_page(source);
    }
    let mut interp = match options.new_interp() {
        Ok(interp) => interp,
        Err(msg) => {
            eprintln!("pscat: {msg}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(msg) = options.apply_limits(&mut interp) {
        eprintln!("pscat: {msg}");
        return ExitCode::FAILURE;
    }
    if options.profile {
        interp.enable_profile();
        if options.profile_graph {
            interp.enable_profile_graph();
        }
        if options.profile_ops {
            interp.enable_profile_ops();
        }
    }
    // Refuse before the run, not after it, when the profile has nowhere to go.
    if let Some(path) = &options.profile_json_path
        && let Err(e) = interp.writable_path(path)
    {
        eprintln!("pscat: {}", profile_json_refusal(path, &e));
        return ExitCode::FAILURE;
    }
    // The single-run paths below end the process right after the output is
    // written, so tearing down the dictionary graph (which `Drop for Interp`
    // does for library users and the sweep/spool loops) would only delay the
    // exit: ~80 ms for a program holding 600k dictionary entries. Keep the
    // old exit path: the dictionaries are left to the OS, everything else
    // drops as before.
    interp.leave_dicts_to_process_exit();
    if options.transparent {
        interp.gfx_mut().set_transparent_background();
    }

    interp.gfx_mut().set_metadata(options.metadata());
    interp.set_text_recording(options.text_json.is_some());
    if options.svg.is_some() {
        if options.svg_text {
            interp.gfx_mut().set_svg_text(pscat::SvgText::Text);
        }
        interp.gfx_mut().enable_svg();
    }
    if options.pdf.is_some() {
        // Text is the default (#1026); `--pdf-text` asks for it again.
        if options.text_as_paths {
            interp.gfx_mut().set_pdf_text(pscat::PdfText::Paths);
        }
        interp.gfx_mut().enable_pdf();
    }
    if let Some(expr) = &options.eval {
        return finish_headless(
            run_headless(&mut interp, expr.as_bytes(), &options),
            &interp,
            &options,
            expr.as_bytes(),
        );
    }
    if options.interactive {
        if options.headless
            || options.png.is_some()
            || options.svg.is_some()
            || options.pdf.is_some()
            || options.lint
        {
            eprintln!("pscat: --interactive needs a window (drop the headless/output flags)");
            return ExitCode::FAILURE;
        }
        // A file given alongside --interactive runs as a prelude —
        // load a library, then explore it by hand. Not `-`: stdin is
        // the REPL's own channel in this mode.
        if options.file.as_deref().is_some_and(is_stdin) {
            eprintln!("pscat: --interactive reads stdin itself; give the prelude as a file");
            return ExitCode::FAILURE;
        }
        let prelude = match &options.file {
            None => None,
            Some(path) => match std::fs::read(path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))
                .and_then(|bytes| program_bytes(bytes, &path.to_string_lossy()))
            {
                Ok(bytes) => Some(bytes),
                Err(e) => {
                    eprintln!("pscat: {e}");
                    return ExitCode::FAILURE;
                }
            },
        };
        let window_options = WindowOptions {
            title: "pscat — interactive".to_string(),
            steps_per_frame: options.steps_per_frame,
            halftone: options.halftone,
        };
        return match run_interactive(interp, window_options, prelude) {
            Ok(()) => ExitCode::SUCCESS,
            Err(msg) => {
                eprintln!("pscat: {msg}");
                ExitCode::FAILURE
            }
        };
    }
    let Some(path) = &options.file else {
        return repl(&mut interp, &options);
    };
    let Some(source) = source else {
        unreachable!("a file run's source was read above");
    };

    if options.pdf.is_some() {
        // %%Title:/%%For: DSC header comments -> the PDF's /Info dict
        // (issue #8), so a real reader (Kindle, Books, ...) shows an
        // authored title instead of a bare filename. Only meaningful
        // for an actual source file/stdin, not -e's inline snippets.
        let (title, author) = pscat::pdf::scan_document_info(&source);
        interp.gfx_mut().set_pdf_info(title, author);
    }

    if options.headless
        || options.png.is_some()
        || options.svg.is_some()
        || options.pdf.is_some()
        || options.lint
    {
        return finish_headless(
            run_headless(&mut interp, &source, &options),
            &interp,
            &options,
            &source,
        );
    }

    // The one path that opens a window for a plain run. An agent or a script
    // with no terminal on either end has not asked for one, and would wait on
    // a window nobody sees, with no output to say why (#1035). A notice, not
    // a headless fallback: a desktop launcher has no terminal either and does
    // want the window.
    if window_without_terminal(io::stdin().is_terminal(), io::stdout().is_terminal()) {
        eprintln!(
            "pscat: opening a window; pass --headless, --png/--svg/--pdf or -e for batch use"
        );
    }
    interp.begin_source(&source);
    let window_options = WindowOptions {
        title: format!("pscat — {}", path.display()),
        steps_per_frame: options.steps_per_frame,
        halftone: options.halftone,
    };
    match run_windowed(interp, window_options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("pscat: {msg}");
            ExitCode::FAILURE
        }
    }
}

/// Whether a run that is about to open its window has no terminal at either
/// end (#1035): the case where a caller is probably waiting for output rather
/// than looking at a window. `-` has stdin as its program, so only stdout
/// tells a person at a shell (`cat f.ps | pscat -`) from a script.
fn window_without_terminal(stdin_is_terminal: bool, stdout_is_terminal: bool) -> bool {
    !stdin_is_terminal && !stdout_is_terminal
}

/// `path`'s program bytes: stdin for `-`, the file otherwise —
/// pipe-friendly for scripts and agents (`generate | pscat --png
/// out.png -`). Factored out so the sweep dispatch (`main`) can read
/// the source *before* constructing the normal-path `Interp`, rather
/// than after — cross-model review (PR #66) caught that constructing
/// it first and only branching to `run_sweep` afterward kept an
/// unused canvas (up to 256MB at max `--page`) alive for the sweep's
/// entire run, on top of the frames it streams itself.
fn read_source(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = if is_stdin(path) {
        let mut buf = Vec::new();
        io::Read::read_to_end(&mut io::stdin().lock(), &mut buf)
            .map_err(|e| format!("cannot read stdin: {e}"))?;
        buf
    } else {
        std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?
    };
    program_bytes(
        bytes,
        &if is_stdin(path) {
            "stdin".into()
        } else {
            path.to_string_lossy()
        },
    )
}

/// Whether a file argument is `-`, the stdin pseudo-file. Compared as a whole
/// string, not as a path: `-/` and `./-` name files.
fn is_stdin(path: &Path) -> bool {
    path.as_os_str() == "-"
}

/// The program in a file's bytes: a DOS EPS file (a binary header, then a
/// PostScript section and a preview) is cut down to its PostScript section
/// here, so the bounding box, the lint and the `--pdf` title read the section
/// and not the preview, and a header that is truncated or points outside the
/// file stops the run with a message that names the file (#1572).
fn program_bytes(bytes: Vec<u8>, name: &str) -> Result<Vec<u8>, String> {
    pscat::dos_eps::into_postscript(bytes).map_err(|e| format!("{name}: {e}"))
}

/// `--max-steps`, `--max-time` and `--max-memory` (issue #604): the three
/// flags the flag CLI and every tool subcommand (`pscat handwrite`,
/// `typewrite`, `photo-etch`, `chalk`, `sheet`; issue #701) take, parsed in
/// one place so `0 = no limit` and the ranges are the same everywhere.
/// `flag` must be one of the three ([`is_limit_flag`]).
pub(crate) fn limit_flag(limits: &mut Limits, flag: &str, value: &str) -> Result<(), String> {
    match flag {
        "--max-steps" => {
            let steps: u64 = value.parse().map_err(|_| {
                format!(
                    "invalid --max-steps value: {value} (expected a whole number; 0 = no limit)"
                )
            })?;
            limits.max_steps = (steps > 0).then_some(steps);
        }
        "--max-time" => {
            let secs: f64 = value
                .parse()
                .ok()
                .filter(|s: &f64| s.is_finite() && (0.0..=31_536_000.0).contains(s))
                .ok_or_else(|| {
                    format!("invalid --max-time value: {value} (expected seconds; 0 = no limit)")
                })?;
            limits.max_time = (secs > 0.0).then(|| std::time::Duration::from_secs_f64(secs));
        }
        "--max-memory" => {
            let mib: usize = value
                .parse()
                .ok()
                .filter(|m| *m <= 1 << 30)
                .ok_or_else(|| {
                    format!("invalid --max-memory value: {value} (expected MiB; 0 = no limit)")
                })?;
            limits.max_memory = (mib > 0).then_some(mib << 20);
        }
        other => unreachable!("not a limit flag: {other}"),
    }
    Ok(())
}

/// Whether `arg` is one of the three flags [`limit_flag`] takes.
pub(crate) fn is_limit_flag(arg: &str) -> bool {
    matches!(arg, "--max-steps" | "--max-time" | "--max-memory")
}

/// `--clock`'s value (#1566): `wall` (the default, `None`) or `fixed:MS`, a
/// whole number of milliseconds, negative allowed, that `realtime` and
/// `usertime` both return on every read.
fn parse_clock(value: &str) -> Result<Option<i64>, String> {
    if value == "wall" {
        return Ok(None);
    }
    value
        .strip_prefix("fixed:")
        .and_then(|ms| ms.parse::<i64>().ok())
        .map(Some)
        .ok_or_else(|| {
            format!("invalid --clock value: {value} (expected wall, or fixed:MS with a whole number of milliseconds)")
        })
}

/// A name `--sweep`, `--define` and `--call` accept: a letter, then letters,
/// digits and underscores, so it is one PostScript name and never needs
/// quoting.
fn is_identifier(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// What `--define NAME=VALUE` sets (#1564): the integer or real the text
/// reads as, else the text itself as a string, as psanim's `--param` reads
/// its value.
#[derive(Clone, Debug, PartialEq)]
enum InputValue {
    Int(i64),
    Real(f64),
    Text(String),
}

impl InputValue {
    fn parse(text: &str) -> InputValue {
        if let Ok(i) = text.parse::<i64>() {
            InputValue::Int(i)
        // `inf` and `nan` parse as reals but are words here, not numbers.
        } else if let Some(r) = text.parse::<f64>().ok().filter(|r| r.is_finite()) {
            InputValue::Real(r)
        } else {
            InputValue::Text(text.to_string())
        }
    }

    fn to_value(&self) -> pscat::host::Value {
        match self {
            InputValue::Int(i) => pscat::host::Value::Int(*i),
            InputValue::Real(r) => pscat::host::Value::Real(*r),
            InputValue::Text(t) => pscat::host::Value::String(t.as_bytes().to_vec()),
        }
    }
}

/// `--define`'s value: `NAME=VALUE`, the name an identifier, the value
/// anything (empty gives the empty string).
fn parse_define(spec: &str) -> Result<(String, InputValue), String> {
    let (name, value) = spec
        .split_once('=')
        .ok_or_else(|| format!("invalid --define value: {spec} (expected NAME=VALUE)"))?;
    if !is_identifier(name) {
        return Err(format!(
            "invalid --define name: {name:?} (expected an identifier)"
        ));
    }
    Ok((name.to_string(), InputValue::parse(value)))
}

/// `--call` (#1564): the program has run, so now set the `--define` inputs,
/// run its `/init` if it has one, then draw one frame with the procedure
/// `name`, as a host does with [`Interp::redraw_init`] and
/// [`Interp::redraw_named`]. The picture is the canvas, which the outputs
/// are written from.
fn run_call(interp: &mut Interp, options: &Options) -> Result<(), pscat::PsError> {
    let Some(name) = &options.call else {
        return Ok(());
    };
    let inputs: Vec<(&str, pscat::host::Value)> = options
        .defines
        .iter()
        .map(|(n, v)| (n.as_str(), v.to_value()))
        .collect();
    interp.redraw_init(&inputs)?;
    interp.redraw_named(name, &inputs)
}

/// `--exit-with-parent`'s value (also taken by `pscat handwrite`).
fn parent_pid_arg(n: &str) -> Result<u32, String> {
    n.parse()
        .map_err(|_| format!("invalid --exit-with-parent value: {n} (expected a process id)"))
}

/// `--exit-with-parent PID`: a thread that ends the process once `parent`
/// is no longer its parent (it died and this process was re-parented).
/// Looked at once at the start, then twice a second, on its own thread, so
/// a program stuck inside one long operator is stopped too. Unix only;
/// elsewhere the flag is accepted and does nothing.
fn exit_with_parent(parent: u32) {
    #[cfg(not(unix))]
    let _ = parent;
    #[cfg(unix)]
    {
        std::thread::spawn(move || {
            loop {
                if std::os::unix::process::parent_id() != parent {
                    // Not `eprintln!`: stderr is often a pipe to the parent
                    // that just died, and a failed write would panic this
                    // thread instead of ending the process.
                    let _ = writeln!(io::stderr(), "pscat: the parent process is gone; stopping");
                    // What a timed run held back of stdout: as much as goes
                    // out at once (std's exit flush does its own buffer).
                    pscat::drain_stdout_now();
                    std::process::exit(1);
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        });
    }
}

/// Run `source` to the end, under `--progress` slice by slice so each
/// finished page is reported as soon as the slice it ends in returns.
fn run_progress(interp: &mut Interp, source: &[u8]) -> Result<(), pscat::PsError> {
    // The slice `run_source` takes under limits: small, so a page is
    // reported soon after its `showpage`.
    const SLICE: usize = 512;
    let mut reported = 0usize;
    interp.begin_source(source);
    loop {
        let more = interp.step_n(SLICE);
        let pages = interp.gfx().pages().len();
        if pages != reported {
            reported = pages;
            // A closed stderr must not stop the render.
            let _ = writeln!(io::stderr(), "pscat: progress pages={pages}");
        }
        if !more? {
            return Ok(());
        }
    }
}

/// `--call` and `--define` (#1564) draw one frame of a program headlessly,
/// so they need an output (or `-e`) and a single plain run: the window,
/// `--interactive`, `--spool`, a sweep and `--bands` each run the program
/// their own way and would never reach the call.
fn check_call_options(options: &Options) -> Result<(), String> {
    if options.call.is_none() {
        if options.defines.is_empty() {
            return Ok(());
        }
        return Err("--define needs --call".to_string());
    }
    let others: [(bool, &str); 7] = [
        (options.bands.is_some(), "--bands"),
        (options.sweep_seed.is_some(), "--sweep-seed"),
        (options.sweep_param.is_some(), "--sweep"),
        (options.contact_sheet.is_some(), "--contact-sheet"),
        (options.spool.is_some(), "--spool"),
        (options.interactive, "--interactive"),
        (
            options.selftest.is_some() || options.selftest_list.is_some(),
            "--selftest",
        ),
    ];
    if let Some((_, flag)) = others.iter().find(|(on, _)| *on) {
        return Err(format!(
            "--call draws one frame of a headless run; it doesn't combine with {flag}"
        ));
    }
    if options.file.is_none() && options.eval.is_none() {
        return Err("--call needs a program: a file, - or -e".to_string());
    }
    let headless = options.headless
        || options.eval.is_some()
        || options.png.is_some()
        || options.svg.is_some()
        || options.pdf.is_some()
        || options.lint;
    if !headless {
        return Err(
            "--call needs --headless, --png, --svg, --pdf or -e (a window would never run it)"
                .to_string(),
        );
    }
    Ok(())
}

/// `--hit X,Y` (#1565) and `--text-json FILE` (#1563) ask the page of one
/// headless run, after the program (and `--call`) ran, so they refuse every
/// mode that runs the program its own way, as `--call` does.
fn check_hit_options(options: &Options) -> Result<(), String> {
    let flag = if !options.hits.is_empty() {
        "--hit"
    } else if options.text_json.is_some() {
        "--text-json"
    } else {
        return Ok(());
    };
    let others: [(bool, &str); 7] = [
        (options.bands.is_some(), "--bands"),
        (options.sweep_seed.is_some(), "--sweep-seed"),
        (options.sweep_param.is_some(), "--sweep"),
        (options.contact_sheet.is_some(), "--contact-sheet"),
        (options.spool.is_some(), "--spool"),
        (options.interactive, "--interactive"),
        (
            options.selftest.is_some() || options.selftest_list.is_some(),
            "--selftest",
        ),
    ];
    if let Some((_, other)) = others.iter().find(|(on, _)| *on) {
        return Err(format!(
            "{flag} asks the page of one headless run; it doesn't combine with {other}"
        ));
    }
    if options.file.is_none() && options.eval.is_none() {
        return Err(format!("{flag} needs a program: a file, - or -e"));
    }
    let headless = options.headless
        || options.eval.is_some()
        || options.png.is_some()
        || options.svg.is_some()
        || options.pdf.is_some()
        || options.lint;
    if !headless {
        return Err(format!(
            "{flag} needs --headless, --png, --svg, --pdf or -e (a window would never answer it)"
        ));
    }
    Ok(())
}

/// `--hit`'s value: `X,Y`, two finite numbers, a device point (pixels from
/// the left edge and down from the top of the canvas).
fn parse_hit(spec: &str) -> Result<(f64, f64), String> {
    let bad = || format!("invalid --hit value: {spec} (expected X,Y in device pixels)");
    let (x, y) = spec.split_once(',').ok_or_else(bad)?;
    let num = |t: &str| {
        t.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(bad)
    };
    Ok((num(x)?, num(y)?))
}

/// `--hit` (#1565): one line per point on stdout, `X,Y:` then the names of
/// the regions that hold it, topmost first, each after a space (nothing
/// after the colon for none). In a name, `%` is written `%25` and a line
/// break `%0A` (`%0D`), so every name is one unambiguous line part.
/// False if a query failed (the memory limit), which is reported.
fn print_hits(interp: &Interp, options: &Options) -> bool {
    let mut ok = true;
    let mut out = io::stdout().lock();
    for &(x, y) in &options.hits {
        match interp.hit_regions_at(x, y) {
            Ok(names) => {
                let mut line = format!("{x},{y}:");
                for name in names {
                    line.push(' ');
                    line.push_str(
                        &name
                            .replace('%', "%25")
                            .replace('\n', "%0A")
                            .replace('\r', "%0D"),
                    );
                }
                // A closed stdout must not fail the run.
                let _ = writeln!(out, "{line}");
            }
            Err(e) => {
                eprintln!("pscat: --hit {x},{y}: {}", e.name());
                ok = false;
            }
        }
    }
    let _ = out.flush();
    ok
}

/// `--profile` reports after a headless run of one program, so it refuses
/// every mode that has none: the window, the REPL, sweeps, the spool, and
/// `--bands` (each band re-runs the whole program, so a per-band profile
/// would report N copies of the same calls; profile a plain run).
fn check_profile_options(options: &Options) -> Result<(), String> {
    if !options.profile {
        if options.profile_top.is_some() {
            return Err("--profile-top needs --profile".to_string());
        }
        return Ok(());
    }
    if options.profile_json_path.is_some() && options.allow_write.is_empty() {
        return Err("--profile-json PATH needs --allow-write DIR (PATH must be inside it)".into());
    }
    let others: [(bool, &str); 6] = [
        (options.bands.is_some(), "--bands"),
        (options.sweep_seed.is_some(), "--sweep-seed"),
        (options.sweep_param.is_some(), "--sweep"),
        (options.contact_sheet.is_some(), "--contact-sheet"),
        (options.spool.is_some(), "--spool"),
        (options.interactive, "--interactive"),
    ];
    if let Some((_, flag)) = others.iter().find(|(on, _)| *on) {
        return Err(format!(
            "--profile reports on one headless run; it doesn't combine with {flag}"
        ));
    }
    if options.file.is_none() && options.eval.is_none() {
        return Err("--profile needs a program: a file, - or -e".to_string());
    }
    let headless = options.headless
        || options.eval.is_some()
        || options.png.is_some()
        || options.svg.is_some()
        || options.pdf.is_some()
        || options.lint;
    if !headless {
        return Err(
            "--profile needs a headless run (add --headless, --png, --svg, --pdf or --lint)"
                .to_string(),
        );
    }
    Ok(())
}

/// Why `--profile-json PATH` can't write PATH.
fn profile_json_refusal(path: &str, e: &pscat::PsError) -> String {
    format!(
        "--profile-json: can't write {path} ({}): it must be inside an --allow-write directory",
        e.name()
    )
}

/// Print the `--profile` report to stderr (a closed stderr must not fail
/// the run), or with `--profile-json PATH` write the JSON to PATH, through
/// the write roots, and print nothing. False if that write failed.
fn print_profile(interp: &Interp, options: &Options) -> bool {
    let Some(report) = interp.profile_report() else {
        return true;
    };
    // `--profile-top 0` is all rows; the default is 20.
    let top = match options.profile_top {
        Some(0) => None,
        Some(n) => Some(n),
        None => Some(DEFAULT_PROFILE_TOP),
    };
    if let Some(path) = &options.profile_json_path {
        // A run that ended in a contained panic writes no file (#1582, #1668);
        // finish_headless says so.
        if panicked() {
            return true;
        }
        // Resolved again here: what the program did to the directory since
        // the check before the run (a rename, a new symlink) counts.
        let written = interp
            .writable_path(path)
            .map_err(|e| profile_json_refusal(path, &e))
            .and_then(|real| {
                std::fs::write(&real, format!("{}\n", report.to_json(top)))
                    .map_err(|e| format!("--profile-json: can't write {path}: {e}"))
            });
        return match written {
            Ok(()) => true,
            Err(msg) => {
                eprintln!("pscat: {msg}");
                false
            }
        };
    }
    let text = if options.profile_json {
        format!("{}\n", report.to_json(top))
    } else {
        report.to_text(top)
    };
    let _ = io::stderr().write_all(text.as_bytes());
    true
}

/// Whether the argument after `--profile-json` is its PATH rather than the
/// program: it ends in `.json` (any case).
fn is_json_path(arg: &OsStr) -> bool {
    !starts_with_dash(arg)
        && std::path::Path::new(arg)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
}

/// Rows `--profile` prints unless `--profile-top` says otherwise.
const DEFAULT_PROFILE_TOP: usize = 20;

fn run_headless(interp: &mut Interp, source: &[u8], options: &Options) -> bool {
    let run = if options.progress {
        run_progress(interp, source)
    } else {
        interp.run_source(source)
    };
    let run = run.and_then(|()| run_call(interp, options));
    let ok = match run {
        Ok(()) => true,
        // A reader that went away (`| head`) is not the program's fault: its
        // `ioerror` would be noise in the terminal the user is looking at
        // (#1059). The output files below are still written.
        Err(PsError::Io) if interp.stdout_epipe_error() => {
            note_stdout_closed();
            false
        }
        Err(e) => {
            print_error(interp, &e);
            if options.pstack_on_error {
                print_pstack(interp);
            }
            false
        }
    };
    // After the error report, and for a failed run too: where a program
    // died is when you most want to know where its time went.
    let profiled = !options.profile || print_profile(interp, options);
    // A failed run flushes too: what it wrote before it died is on disk.
    let flushed = flush_outputs_or_report(interp);
    // After the program's own output; for a failed run too, as the partial
    // picture is written.
    let hit = options.hits.is_empty() || print_hits(interp, options);
    let text = options
        .text_json
        .as_ref()
        .is_none_or(|path| panicked() || write_text_json(interp, path));
    ok && flushed && profiled && hit && text
}

/// `--text-json FILE` (#1563): the shown text as JSON, written after the
/// run: the library's [`Interp::shown_text_json`], which says what is in it
/// (the page in progress as `strings`, and every page under `pages`, #1652),
/// and a newline. False if it could not be read or written, which is
/// reported.
fn write_text_json(interp: &Interp, path: &Path) -> bool {
    let mut out = match interp.shown_text_json() {
        Ok(out) => out,
        Err(e) => {
            eprintln!("pscat: --text-json: {}", e.name());
            return false;
        }
    };
    out.push('\n');
    match std::fs::write(path, out) {
        Ok(()) => {
            eprintln!("pscat: wrote {}", path.display());
            true
        }
        Err(e) => {
            eprintln!("pscat: cannot write {}: {e}", path.display());
            false
        }
    }
}

/// Frames of a backtrace `print_error` shows.
const BACKTRACE_SHOWN: usize = 8;

/// The error report, then, for an error inside procedures, one line for each
/// that was running, innermost first, with where it is written (#1405):
///
/// ```text
/// %%[ Error: typecheck; OffendingCommand: add; Line: 15 ]%%
///   in inner, line 3 (art.ps): ... 2 add pop (x) 3 >>> add <<< pop
/// ```
///
/// The first line is the report alone, as every tool that reads it expects
/// (`Line:` is where execution was, the line that called the procedure); the
/// rest is for a person or an agent who wants to jump to the procedure.
fn print_error(interp: &Interp, e: &PsError) {
    eprintln!("{}", interp.error_report(e));
    let trace = interp.error_details(e).backtrace;
    // A name a program made can hold a line break: one frame stays one line.
    let one_line = |s: &str| s.replace('\n', "%0A").replace('\r', "%0D");
    for frame in trace.iter().take(BACKTRACE_SHOWN) {
        let name = one_line(frame.procedure.as_deref().unwrap_or("a procedure"));
        let at = match (frame.line, frame.file.as_deref()) {
            (Some(line), Some(file)) => format!(", line {line} ({file})"),
            (Some(line), None) => format!(", line {line}"),
            (None, _) => String::new(),
        };
        eprintln!("  in {name}{at}: {}", one_line(&frame.excerpt));
    }
    if trace.len() > BACKTRACE_SHOWN {
        eprintln!("  ... and {} more", trace.len() - BACKTRACE_SHOWN);
    }
}

/// gs-style post-mortem: the operand stack, bottom to top, in `==`
/// syntax — exactly what you want when a found file dies mid-run.
/// Bounded (#703): a huge or deeply nested operand prints a `... truncated`
/// marker, and the header keeps the true depth.
fn print_pstack(interp: &Interp) {
    eprintln!("{}", pstack_text(interp));
}

/// The `Operand stack (N): ...` line [`print_pstack`] prints.
fn pstack_text(interp: &Interp) -> String {
    let stack = interp.operand_stack();
    let text = pscat::object::stack_repr_bounded(stack, &pscat::object::STACK_DUMP_LIMITS);
    if text.is_empty() {
        format!("Operand stack ({}):", stack.len())
    } else {
        format!("Operand stack ({}): {text}", stack.len())
    }
}

/// Write the PNG(s) (if requested) even after an error — a partial
/// canvas is exactly what you want when debugging a program that died.
/// A contained panic is the exception (#1582): that is a pscat bug, not the
/// program's error, and nothing is written (see `panicked`).
/// One page writes the exact path given; multi-page documents write
/// out-001.png, out-002.png, ...
/// `--selftest`: run one library's `%%SelfTest` blocks (issue #95).
///
/// A parse/setup failure and a failing assertion both exit non-zero,
/// but they're reported differently: the first says the harness
/// couldn't run, the second says the library is wrong.
fn run_selftest(path: &std::path::Path) -> ExitCode {
    match pscat::selftest::run_file(path) {
        Err(msg) => {
            eprintln!("pscat: selftest: {msg}");
            ExitCode::FAILURE
        }
        Ok(report) => {
            eprint!("{}", pscat::selftest::format_report(&report));
            if report.ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

fn finish_headless(ok: bool, interp: &Interp, options: &Options, source: &[u8]) -> ExitCode {
    let mut lint_failed = false;
    if options.lint {
        let found = report_lint(interp, options, source, ok);
        lint_failed = options.lint_strict && found;
    }
    // After a contained panic nothing is written, not even the partial page
    // an ordinary error leaves (#1582); `main` exits 101.
    if panicked() {
        if options.png.is_some()
            || options.svg.is_some()
            || options.pdf.is_some()
            || options.text_json.is_some()
            || options.profile_json_path.is_some()
        {
            eprintln!("pscat: the run ended in a panic, so no output file was written");
        }
        return ExitCode::FAILURE;
    }
    if let Some(path) = &options.png {
        let gfx = interp.gfx();
        let mut pages: Vec<&tiny_skia::Pixmap> = gfx.pages().iter().collect();
        if pages.is_empty() || gfx.has_trailing_art() {
            pages.push(&gfx.pixmap);
        }
        if !write_pngs(
            &pages,
            path,
            options.halftone,
            options.scale(),
            &options.metadata(),
        ) {
            return ExitCode::FAILURE;
        }
    }
    if let Some(path) = &options.svg
        && let Some(pages) = interp.gfx().svg_pages()
    {
        let write = |p: &Path, body: &str| -> bool {
            if let Err(e) = std::fs::write(p, body) {
                eprintln!("pscat: cannot write {}: {e}", p.display());
                false
            } else {
                eprintln!("pscat: wrote {}", p.display());
                true
            }
        };
        if pages.len() == 1 {
            if !write(path, &pages[0]) {
                return ExitCode::FAILURE;
            }
        } else {
            for (i, body) in pages.iter().enumerate() {
                if !write(&numbered_path(path, i + 1), body) {
                    return ExitCode::FAILURE;
                }
            }
        }
    }
    if let Some(path) = &options.pdf
        && !write_pdf_file(interp, path)
    {
        return ExitCode::FAILURE;
    }
    if ok && !lint_failed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// A new temporary file in `dir`, for the spool below: only its owner can
/// open it (mode 0600; on Windows no sharing, and deleted when closed), from
/// the moment it exists. Returns the file and its name; a name that is taken
/// is retried a few times.
fn open_spool(dir: &std::path::Path) -> std::io::Result<(std::fs::File, std::path::PathBuf)> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        // FILE_FLAG_DELETE_ON_CLOSE, and no other process may open it.
        options.custom_flags(0x0400_0000).share_mode(0);
    }
    let mut last = None;
    for _ in 0..8 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let path = dir.join(format!(
            "pscat-pdf-{}-{nanos}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match options.open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.expect("the loop ran"))
}

/// An unnamed temporary file: in the system temp directory and already
/// unlinked (on Windows, deleted when closed), so nothing is left behind
/// however the process ends.
fn spool_file() -> std::io::Result<std::fs::File> {
    let (file, path) = open_spool(&std::env::temp_dir())?;
    #[cfg(not(windows))]
    std::fs::remove_file(&path)?;
    #[cfg(windows)]
    let _ = path;
    Ok(file)
}

/// Write the document `--pdf PATH` asks for (#1107). It is built into an
/// unnamed temporary file, so the heap beside the program's own memory is
/// the largest compressed page or image stream, and only a document that is
/// complete is copied to `PATH`, opened the way it always was (`File::create`,
/// in place): a refusal or an error before that never touches `PATH`, and
/// permissions, ACLs, descriptors and read-only files behave as they did when
/// the document was built whole in memory. A document that would pass
/// `--max-memory` is refused like a program that does, naming the limit the
/// way the interpreter's own report does (the MCP server reads that line back
/// as a `limit_exceeded`). False, with the reason on stderr, when it cannot be
/// written.
fn write_pdf_file(interp: &Interp, path: &Path) -> bool {
    let shown = path.display();
    use std::io::{Seek as _, Write as _};
    let spool = match spool_file() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("pscat: cannot write {shown}: no temporary file for the document: {e}");
            return false;
        }
    };
    let mut sink = std::io::BufWriter::new(spool);
    let built = match interp.write_pdf(&mut sink) {
        // Recording was never on, so there is no document: as before.
        None => return true,
        Some(Ok(())) => sink.flush().map_err(pscat::pdf::PdfWriteError::Io),
        Some(Err(e)) => Err(e),
    };
    match built {
        Ok(()) => {}
        Err(pscat::pdf::PdfWriteError::Memory) => {
            let limit = pscat::Limit::Memory;
            eprintln!(
                "pscat: cannot write {shown}: the document needs more memory than \
                 --max-memory allows; the file was not written"
            );
            eprintln!("%%[ Error: limitexceeded ({limit}); OffendingCommand: --pdf ]%%");
            return false;
        }
        Err(e) => {
            eprintln!("pscat: cannot write {shown}: {e}");
            return false;
        }
    }
    let mut spool = match sink.into_inner() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("pscat: cannot write {shown}: {e}");
            return false;
        }
    };
    let copied = spool
        .rewind()
        .and_then(|()| std::fs::File::create(path))
        .and_then(|mut dest| {
            std::io::copy(&mut spool, &mut dest)?;
            dest.flush()
        });
    if let Err(e) = copied {
        eprintln!("pscat: cannot write {shown}: {e}");
        return false;
    }
    eprintln!("pscat: wrote {shown}");
    true
}

/// Write `pages` as `--png PATH` does: one page to PATH itself, several to
/// PATH-001.png, PATH-002.png, ... False once a write fails. Each file
/// records `scale` (dpi / 72) in its `pHYs` chunk.
fn write_pngs(
    pages: &[&tiny_skia::Pixmap],
    path: &Path,
    halftone: bool,
    scale: f32,
    meta: &pscat::Metadata,
) -> bool {
    // --halftone screens the raster on the way out, like a mono
    // printer's RIP; the vector targets stay contone.
    let save = |page: &tiny_skia::Pixmap, path: &Path| -> bool {
        let screened;
        let page = if halftone {
            screened = pscat::halftone::screen(page);
            &screened
        } else {
            page
        };
        if let Err(e) = pscat::png::save_with(page, scale, meta, path) {
            eprintln!("pscat: cannot write {}: {e}", path.display());
            false
        } else {
            eprintln!("pscat: wrote {}", path.display());
            true
        }
    };
    if pages.len() == 1 {
        save(pages[0], path)
    } else {
        pages
            .iter()
            .enumerate()
            .all(|(i, page)| save(page, &numbered_path(path, i + 1)))
    }
}

/// The check name `--lint` reports for a run that ended in an error.
/// `pscat-mcp`'s `split_lint_findings` drops this line by its literal
/// text (it is a separate binary), so keep the two in step.
const RUN_ERROR_CHECK: &str = "run-error";

/// `--lint`: print findings to stderr, one per line, prefixed
/// `pscat: lint:` so a caller can grep for them (or, for `pscat-mcp`,
/// parse them back out of the child's stderr). Returns whether anything
/// was found, which is what `--lint-strict` turns into a non-zero exit;
/// plain `--lint` stays advisory, as it has been since issue #17. After
/// an error (`ok` false) it prints the `run-error` line and only the
/// findings that can explain the error (`pscat::lint::ERROR_EXPLAINING_CHECKS`,
/// #1110): the rest would be consequences of the abort, not of the program
/// (#947).
///
/// `ok` is whether the program ran to the end. An errored run is never
/// "clean" (issue #369): the verdict line used to say so right under the
/// `%%[ Error ... ]%%` report, and agents trust that line. The exit code
/// is untouched (`finish_headless` already fails an errored run).
fn report_lint(interp: &Interp, options: &Options, source: &[u8], ok: bool) -> bool {
    // The blank-page/stack-leak checks assume the run was meant to
    // produce a page — true for any file or stdin run, whether or not
    // an output format flag was also given (`--lint file.ps` with no
    // `--png` still runs a real program). Only `-e`'s snippets are the
    // "leave a result on the stack, don't necessarily draw anything"
    // exception (Codex review, PR #59: gating on the output-format
    // flags instead meant `pscat --lint file.ps` silently skipped both
    // checks whenever `--png`/`--svg`/`--pdf` weren't also given) --
    // *unless* `-e` is paired with an explicit output flag, which is a
    // real render request regardless of the source being a snippet
    // (round 7: `pscat --lint --png out.png -e 'showpage'` reported
    // clean on a blank artifact because `eval.is_none()` alone gated
    // this, ignoring that an output format was explicitly asked for).
    let render_checks = options.eval.is_none()
        || options.png.is_some()
        || options.svg.is_some()
        || options.pdf.is_some();
    let findings = interp.lint_with_pages(render_checks, &pscat::lint::scan_declared_pages(source));
    let findings = pscat::lint::scan_lint_allows(source).filter(findings);
    print_lint(&findings, ok, options.lint_strict, None)
}

/// Print `--lint`'s verdict and findings (see [`report_lint`]) and return
/// whether anything was found. `note`, when given, is printed first as
/// `pscat: lint: note: ...`: `--bands` uses it to say which band it
/// linted (#847). It is not a finding, so it never counts towards
/// `--lint-strict`; `pscat-mcp`'s `split_lint_findings` knows the prefix.
pub(crate) fn print_lint(
    findings: &[pscat::lint::LintFinding],
    ok: bool,
    strict: bool,
    note: Option<&str>,
) -> bool {
    if !ok {
        eprintln!(
            "pscat: lint: [{RUN_ERROR_CHECK}] the run ended in an error (see the report above), so this is not a clean run"
        );
        // Most checks read end-of-run state, so after an abort they report
        // the abort (a blank page, an unbalanced gsave, a leaked dict), not
        // the program (#947, as `pscat-mcp` since #942). The exception is a
        // finding that can explain the error, such as a redefined operator
        // (#1110): it follows the `run-error` line, with the note that says
        // what was linted, which would otherwise explain nothing. The errored
        // run fails on its own, whatever `--lint-strict` says, and these
        // findings add no footer.
        let kept: Vec<_> = findings
            .iter()
            .filter(|f| pscat::lint::explains_an_error(f.check))
            .collect();
        if !kept.is_empty() {
            if let Some(note) = note {
                eprintln!("pscat: lint: {LINT_NOTE}{note}");
            }
            for f in kept {
                eprintln!("pscat: lint: [{}] {}", f.check, f.message);
            }
        }
        return true;
    }
    if let Some(note) = note {
        eprintln!("pscat: lint: {LINT_NOTE}{note}");
    }
    if findings.is_empty() {
        eprintln!("pscat: lint: clean");
        return false;
    }
    for f in findings {
        eprintln!("pscat: lint: [{}] {}", f.check, f.message);
    }
    if strict {
        eprintln!(
            "pscat: lint: {} finding(s) — failing because --lint-strict was given",
            findings.len()
        );
    }
    true
}

/// What follows `pscat: lint: ` on a note line. `pscat-mcp` (a separate
/// binary) matches the same literal, so keep the two in step.
const LINT_NOTE: &str = "note: ";

/// out.png → out-001.png (suffix before the extension).
fn numbered_path(path: &Path, n: usize) -> PathBuf {
    let Some(text) = path.to_str() else {
        // Not text: number the file name, keeping every other byte.
        let name = path.file_name().unwrap_or_default();
        let mut numbered = match Path::new(name).file_stem() {
            Some(stem) if Path::new(name).extension().is_some() => stem.to_owned(),
            _ => name.to_owned(),
        };
        numbered.push(format!("-{n:03}"));
        if let Some(ext) = Path::new(name).extension() {
            numbered.push(".");
            numbered.push(ext);
        }
        return path.with_file_name(numbered);
    };
    PathBuf::from(match text.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem}-{n:03}.{ext}"),
        None => format!("{text}-{n:03}"),
    })
}

/// A single swept `--sweep NAME=` value. `Decimal(n, scale)` means
/// `n / 10^scale` and is how *every* decimal literal — plain ("5",
/// "-3.25", "9007199254740993", "0.0000000001") or scientific
/// ("1e-20") — is represented: exact integer arithmetic end to end,
/// both parsing a list and generating a range, so it can neither
/// drift (a `0.1` step never lands on `0.7000000000000001`) nor lose
/// precision (a huge integer literal never rounds to its nearest
/// `f64`, `1e-20` never rounds to `0`). Only a literal past
/// [`parse_decimal_exact`]'s own precision cap, or "inf"/"nan", falls
/// back to `Float`, printed via Rust's own shortest-round-trip
/// `Display`. This replaced an all-`f64` first draft after
/// a cross-model review, empirically running the binary, found three
/// distinct correctness bugs traceable to that single design choice
/// (see docs/archive/NOTES.md's issue #21 entry) — worth fixing at the root rather
/// than patching each symptom.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SweepValue {
    Decimal(i128, u32),
    Float(f64),
}

/// A `--sweep-seed`/`--sweep` axis: either a list of forced RNG seeds
/// or a named PostScript value defined once per frame.
enum SweepAxis {
    Seed(Vec<i64>),
    Param(String, Vec<SweepValue>),
}

/// Stack size of a sweep frame's, sheet cell's or band's thread: 8 MiB,
/// the macOS main thread's, which a standalone render runs on (as
/// `JOB_STACK` in `window.rs` for a spool job).
pub(crate) const FRESH_THREAD_STACK: usize = 8 << 20;

/// Run `f` on a new thread named `name` and wait for it, handing back how
/// it ended: `Err` from the outer result when the thread cannot be
/// started, and the inner one when `f` panicked (#844, #891). The name
/// interner is per thread and `forall` over name keys follows the
/// interned ids, so the thread starts from the empty interner a
/// standalone render starts from, not the names an earlier frame, band or
/// the caller left behind. Bands use it directly, to turn a panic into
/// that band's failure; [`run_on_fresh_thread`] raises it again.
pub(crate) fn join_on_fresh_thread<T: Send>(
    name: String,
    f: impl FnOnce() -> T + Send,
) -> std::io::Result<std::thread::Result<T>> {
    std::thread::scope(|scope| {
        let handle = std::thread::Builder::new()
            .name(name)
            .stack_size(FRESH_THREAD_STACK)
            .spawn_scoped(scope, || {
                // Count everything this thread frees, its thread-locals too.
                pscat::memtrack::fold_at_thread_exit();
                f()
            })?;
        Ok(handle.join())
    })
}

/// Run `f` on a thread of its own and wait for it (#891), so each sweep
/// frame or sheet cell starts from a fresh name interner (see
/// [`join_on_fresh_thread`]). A panic in `f` is raised again here. `Err`
/// only when the thread cannot be started.
pub(crate) fn run_on_fresh_thread<T: Send>(f: impl FnOnce() -> T + Send) -> Result<T, String> {
    join_on_fresh_thread("pscat-frame".to_string(), f)
        .map_err(|e| format!("cannot start a frame thread: {e}"))?
        .map_err(|panic| std::panic::resume_unwind(panic))
}

/// What one sweep frame hands back from its thread.
struct SweepFrame {
    /// The frame's last page (screened when `--halftone`).
    page: tiny_skia::Pixmap,
    /// The program ran to the end.
    ok: bool,
    /// Its open files went to disk.
    flushed: bool,
    /// The seed override took effect.
    fired: bool,
    /// The frame's interpreter panicked (#1582): its page is not written.
    panicked: bool,
}

/// Render `source` once per sweep value (issue #21). Each frame gets
/// a fresh `Interp` on a fresh thread (#891), exactly like a normal
/// single render — sweeping isn't more than looping the single-render
/// path, and a frame is byte-identical to a standalone run of its seed
/// or value. Continues past a
/// per-frame PostScript error rather than aborting the whole sweep
/// (matching this CLI's existing partial-render-on-error philosophy:
/// `finish_headless` writes a PNG even after an error), but the
/// overall exit code is nonzero if any frame failed. A frame that panicked
/// (#1582) writes no PNG, and then no contact sheet is written either.
///
/// Frames are streamed, not accumulated: `--png` writes each one as
/// it renders, and `--contact-sheet` blits each one straight into a
/// sheet allocated *before* the loop starts. Holding all N full-
/// resolution frames in memory at once (a first draft did exactly
/// that) was flagged in cross-model review — at `--dpi 300` even the
/// default page is ~34MB/frame, so 64 frames is >2GB before the first
/// byte hits disk, and an oversized `--contact-sheet` was only
/// rejected *after* paying for every frame instead of before any of
/// them rendered.
fn run_sweep(options: &Options, source: &[u8]) -> ExitCode {
    let axis = if let Some(seeds) = &options.sweep_seed {
        SweepAxis::Seed(seeds.clone())
    } else if let Some((name, values)) = &options.sweep_param {
        SweepAxis::Param(name.clone(), values.clone())
    } else {
        unreachable!("run_sweep is only called once a sweep axis is set")
    };
    let n = match &axis {
        SweepAxis::Seed(v) => v.len(),
        SweepAxis::Param(_, v) => v.len(),
    };

    let grid = match &options.contact_sheet {
        None => None,
        Some(_) => match options.grid {
            Some((c, r)) => {
                if (c as usize) * (r as usize) < n {
                    eprintln!(
                        "pscat: --grid {c}x{r} has only {} cells for {n} frames",
                        c as usize * r as usize
                    );
                    return ExitCode::FAILURE;
                }
                Some((c, r))
            }
            None => {
                let cols = pscat::fmath::sqrt(n as f64).ceil() as u32;
                Some((cols, (n as u32).div_ceil(cols)))
            }
        },
    };
    // The contact sheet's cells are the page's size, made (and so checked)
    // before any frame renders. The program's `setpagedevice` can size the
    // page (#909): then the sheet is made again for the first frame's size.
    let new_sheet = |(cols, rows): (u32, u32), (w, h): (u32, u32)| {
        pscat::contact_sheet::new_sheet(cols, rows, w, h, pscat::contact_sheet::GAP).map(|mut s| {
            // Gaps and unused cells stay transparent too, matching the
            // transparent frames blitted into them.
            if options.transparent {
                s.fill(tiny_skia::Color::TRANSPARENT);
            }
            (s, (w, h))
        })
    };
    let mut sheet: Option<(tiny_skia::Pixmap, (u32, u32))> = None;
    // Only an explicit page is known before the frames run; any other page
    // the program may resize, so its sheet waits for the first frame.
    if let Some(grid) = grid
        && options.page_source == PageSizeSource::Explicit
    {
        if let Err(msg) = options.check_pixel_cap() {
            eprintln!("pscat: {msg}");
            return ExitCode::FAILURE;
        }
        let Some(probe) =
            Interp::with_page_scaled(options.page.0, options.page.1, options.dpi / 72.0)
        else {
            eprintln!(
                "pscat: unusable page size {}x{}",
                options.page.0, options.page.1
            );
            return ExitCode::FAILURE;
        };
        let cell = (probe.gfx().pixmap.width(), probe.gfx().pixmap.height());
        drop(probe);
        match new_sheet(grid, cell) {
            Ok(s) => sheet = Some(s),
            Err(msg) => {
                eprintln!("pscat: {msg}");
                return ExitCode::FAILURE;
            }
        }
    }

    let mut any_failed = false;
    let mut any_panicked = false;
    let mut panicked_frames = 0usize;
    let mut seed_ever_fired = false;

    for i in 0..n {
        let label = match &axis {
            SweepAxis::Seed(seeds) => format!("seed={}", seeds[i]),
            SweepAxis::Param(name, values) => format!("{name}={}", format_sweep_value(values[i])),
        };
        let frame = run_on_fresh_thread(|| -> Result<SweepFrame, String> {
            let mut interp = options.new_interp()?;
            options.apply_limits(&mut interp)?;
            if options.transparent {
                interp.gfx_mut().set_transparent_background();
            }
            match &axis {
                SweepAxis::Seed(seeds) => interp.set_seed_override(Some(seeds[i])),
                SweepAxis::Param(name, values) => {
                    let preamble = format!("/{name} {} def", format_sweep_value(values[i]));
                    // Detached, so NAME takes the id a standalone run gives it
                    // where the program first mentions it, and shifts none of
                    // the program's other names (`forall` order; #868, #891).
                    pscat::name::detached(|| interp.run_source(preamble.as_bytes())).map_err(
                        |e| {
                            format!(
                                "sweep: internal error defining {name}: {}",
                                interp.error_report(&e)
                            )
                        },
                    )?;
                }
            }

            let ok = match interp.run_source(source) {
                Ok(()) => true,
                // The reader of stdout went away (`| head`): not the
                // program's fault, and its `ioerror` would be noise (#1117).
                // The frame's page is still written, as are the other frames'.
                Err(PsError::Io) if interp.stdout_epipe_error() => {
                    note_stdout_closed();
                    true
                }
                Err(e) => {
                    eprintln!("pscat: sweep: frame {}/{n} ({label}) failed:", i + 1);
                    print_error(&interp, &e);
                    if options.pstack_on_error {
                        print_pstack(&interp);
                    }
                    false
                }
            };
            // A frame's open files go to disk now, and a failure fails the sweep.
            let flushed = flush_outputs_or_report(&mut interp);
            let fired = interp.seed_override_fired();
            let panicked = interp.poisoned().is_some();

            let gfx = interp.gfx();
            let mut pages: Vec<&tiny_skia::Pixmap> = gfx.pages().iter().collect();
            if pages.is_empty() || gfx.has_trailing_art() {
                pages.push(&gfx.pixmap);
            }
            // Non-empty by construction above (mirrors finish_headless's
            // own page-selection invariant). Only the *last* page is
            // kept: a sweep frame that itself does multiple showpages
            // collapses to its final page — multi-page sweep sources
            // aren't a target use case here (documented scope cut).
            let last = pages[pages.len() - 1];
            let page = if options.halftone {
                pscat::halftone::screen(last)
            } else {
                last.clone()
            };
            // This frame's Interp drops here, on its own thread, and
            // `Drop for Interp` frees its dictionaries (they used to
            // outlive every frame of the sweep, issues #21 and #625).
            Ok(SweepFrame {
                page,
                ok,
                flushed,
                fired,
                panicked,
            })
        });
        let SweepFrame {
            page,
            ok,
            flushed,
            fired,
            panicked: frame_panicked,
        } = match frame.and_then(|f| f) {
            Ok(f) => f,
            Err(msg) => {
                eprintln!("pscat: {msg}");
                return ExitCode::FAILURE;
            }
        };
        if !ok || !flushed {
            any_failed = true;
        }
        if matches!(axis, SweepAxis::Seed(_)) && fired {
            seed_ever_fired = true;
        }

        // A frame that panicked writes nothing, and the contact sheet, which
        // would have a hole where it was, is not written either (#1582).
        if frame_panicked {
            any_panicked = true;
            panicked_frames += 1;
            println!(
                "pscat: sweep: {}/{n} {label} (panicked, not written)",
                i + 1
            );
            continue;
        }
        let status = if ok { "" } else { " (failed)" };
        match &options.png {
            Some(path) => {
                let out = numbered_path(path, i + 1);
                if let Err(e) =
                    pscat::png::save_with(&page, options.scale(), &options.metadata(), &out)
                {
                    eprintln!("pscat: cannot write {}: {e}", out.display());
                    return ExitCode::FAILURE;
                }
                println!(
                    "pscat: sweep: {}/{n} {label}{status} -> {}",
                    i + 1,
                    out.display()
                );
            }
            None => println!("pscat: sweep: {}/{n} {label}{status}", i + 1),
        }
        if let Some((cols, rows)) = grid {
            let frame = (page.width(), page.height());
            if sheet.is_none() || (i == 0 && sheet.as_ref().is_some_and(|(_, c)| *c != frame)) {
                drop(sheet.take());
                match new_sheet((cols, rows), frame) {
                    Ok(s) => sheet = Some(s),
                    Err(msg) => {
                        eprintln!("pscat: {msg}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            if let Some((sheet, cell)) = sheet.as_mut() {
                if (page.width(), page.height()) != *cell {
                    eprintln!(
                        "pscat: sweep: frame {}/{n} is {}x{} pixels but the contact sheet's \
                         cells are {}x{}; every frame must draw the same page size",
                        i + 1,
                        page.width(),
                        page.height(),
                        cell.0,
                        cell.1
                    );
                    return ExitCode::FAILURE;
                }
                pscat::contact_sheet::blit_cell(sheet, cols, pscat::contact_sheet::GAP, i, &page);
            }
        }
    }

    // With every frame panicked, no frame ran to its end, so what the source
    // does about `srand` is unknown (#1668); a frame that did finish still
    // shows whether the seed had an effect.
    if matches!(axis, SweepAxis::Seed(_)) && !seed_ever_fired && panicked_frames < n {
        eprintln!(
            "pscat: sweep: warning: source never called srand or sampled noise -- --sweep-seed had no effect, \
             every frame is identical"
        );
    }

    if let (Some((sheet, _)), Some(path)) = (&sheet, &options.contact_sheet) {
        if any_panicked {
            eprintln!(
                "pscat: a sweep frame ended in a panic, so {} was not written",
                path.display()
            );
            return ExitCode::FAILURE;
        }
        if let Err(e) = pscat::png::save_with(sheet, options.scale(), &options.metadata(), path) {
            eprintln!("pscat: cannot write {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
        eprintln!("pscat: wrote {}", path.display());
    }

    if any_failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

const MAX_SWEEP: usize = 64;

/// Read a decimal literal — plain ("5", "-3.25", "9007199254740993",
/// "0.0000000001") or scientific ("1e-20", "9.999999999e-1") — as an
/// exact `(numerator, scale)` pair where the value is `numerator /
/// 10^scale`. Not "inf"/"nan": those have no such representation.
/// This is what lets [`parse_sweep_spec`] generate a range with pure
/// integer arithmetic and format a value exactly, instead of
/// accumulating binary floating-point error the way repeatedly
/// computing `a + i as f64 * step` does, or losing precision the way
/// routing a literal through `f64` does (a round-2 cross-model review
/// caught `--sweep X=1e-20` silently becoming `/X 0 def` when
/// scientific notation still fell back to `f64` here — round 3, PR
/// #66). A resulting scale/shift past 30 digits falls back to `None`
/// (the caller's `f64` path) rather than overflowing `i128` — no
/// realistic CLI literal needs more precision than that.
fn parse_decimal_exact(s: &str) -> Option<(i128, u32)> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let (mantissa, exp) = match s.find(['e', 'E']) {
        Some(i) => (&s[..i], s[i + 1..].parse::<i32>().ok()?),
        None => (s, 0i32),
    };
    let (int_part, frac_part) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    if frac_part.len() > 30
        || !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac_part.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let digits = format!("{int_part}{frac_part}");
    let magnitude: i128 = if digits.is_empty() {
        0
    } else {
        digits.parse().ok()?
    };
    // value = digits * 10^(exp - frac_part.len()); a non-negative
    // shift multiplies the magnitude up (scale 0), a negative one
    // becomes the fractional scale directly. checked_sub, not `-`: an
    // exponent near i32::MIN (e.g. "1.0e-2147483648") would otherwise
    // underflow this subtraction -- a panic in debug, a silently
    // wrong value in release (round-4 cross-model review, PR #66).
    let shift = exp.checked_sub(frac_part.len() as i32)?;
    let (magnitude, scale) = if shift >= 0 {
        if shift > 30 {
            return None;
        }
        (magnitude.checked_mul(10i128.checked_pow(shift as u32)?)?, 0)
    } else {
        let scale = shift.unsigned_abs();
        if scale > 30 {
            return None;
        }
        (magnitude, scale)
    };
    Some((if neg { -magnitude } else { magnitude }, scale))
}

/// The exact inverse of [`parse_decimal_exact`]: `n / 10^scale` as a
/// decimal string, trailing zeros trimmed, no decimal point at all
/// for an integer value.
fn format_decimal(n: i128, scale: u32) -> String {
    if scale == 0 {
        return n.to_string();
    }
    let neg = n < 0;
    let mag = n.unsigned_abs();
    let divisor = 10u128.pow(scale);
    let (int_part, frac_part) = (mag / divisor, mag % divisor);
    let frac_str = format!("{frac_part:0width$}", width = scale as usize);
    let frac_str = frac_str.trim_end_matches('0');
    let sign = if neg && (int_part != 0 || frac_part != 0) {
        "-"
    } else {
        ""
    };
    if frac_str.is_empty() {
        format!("{sign}{int_part}")
    } else {
        format!("{sign}{int_part}.{frac_str}")
    }
}

/// Parse `"A:B"` / `"A:B:STEP"` (inclusive range, STEP default 1,
/// must be > 0, A <= B) or `"A,B,C,..."` (explicit list, sweep order
/// as given) for `--sweep NAME=`. Every value that parses as a
/// decimal literal, plain or scientific ([`parse_decimal_exact`]),
/// generates/prints exactly via integer arithmetic; only a literal
/// past that function's own precision cap falls back to `f64`,
/// rejecting non-finite values ("inf"/"nan") so a spec like `0:inf:1`
/// errors instead of looping forever.
///
/// The frame count is bounded *inside* the generating loop (checked
/// before every push, both here and in the exact-integer path), never
/// precomputed via division-then-cast — a `0:1000000000` spec, or a
/// seed range spanning the full `i64` domain in [`parse_seed_spec`],
/// used to compute that count as a `usize` first and could overflow
/// it (`usize::MAX + 1` panics) or allocate a huge `Vec` before the
/// `MAX_SWEEP` check ever ran (cross-model review, PR #66, on both
/// counts).
///
/// `--sweep-seed` does not use this — see `parse_seed_spec`, which
/// stays in native `i64`/`i128` throughout for the same reason this
/// function prefers exact decimals: `f64` loses integer distinctness
/// above 2^53 and silently saturates out-of-range values on an `as
/// i64` cast.
fn parse_sweep_spec(spec: &str) -> Result<Vec<SweepValue>, String> {
    let bounded_push = |values: &mut Vec<SweepValue>, v: SweepValue| -> Result<(), String> {
        if values.len() >= MAX_SWEEP {
            return Err(format!(
                "sweep produces more than {MAX_SWEEP} values, over the {MAX_SWEEP}-frame limit"
            ));
        }
        values.push(v);
        Ok(())
    };
    let values = if spec.contains(':') {
        let parts: Vec<&str> = spec.split(':').collect();
        let (a_str, b_str, step_str) = match parts.as_slice() {
            [a, b] => (*a, *b, "1"),
            [a, b, s] => (*a, *b, *s),
            _ => {
                return Err(format!(
                    "invalid range: {spec:?} (expected A:B or A:B:STEP)"
                ));
            }
        };
        match (
            parse_decimal_exact(a_str),
            parse_decimal_exact(b_str),
            parse_decimal_exact(step_str),
        ) {
            (Some((a_n, a_s)), Some((b_n, b_s)), Some((step_n, step_s))) => {
                let scale = a_s.max(b_s).max(step_s);
                // checked_mul, not `*`: aligning very large magnitudes
                // to a much finer scale (e.g. an 18-digit A next to a
                // 30-decimal-place STEP) could in principle overflow
                // i128 -- reject cleanly rather than panic on it.
                let rescale = |n: i128, s: u32| n.checked_mul(10i128.pow(scale - s));
                let (Some(a), Some(b), Some(step)) = (
                    rescale(a_n, a_s),
                    rescale(b_n, b_s),
                    rescale(step_n, step_s),
                ) else {
                    return Err(format!(
                        "invalid range: {spec:?} (values too large/precise to combine exactly)"
                    ));
                };
                if step <= 0 {
                    return Err(format!("invalid range: {spec:?} (STEP must be > 0)"));
                }
                if a > b {
                    return Err(format!("invalid range: {spec:?} (A must be <= B)"));
                }
                let mut values = Vec::new();
                let mut v = a;
                while v <= b {
                    bounded_push(&mut values, SweepValue::Decimal(v, scale))?;
                    // checked_add: v is already within [a, b] (both
                    // valid i128), and step > 0 was just validated, so
                    // this can only fail by running off i128's own
                    // top end -- stop instead of panicking; the values
                    // collected so far still stand.
                    match v.checked_add(step) {
                        Some(next) => v = next,
                        None => break,
                    }
                }
                values
            }
            _ => {
                let parse_finite = |s: &str| -> Result<f64, String> {
                    s.trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|v: &f64| v.is_finite())
                        .ok_or_else(|| format!("invalid number in sweep spec {spec:?}: {s:?}"))
                };
                let (a, b, step) = (
                    parse_finite(a_str)?,
                    parse_finite(b_str)?,
                    parse_finite(step_str)?,
                );
                if step <= 0.0 {
                    return Err(format!("invalid range: {spec:?} (STEP must be > 0)"));
                }
                if a > b {
                    return Err(format!("invalid range: {spec:?} (A must be <= B)"));
                }
                // No tolerance here: the plain-decimal drift this
                // once existed to hide (e.g. a `0.1` step landing on
                // `0.7000000000000001`) is handled exactly above now
                // -- this loop only runs for a genuinely non-decimal
                // literal (scientific notation past the 30-digit-
                // shift cap). A tolerance instead let a scientific
                // range generate a value past its declared bound, and
                // near f64::MAX could overflow `b + tol` to infinity
                // (round-3 cross-model review, PR #66).
                // Incremental (v += step), not v = a + i as f64 *
                // step: for an opposite-sign range spanning close to
                // f64's own limits (e.g. -1e308:1e308:1e308), the
                // multiplied-out form's intermediate product can
                // overflow to infinity even though every real value
                // along the way, and the final inclusive endpoint,
                // are all finite -- silently dropping that endpoint
                // (round-5 cross-model review, PR #66).
                let mut values = Vec::new();
                let mut v = a;
                let mut prev: Option<f64> = None;
                loop {
                    if v > b {
                        break;
                    }
                    // A magnitude past the exact parser's cap can
                    // dwarf `step` (e.g. `1e31:1e31`, step defaulting
                    // to 1): `v` stops advancing once `step` is
                    // smaller than an ULP at that magnitude, so keep
                    // pushing the same value forever until MAX_SWEEP
                    // errors instead of the single correct frame
                    // (round-4 cross-model review, PR #66).
                    if prev == Some(v) {
                        break;
                    }
                    bounded_push(&mut values, SweepValue::Float(v))?;
                    prev = Some(v);
                    v += step;
                }
                values
            }
        }
    } else {
        let mut values = Vec::new();
        for s in spec.split(',') {
            let v = if let Some((n, scale)) = parse_decimal_exact(s) {
                SweepValue::Decimal(n, scale)
            } else {
                // Same finite check as the range path's parse_finite
                // -- s.parse::<f64>() succeeds (not an Err) for
                // "inf"/"nan" and an overflowing literal like "1e400"
                // (which rounds to infinity rather than failing to
                // parse), so those must be rejected explicitly or
                // they'd reach run_sweep as an unusable PostScript
                // value instead of failing argument parsing (round-4
                // cross-model review, PR #66).
                let v: f64 = s
                    .trim()
                    .parse()
                    .ok()
                    .filter(|v: &f64| v.is_finite())
                    .ok_or_else(|| format!("invalid number in sweep spec {spec:?}: {s:?}"))?;
                SweepValue::Float(v)
            };
            values.push(v);
        }
        values
    };
    if values.is_empty() {
        return Err(format!("empty sweep: {spec:?}"));
    }
    if values.len() > MAX_SWEEP {
        return Err(format!(
            "sweep produces {} values, over the {MAX_SWEEP}-frame limit",
            values.len()
        ));
    }
    Ok(values)
}

/// Same grammar as [`parse_sweep_spec`] but native `i64`/`i128`
/// arithmetic throughout, for `--sweep-seed` (see that function's doc
/// comment for why `f64` is avoided, and why the frame count is
/// bounded inside the generating loop rather than precomputed).
fn parse_seed_spec(spec: &str) -> Result<Vec<i64>, String> {
    let parse_one = |s: &str| -> Result<i64, String> {
        s.trim()
            .parse()
            .map_err(|_| format!("invalid seed in {spec:?}: {s:?} (must be an integer)"))
    };
    let values = if spec.contains(':') {
        let parts: Vec<&str> = spec.split(':').collect();
        let (a, b, step) = match parts.as_slice() {
            [a, b] => (parse_one(a)?, parse_one(b)?, 1i64),
            [a, b, s] => (parse_one(a)?, parse_one(b)?, parse_one(s)?),
            _ => {
                return Err(format!(
                    "invalid range: {spec:?} (expected A:B or A:B:STEP)"
                ));
            }
        };
        if step <= 0 {
            return Err(format!("invalid range: {spec:?} (STEP must be > 0)"));
        }
        if a > b {
            return Err(format!("invalid range: {spec:?} (A must be <= B)"));
        }
        let mut values = Vec::new();
        let mut v: i128 = a.into();
        let (b128, step128): (i128, i128) = (b.into(), step.into());
        while v <= b128 {
            if values.len() >= MAX_SWEEP {
                return Err(format!(
                    "sweep produces more than {MAX_SWEEP} values, over the {MAX_SWEEP}-frame limit"
                ));
            }
            // Safe: the loop invariant keeps v within [a, b], both
            // valid i64 (checked above), so this never truncates.
            values.push(v as i64);
            v += step128;
        }
        values
    } else {
        spec.split(',')
            .map(parse_one)
            .collect::<Result<Vec<i64>, String>>()?
    };
    if values.is_empty() {
        return Err(format!("empty sweep: {spec:?}"));
    }
    if values.len() > MAX_SWEEP {
        return Err(format!(
            "sweep produces {} values, over the {MAX_SWEEP}-frame limit",
            values.len()
        ));
    }
    Ok(values)
}

/// Format a swept `--sweep NAME=` value for both the `/NAME <v> def`
/// preamble and the per-frame stdout line. `Decimal` prints exactly
/// via [`format_decimal`] (an integer-valued decimal, e.g. `5.00`,
/// prints bare as `5`). `Float` (the scientific-notation fallback
/// path only) rounds to 12 decimals to hide binary noise, same as
/// `Decimal` never needs to.
fn format_sweep_value(v: SweepValue) -> String {
    match v {
        SweepValue::Decimal(n, scale) => format_decimal(n, scale),
        // Reached only when a literal overflows parse_decimal_exact's
        // own 30-digit-shift cap (a magnitude/precision far beyond
        // any realistic sweep parameter) -- Rust's shortest-round-
        // trip Display is the honest value for that, not a fixed
        // rounding that would just reintroduce round 3's bug one
        // level further out.
        SweepValue::Float(v) => format!("{v}"),
    }
}

/// Exit status of a run that stopped on an argument that is not valid UTF-8
/// (#1597): a usage error, the one the MCP server already answers with.
const EXIT_USAGE: u8 = 2;

/// Why the command line was refused, and the status the run ends with. Every
/// older message ends the run with 1; a non-UTF-8 argument ends it with
/// [`EXIT_USAGE`].
struct UsageError {
    msg: String,
    code: u8,
}

impl UsageError {
    /// `what` (an option, a flag's value) is not valid UTF-8, and has to be.
    fn not_utf8(what: &str, arg: &OsStr) -> Self {
        UsageError {
            msg: format!("{what} is not valid UTF-8: {arg:?}"),
            code: EXIT_USAGE,
        }
    }
}

impl From<String> for UsageError {
    fn from(msg: String) -> Self {
        UsageError { msg, code: 1 }
    }
}

impl From<&str> for UsageError {
    fn from(msg: &str) -> Self {
        msg.to_string().into()
    }
}

/// Every argument as text, for a command that has no use for bytes: the
/// first one that is not UTF-8 is the error.
fn text_args(args: &[OsString]) -> Result<Vec<String>, UsageError> {
    args.iter()
        .map(|a| {
            a.to_str()
                .map(str::to_string)
                .ok_or_else(|| UsageError::not_utf8("an argument", a))
        })
        .collect()
}

/// End a subcommand's run on a command line it refused: its message, no usage
/// text (its own help names the usage), and the status the error carries.
fn usage_failure(cmd: &str, e: UsageError) -> ExitCode {
    eprintln!("pscat {cmd}: {}", e.msg);
    ExitCode::from(e.code)
}

/// Whether an argument starts with `-`, which an `OsStr` can say without
/// being text.
fn starts_with_dash(arg: &OsStr) -> bool {
    arg.as_encoded_bytes().first() == Some(&b'-')
}

/// The command line as `OsString`s, with the two ways to take a flag's value:
/// as text (it is an error if it is not UTF-8) or as a path (any bytes).
struct CliArgs {
    rest: std::iter::Peekable<std::vec::IntoIter<OsString>>,
}

impl CliArgs {
    fn new(args: impl IntoIterator<Item = OsString>) -> Self {
        CliArgs {
            rest: args.into_iter().collect::<Vec<_>>().into_iter().peekable(),
        }
    }

    fn next(&mut self) -> Option<OsString> {
        self.rest.next()
    }

    fn next_if(&mut self, f: impl FnOnce(&OsString) -> bool) -> Option<OsString> {
        self.rest.next_if(f)
    }

    /// The value after `flag`, as text. `missing` is the message if there is none.
    fn text(&mut self, flag: &str, missing: &str) -> Result<String, UsageError> {
        let value = self.rest.next().ok_or(missing)?;
        value
            .into_string()
            .map_err(|v| UsageError::not_utf8(&format!("the value after {flag}"), &v))
    }

    /// The path after a flag: bytes, whatever they are.
    fn path(&mut self, missing: &str) -> Result<PathBuf, UsageError> {
        Ok(PathBuf::from(self.rest.next().ok_or(missing)?))
    }
}

fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Options, UsageError> {
    let mut options = Options::new();
    let mut args = CliArgs::new(args);
    while let Some(arg) = args.next() {
        // An argument that is not UTF-8 can only be the input file, which is
        // bytes (#1597). Every option and every option value is text, so a
        // non-UTF-8 argument that starts with `-` is refused outright.
        let arg = match arg.into_string() {
            Ok(arg) => arg,
            Err(raw) => {
                if starts_with_dash(&raw) {
                    return Err(UsageError::not_utf8("an option", &raw));
                }
                if options.file.is_some() {
                    return Err("more than one input file given".into());
                }
                options.file = Some(PathBuf::from(raw));
                continue;
            }
        };
        if arg.starts_with('-') && arg != "-" {
            options.seen_flags.push(arg.clone());
        }
        match arg.as_str() {
            "-h" | "--help" => {
                print_usage();
                exit_after_printing();
            }
            "-V" | "--version" => {
                println!("pscat {}", env!("PSCAT_VERSION"));
                exit_after_printing();
            }
            "--fonts" => {
                for name in pscat::font::available_fonts() {
                    println!("{name}");
                }
                // Where they came from: `#` lines, never a face name.
                for line in pscat::fontpacks::status_lines() {
                    println!("{line}");
                }
                exit_after_printing();
            }
            "--capabilities" => {
                // Filters follow the flag and are read only here, so a stray
                // `--name` elsewhere stays an unknown option (#1079).
                let mut filter = pscat::capabilities::CapabilityFilter::default();
                while let Some(flag) = args
                    .next_if(|a| {
                        matches!(
                            a.to_str(),
                            Some("--name" | "--kind" | "--source" | "--brief")
                        )
                    })
                    .map(|a| a.to_string_lossy().into_owned())
                {
                    if flag == "--brief" {
                        filter.brief = true;
                        continue;
                    }
                    let value = match args
                        .next_if(|v| !v.to_str().is_some_and(|v| v.starts_with("--")))
                    {
                        Some(v) => v.into_string().map_err(|v| {
                            UsageError::not_utf8(
                                &format!("the value after --capabilities {flag}"),
                                &v,
                            )
                        })?,
                        None => {
                            return Err(format!("missing value after --capabilities {flag}").into());
                        }
                    };
                    match flag.as_str() {
                        "--name" => filter.names.push(value),
                        "--kind" => filter.kind = Some(value),
                        _ => filter.source = Some(value),
                    }
                }
                println!("{}", pscat::capabilities::payload_json_filtered(&filter)?);
                exit_after_printing();
            }
            "-e" | "--eval" => {
                options.eval = Some(args.text("-e", "missing expression after -e")?);
            }
            "--headless" => options.headless = true,
            "--pstack-on-error" => options.pstack_on_error = true,
            "--progress" => options.progress = true,
            "--profile" => options.profile = true,
            "--profile-json" => {
                options.profile = true;
                options.profile_json = true;
                // The path is optional, and a program file may follow, so
                // only an argument ending in `.json` is taken as the path.
                if let Some(path) = args.next_if(|a| is_json_path(a)) {
                    // Resolved through the write roots, which take text.
                    options.profile_json_path = Some(
                        path.into_string()
                            .map_err(|p| UsageError::not_utf8("the --profile-json path", &p))?,
                    );
                }
            }
            "--profile-graph" => {
                options.profile = true;
                options.profile_graph = true;
            }
            "--profile-ops" => {
                options.profile = true;
                options.profile_ops = true;
            }
            "--profile-top" => {
                let n = args.text("--profile-top", "missing value after --profile-top")?;
                options.profile_top = Some(n.parse().map_err(|_| {
                    format!("invalid --profile-top value: {n} (expected a whole number; 0 = all)")
                })?);
            }
            "--exit-with-parent" => {
                let n = args.text("--exit-with-parent", "missing PID after --exit-with-parent")?;
                options.exit_with_parent = Some(parent_pid_arg(&n)?);
            }
            "--dpi" => {
                let n = args.text("--dpi", "missing value after --dpi")?;
                options.dpi = n
                    .parse()
                    .ok()
                    .filter(|&d: &f32| (9.0..=1200.0).contains(&d))
                    .ok_or_else(|| format!("invalid --dpi value: {n} (expected 9..1200)"))?;
            }
            flag @ ("--max-steps" | "--max-time" | "--max-memory") => {
                let n = args.text(flag, &format!("missing value after {flag}"))?;
                limit_flag(&mut options.limits, flag, &n)?;
            }
            "--clock" => {
                let v = args.text("--clock", "missing value after --clock")?;
                options.clock_fixed = parse_clock(&v)?;
            }
            "--cmyk" => {
                let v = args.text("--cmyk", "missing value after --cmyk")?;
                options.cmyk = pscat::cmyk::CmykModel::from_name(&v).ok_or_else(|| {
                    format!("invalid --cmyk value: {v} (expected formula or ink)")
                })?;
            }
            "--call" => {
                let name = args.text("--call", "missing procedure name after --call")?;
                if options.call.is_some() {
                    return Err("--call given twice (one procedure per run)".into());
                }
                if !is_identifier(&name) {
                    return Err(
                        format!("invalid --call name: {name:?} (expected an identifier)").into(),
                    );
                }
                options.call = Some(name);
            }
            "--define" => {
                let spec = args.text("--define", "missing NAME=VALUE after --define")?;
                options.defines.push(parse_define(&spec)?);
            }
            "--hit" => {
                let spec = args.text("--hit", "missing X,Y after --hit")?;
                options.hits.push(parse_hit(&spec)?);
            }
            "--text-json" => {
                options.text_json = Some(args.path("missing FILE after --text-json")?);
            }
            "--max-pixels" => {
                let n = args.text("--max-pixels", "missing value after --max-pixels")?;
                let max: u64 = n.parse().map_err(|_| {
                    format!(
                        "invalid --max-pixels value: {n} (expected a whole number; 0 = no limit)"
                    )
                })?;
                options.max_pixels = (max > 0).then_some(max);
            }
            "--max-write-bytes" => {
                let n = args.text("--max-write-bytes", "missing value after --max-write-bytes")?;
                let bytes = parse_byte_count(&n).ok_or_else(|| {
                    format!(
                        "invalid --max-write-bytes value: {n} (expected bytes, or a number \
                         with a k, m or g suffix; 0 = no limit)"
                    )
                })?;
                options.max_write_bytes = Some((bytes > 0).then_some(bytes));
            }
            "--allow-write" => {
                let dir = args.path("missing directory after --allow-write")?;
                options.allow_write.push(dir);
            }
            "--gpu-preview" => {
                pscat::set_gpu_preview(true)?;
            }
            "--bands" => {
                let n = args.text("--bands", "missing value after --bands")?;
                options.bands = Some(bands::parse_count(&n)?);
            }
            "--band-rows" => {
                let n = args.text("--band-rows", "missing value after --band-rows")?;
                options.band_rows = Some(bands::parse_rows(&n)?);
            }
            "--read-root" => {
                let dir = args.path("missing directory after --read-root")?;
                options.read_roots.get_or_insert_with(Vec::new).push(dir);
            }
            "--confine-reads" => {
                options.read_roots.get_or_insert_with(Vec::new);
            }
            "--png" => {
                options.png = Some(args.path("missing path after --png")?);
            }
            "--svg" => {
                options.svg = Some(args.path("missing path after --svg")?);
            }
            "--pdf" => {
                options.pdf = Some(args.path("missing path after --pdf")?);
            }
            "--spool" => {
                options.spool = Some(args.path("missing directory after --spool")?);
            }
            "--halftone" => options.halftone = true,
            "--transparent" => options.transparent = true,
            "--svg-text" => options.svg_text = true,
            "--meta" => {
                let pair = args.text("--meta", "missing KEY=VALUE after --meta")?;
                options
                    .meta
                    .set_pair(&pair)
                    .map_err(|e| format!("--meta {pair}: {e} (expected KEY=VALUE)"))?;
            }
            "--no-meta" => options.no_meta = true,
            "--pdf-text" => options.pdf_text = true,
            "--text-as-paths" => options.text_as_paths = true,
            "-i" | "--interactive" => options.interactive = true,
            "--lint" => options.lint = true,
            // Strict *is* lint, with findings promoted to fatal — set
            // both so the mode-exclusion checks in `main` (which all
            // test `options.lint`) apply unchanged.
            "--lint-strict" => {
                options.lint = true;
                options.lint_strict = true;
            }
            "--selftest" => {
                options.selftest = Some(args.path("missing file after --selftest")?);
            }
            // Discovery for scripts/selftest.sh. A `grep '^%%SelfTest:'`
            // can't tell a real marker from one inside a multiline
            // PostScript string, which the parser deliberately ignores —
            // so the two disagreed, and CI rejected a file shape the
            // parser supports (Codex review, round 4). Asking the parser
            // is the only way to keep them from drifting.
            "--selftest-list" => {
                options.selftest_list = Some(args.path("missing file after --selftest-list")?);
            }
            "--speed" => {
                let n = args.text("--speed", "missing value after --speed")?;
                options.steps_per_frame = n
                    .parse()
                    .ok()
                    .filter(|&n| n > 0)
                    .ok_or_else(|| format!("invalid --speed value: {n}"))?;
            }
            "--page" => {
                let spec = args.text("--page", "missing WxH after --page")?;
                let (w, h): (u32, u32) = spec
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                    .ok_or_else(|| format!("invalid --page value: {spec} (expected WxH)"))?;
                // 8000² ≈ a 256 MB canvas — plenty, and it keeps a typo'd
                // page size from attempting a multi-gigabyte allocation.
                if !(1..=8000).contains(&w) || !(1..=8000).contains(&h) {
                    return Err(format!("--page dimensions must be 1..8000, got {spec}").into());
                }
                options.page = (w, h);
                options.page_source = PageSizeSource::Explicit;
            }
            "--bbox" => options.bbox = true,
            "--sweep-seed" => {
                let spec = args.text("--sweep-seed", "missing SPEC after --sweep-seed")?;
                options.sweep_seed = Some(parse_seed_spec(&spec)?);
            }
            "--sweep" => {
                let spec = args.text("--sweep", "missing NAME=SPEC after --sweep")?;
                let (name, rest) = spec
                    .split_once('=')
                    .ok_or_else(|| format!("invalid --sweep value: {spec} (expected NAME=SPEC)"))?;
                if !is_identifier(name) {
                    return Err(
                        format!("invalid --sweep name: {name:?} (expected an identifier)").into(),
                    );
                }
                let values = parse_sweep_spec(rest)?;
                options.sweep_param = Some((name.to_string(), values));
            }
            "--contact-sheet" => {
                options.contact_sheet = Some(args.path("missing path after --contact-sheet")?);
            }
            "--grid" => {
                let spec = args.text("--grid", "missing COLSxROWS after --grid")?;
                let (c, r): (u32, u32) = spec
                    .split_once('x')
                    .and_then(|(c, r)| Some((c.parse().ok()?, r.parse().ok()?)))
                    .ok_or_else(|| format!("invalid --grid value: {spec} (expected COLSxROWS)"))?;
                // Bounded by MAX_SWEEP on each axis, not just nonzero: a
                // grid axis larger than the frame cap can never be
                // useful, and this keeps `cols * rows` (checked against
                // the frame count in run_sweep) from overflowing u32 on
                // a fat-fingered `--grid 70000x70000`.
                if !(1..=MAX_SWEEP as u32).contains(&c) || !(1..=MAX_SWEEP as u32).contains(&r) {
                    return Err(
                        format!("--grid dimensions must be 1..{MAX_SWEEP}, got {spec}").into(),
                    );
                }
                options.grid = Some((c, r));
            }
            // A bare `-` is the stdin pseudo-file, not an option.
            _ if arg.starts_with('-') && arg != "-" => {
                return Err(format!("unknown option: {arg}").into());
            }
            _ => {
                if options.file.is_some() {
                    return Err("more than one input file given".into());
                }
                options.file = Some(PathBuf::from(arg));
            }
        }
    }
    if options.no_meta && !options.meta.entries().is_empty() {
        return Err("--meta and --no-meta contradict each other; give one".into());
    }
    // Before any mode runs or writes: a name for another known image or
    // document type is refused, not written with the wrong bytes (#938).
    for (flag, path, format) in [
        ("--png", &options.png, subcmd::Format::Png),
        ("--svg", &options.svg, subcmd::Format::Svg),
        ("--pdf", &options.pdf, subcmd::Format::Pdf),
        // Always a PNG, whatever the name (#947).
        (
            "--contact-sheet",
            &options.contact_sheet,
            subcmd::Format::Png,
        ),
    ] {
        if let Some(path) = path {
            subcmd::check_output_name(flag, path, format)?;
        }
    }
    Ok(options)
}

fn print_usage() {
    println!("usage: pscat [options] [file.ps | -]");
    println!("       pscat fonts install|list|remove   (font packs; `pscat fonts help`)");
    println!();
    println!("Runs file.ps in a live window (watch it draw), or a REPL if no file.");
    println!("'-' reads the program from stdin (use with --png/--svg/--pdf/--headless).");
    println!("With none of those or -e, a file opens a live window. A written file is");
    println!("reported on stderr (`pscat: wrote FILE`); stdout is the program's own output.");
    println!();
    println!("  -h, --help          show this text and exit");
    println!("  -V, --version       print \"pscat X.Y.Z\" and exit");
    println!("  -e, --eval 'code'   evaluate a snippet headlessly and exit");
    println!("  -i, --interactive   REPL + live window: type PostScript, watch it draw");
    println!("                      (an optional file.ps runs first as a prelude)");
    println!("      --headless      run the file without a window");
    println!("      --png PATH      write the final canvas as a PNG (implies --headless)");
    println!("      --speed N       interpreter steps per frame (default 100)");
    println!("      --page WxH      canvas size in points (default: an EPSF file's %%BoundingBox,");
    println!("                      else 612x792, US Letter); always wins");
    println!("      --bbox          take the page from any file's %%BoundingBox, not only an EPSF");
    println!("                      file's (%!PS-Adobe-3.0 EPSF-3.0)");
    println!("      --svg PATH      write the page(s) as SVG (implies --headless)");
    println!("      --svg-text      with --svg: write Helvetica, Times and Courier text as");
    println!("                      selectable <text> rather than glyph outlines (smaller;");
    println!("                      the viewer draws it in a metric-compatible face)");
    println!("      --pdf PATH      write the document as PDF (implies --headless)");
    println!("                      Text is selectable, searchable text in embedded subset");
    println!("                      fonts; faces that forbid embedding, Type 1 and Type 3");
    println!("                      fonts from a program and charpath stay outlines");
    println!("      --text-as-paths with --pdf: draw every glyph as its outline (no fonts in");
    println!("                      the file), as pscat did before 0.7.1");
    println!("      --pdf-text      with --pdf: text as text, the default; accepted so older");
    println!("                      scripts keep working, it changes nothing");
    println!("      --dpi N         device resolution (default 72 = 1 pixel per point)");
    println!("      --spool DIR     watch DIR and render each .ps/.eps that lands there");
    println!(
        "      --transparent   leave the page background transparent (PNG alpha, SVG without backdrop; needs --png/--svg/--pdf)"
    );
    println!("      --halftone      screen the raster like a mono laser printer (window/PNG)");
    println!("      --cmyk MODEL    how DeviceCMYK colours become RGB: formula (the default,");
    println!("                      1-c times 1-k) or ink (pscat's press-ink model, closer to");
    println!(
        "                      Ghostscript and Adobe); PostScript: << /UseFastColor B >> setpagedevice"
    );
    println!("      --meta KEY=VALUE  add an entry to the file's provenance metadata (PNG iTXt,");
    println!("                      SVG <metadata>, PDF Info), repeatable, e.g.");
    println!("                      --meta Generator=\"Claude Code\" --meta Model=<model id>");
    println!("      --no-meta       write no metadata, not even the default `pscat X.Y.Z`");
    println!("                      (PNG Software, SVG generator, PDF Producer)");
    println!("      --pstack-on-error  print the operand stack after an error");
    println!("      --progress      print `pscat: progress pages=N` to stderr as each page");
    println!("                      is finished (headless runs)");
    println!("      --profile       after a headless run, print to stderr each named procedure's");
    println!("                      call count and inclusive and exclusive wall time, sorted");
    println!("                      by exclusive time (top 20). A procedure counts under the");
    println!("                      name it was called through; recursion counts inclusive");
    println!("                      time once. Slows a run (each call reads the clock twice).");
    println!("                      Not with --bands, sweeps, --spool or the window");
    println!("      --profile-top N rows --profile prints (0 = all)");
    println!("      --profile-json [PATH]  --profile as one line of JSON. With a PATH ending in");
    println!("                      .json, write it there instead (needs --allow-write)");
    println!(
        "      --profile-ops   --profile also lists time inside each built-in operator (`fill`"
    );
    println!("                      against `add`...). Two clock reads per operator: a bigger");
    println!("                      slowdown, so the procedure times inflate too");
    println!("      --profile-graph --profile also lists caller -> callee edges with the time");
    println!("                      spent along each (with --profile-top and --profile-json)");
    println!("      --exit-with-parent PID  stop once PID is no longer pscat's parent");
    println!("                      (Unix; pscat-mcp passes its own pid to every render)");
    println!("      --max-steps N   stop a program after N interpreter steps (0 = no limit).");
    println!("                      Reading a whole file (`file`, `run`) charges one step per KiB");
    println!("      --max-time SECS stop a program after SECS of wall-clock time (0 = no limit)");
    println!("      --clock MODE    what `realtime` and `usertime` read: `wall` (the default) or");
    println!("                      `fixed:MS`, which makes both return MS milliseconds on every");
    println!("                      read, so a render that seeds from the clock is reproducible");
    println!("                      (also across --bands). Time stands still: a program that");
    println!("                      waits for the clock to move runs until --max-time, which");
    println!("                      still counts real time. Not with --spool");
    println!("      --call NAME     after the program runs, draw one frame of it: set the");
    println!("                      --define inputs, run its /init if it has one, then its");
    println!("                      procedure NAME (usually `redraw`) on a fresh page, save and");
    println!("                      restore around it (docs/guides/interactive-programs.md).");
    println!("                      Needs --png, --svg, --pdf, --headless or -e. The program,");
    println!("                      /init and the call each get the --max-* budget");
    println!("      --define NAME=VALUE  with --call, an input the program reads as /NAME: an");
    println!("                      integer or real if VALUE reads as one, else a string");
    println!("                      (repeatable; set after the program's own defaults)");
    println!("      --hit X,Y       after the run (and --call), print `X,Y:` and the names of");
    println!("                      the hit regions (`/name hitregion`) that hold the device");
    println!("                      point X,Y: pixels from the left, down from the top; topmost");
    println!(
        "                      first. Repeatable; needs --png, --svg, --pdf, --headless or -e"
    );
    println!("      --text-json FILE  after the run (and --call), write the text the page");
    println!("                      drew to FILE as JSON: each string with its font, size,");
    println!("                      angle, line box and ink box [x0,y0,x1,y1] (pixels, y");
    println!("                      down), in drawing order; \"strings\" is the last page,");
    println!("                      \"pages\" every page. Text clipped away is not listed.");
    println!("                      Needs --png, --svg, --pdf, --headless or -e");
    println!("      --max-pixels N  refuse a page of more than N device pixels, the first one");
    println!("                      or one the program's setpagedevice asks for (0 = no limit)");
    println!("      --max-memory MIB  stop a program that grows the heap by more than MIB");
    println!("                      (0 = no limit). A stopped run exits non-zero with");
    println!(
        "                      `limitexceeded (steps|time|memory)`; `stopped` can't catch it."
    );
    println!("                      The limits apply to each program run: every --spool job");
    println!("                      and sweep frame gets the whole budget, and so does every");
    println!("                      --bands band for steps and time (the tool");
    println!("                      subcommands, e.g. `pscat handwrite`, take them too). A job");
    println!("                      in the window or spool runs at the window's pace, so");
    println!("                      --max-time counts that pace, not just compute");
    println!("      --allow-write DIR  let the program write files inside DIR (repeatable):");
    println!("                      `(DIR/f) (w) file`, `(a) file`, writereals, renamefile,");
    println!("                      deletefile.");
    println!("                      Off by default; paths outside, `..` and symlinks out");
    println!("                      are invalidfileaccess. %stdout/%stderr need no flag");
    println!("      --max-write-bytes N  with --allow-write, stop a program that writes more");
    println!("                      than N bytes to files: N is bytes or takes a k, m or g");
    println!("                      suffix (1g = 1 GiB, the default); 0 = no limit. The");
    println!("                      write raises `limitcheck`, which `stopped` can catch.");
    println!("                      With --bands, all the bands spend one budget");
    println!("      --bands N       render the PNG on N threads (1..64; PNG only). The page");
    println!("                      is cut into horizontal bands, by default 2 per thread and");
    println!("                      none under 8 rows, that the threads take from a queue,");
    println!("                      then stitched. Each band runs the whole program with");
    println!("                      /BandIndex, /BandCount and /BandBBox (that band's) defined,");
    println!("                      so a program that reads them skips work outside its rows;");
    println!("                      one that doesn't pays for the whole program per band. The");
    println!("                      result is identical to a plain --png render unless the");
    println!("                      program reads the clock (--clock fixed:MS makes it so).");
    println!("                      Steps and time limits apply per");
    println!("                      band, --max-memory and --max-write-bytes to all bands");
    println!("                      together; --allow-write works with --bands, but every band");
    println!("                      runs the whole program, so its file writes happen once per");
    println!("                      band, unordered (guard them with BandIndex 0 eq). The first");
    println!("                      band to hit a limit stops the queue. The band names are in");
    println!("                      userdict and differ per band: leave them out of anything");
    println!("                      that hashes or serialises userdict (a cache key) or");
    println!("                      walks it with forall. --lint works with --bands: it checks");
    println!("                      band 0 (the top band) for page count, gsave and stack");
    println!("                      leaks, and the stitched page for a blank one, and says so");
    println!("                      (a program that branches on /BandIndex may leak in");
    println!("                      another band; lint won't see it)");
    println!("      --gpu-preview   run compiled kernelimage procedures on the GPU, in f32: a");
    println!("                      fast, approximate preview (not bit-identical; errors not");
    println!("                      checked). Needs a build with the `gpu` feature. Under");
    println!("                      --max-time/--max-steps the limits are checked before each");
    println!("                      GPU dispatch (65536 pixels); GPU loop trips are capped at");
    println!("                      2^20 per pixel, not counted as steps");
    println!("      --band-rows R   with --bands, cut the page into bands about R device rows");
    println!("                      tall instead (ceil(height/R) bands of equal height)");
    println!("      --read-root DIR let the program read files only inside DIR (repeatable):");
    println!("                      `(f) (r) file`, run, readreals, filenameforall. Reads are");
    println!("                      open by default; with this, paths outside, `..` and");
    println!("                      symlinks out are invalidfileaccess (the embedded lib/");
    println!("                      stays readable). pscat-mcp passes it to every render");
    println!("      --confine-reads as --read-root, with no directories: only the embedded lib/");
    println!("      --lint          check the finished run for common mistakes (implies");
    println!("                      --headless); a blank page, an unbalanced gsave, stuff");
    println!("                      left on the stack, an operator name redefined as a");
    println!("                      plain value (silence with a `%lint: allow");
    println!("                      shadowed-operator` comment) — printed to stderr,");
    println!("                      doesn't affect the exit code");
    println!("      --lint-strict   as --lint, but exit non-zero if anything is found");
    println!("      --selftest FILE run FILE's %%SelfTest blocks and exit (runs alone)");
    println!("      --selftest-list FILE   print FILE's %%SelfTest block names, then exit");
    println!("      --fonts         list every findfont-reachable face and alias, then exit");
    println!(
        "                      (`#` lines after: pinned pack release, installed packs, overrides)"
    );
    println!(
        "                      your own fonts: put .ttf/.otf/.ttc files in fonts/catalog/<dir>/"
    );
    println!("                      (current directory, $PSCAT_HOME, the per-user data directory");
    println!("                      or beside the binary); `/<FileStem> findfont` then finds them");
    println!(
        "      --capabilities  print the agent-usable art catalog (fonts, palettes, templates, procedures) as JSON, then exit"
    );
    println!("                      narrow it by following with any of: --name NAME (repeatable),");
    println!("                      --kind KIND (font, type3_face, palette, template, procedure,");
    println!("                      operator, dial), --source FILE (paintkit, lib/paintkit.ps,");
    println!("                      systemdict), --brief (name, kind, source, one sentence)");
    println!();
    println!("Sweeps (render file.ps once per value, needing --png and/or --contact-sheet):");
    println!("      --sweep-seed SPEC   reseed with each value in turn (A:B, A:B:STEP, or");
    println!("                          A,B,C); overrides every srand call, so it works on");
    println!("                          found art unmodified; also seeds noise (noiseseed)");
    println!("                          unless the program calls noiseseed itself");
    println!("      --sweep NAME=SPEC   define /NAME to each value in turn before running;");
    println!("                          the source must look it up itself, e.g.");
    println!("                          /NAME where {{ pop NAME }} {{ 0 }} ifelse");
    println!("      --contact-sheet PATH   composite every sweep frame into one grid PNG");
    println!("      --grid COLSxROWS    grid shape for --contact-sheet (default: square-ish)");
    println!();
    println!("Subcommands (pscat SUBCOMMAND --help for each one's options):");
    println!("  pscat handwrite \"text\"       a string in, a handwriting-style PNG out");
    println!("  pscat typewrite [FILE]       a text file in, a typewritten PNG/PDF out");
    println!("  pscat photo-etch photo.jpg   a JPEG in, a line engraving (PNG/SVG/PDF) out");
    println!(
        "  pscat sheet a.ps b.ps ...    labelled review sheet: files or sweeps at several sizes, one PNG"
    );
    println!(
        "  pscat lib install DIR        copy a library of your own to lib/NAME/ in the per-user"
    );
    println!(
        "                               data directory, so (lib/NAME/x.ps) run finds it anywhere;"
    );
    println!("                               pscat lib list shows the installed packages,");
    println!("                               pscat lib remove NAME deletes one");
    println!("  pscat mcp                    the MCP server on stdin/stdout (same as pscat-mcp)");
    println!();
    println!("Environment (where pscat finds lib/ and fonts; the full search order is in");
    println!("docs/guides/getting-started.md, \"Where pscat finds its files\"):");
    println!(
        "  PSCAT_HOME             a pscat tree holding lib/ and fonts/catalog/ (old name PSCAT_ROOT)"
    );
    println!(
        "  PSCAT_LIB              one directory that stands in for lib/, so $PSCAT_LIB/artkit.ps"
    );
    println!(
        "                         serves (lib/artkit.ps) run; a single directory, not a path list"
    );
    println!(
        "  PSCAT_TRACE_RESOURCES  1: print on stderr which copy served each file a program loads"
    );
    println!("  The lib/ search order is $PSCAT_LIB, $PSCAT_HOME, the current directory, the");
    println!("  per-user data directory, the binary's directory, then the copy built into pscat.");
}

/// Write out the files the program left open (issue #762), and say so when
/// that fails: a disk-full that surfaces only now must not exit 0. Every
/// normal exit of a run calls this; `Drop for Interp` is the backstop.
fn flush_outputs_or_report(interp: &mut Interp) -> bool {
    match interp.flush_outputs() {
        Ok(()) => true,
        Err(e) => {
            eprintln!("pscat: could not write a file the program left open: {e}");
            false
        }
    }
}

/// The REPL's end: flush, then exit success (or failure if a flush failed).
fn repl_exit(interp: &mut Interp) -> ExitCode {
    if flush_outputs_or_report(interp) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn repl(interp: &mut Interp, options: &Options) -> ExitCode {
    println!(
        "pscat {} — PostScript interpreter (headless canvas; graphics ops draw off-screen)",
        env!("PSCAT_VERSION")
    );
    println!("Type PostScript; 'quit' or Ctrl-D exits. The prompt shows operand-stack depth.");
    let stdin = io::stdin();
    let mut buffer = LineBuffer::new();
    loop {
        if buffer.is_mid_input() {
            // Mid-procedure or mid-string: keep reading.
            print!("...> ");
        } else {
            let depth = interp.operand_stack().len();
            if depth == 0 {
                print!("PS> ");
            } else {
                print!("PS<{depth}> ");
            }
        }
        flush_stdout();
        // Nobody is reading the prompts or results any more: stop, rather
        // than wait on a stdin that may never end (#1059).
        if stdout_is_closed() {
            return repl_exit(interp);
        }

        let mut line = String::new();
        match stdin.lock().read_line(&mut line) {
            Ok(0) => {
                println!();
                return repl_exit(interp);
            }
            Ok(_) => {
                let Some(source) = buffer.push_line(&line) else {
                    continue;
                };
                if let Err(e) = interp.run_str(&source) {
                    if matches!(e, PsError::Io) && interp.stdout_epipe_error() {
                        note_stdout_closed();
                        return repl_exit(interp);
                    }
                    print_error(interp, &e);
                    if options.pstack_on_error {
                        print_pstack(interp);
                    }
                }
                if interp.quit_requested() {
                    return repl_exit(interp);
                }
            }
            Err(e) => {
                eprintln!("pscat: read error: {e}");
                flush_outputs_or_report(interp);
                return ExitCode::FAILURE;
            }
        }
    }
}

#[cfg(test)]
mod window_notice_tests {
    use super::window_without_terminal;

    #[test]
    fn only_a_run_with_no_terminal_at_either_end_gets_the_notice() {
        // An agent's shell: stdin /dev/null or a pipe, stdout captured.
        assert!(window_without_terminal(false, false));
        // A person at a shell: any terminal means someone may be looking.
        assert!(!window_without_terminal(true, true));
        assert!(!window_without_terminal(true, false), "pscat f.ps | cat");
        assert!(!window_without_terminal(false, true), "cat f.ps | pscat -");
    }
}

#[cfg(test)]
mod sweep_tests {
    use super::*;

    fn dec(v: SweepValue) -> String {
        format_sweep_value(v)
    }

    #[test]
    fn decimal_exact_reads_plain_and_scientific_literals() {
        assert_eq!(parse_decimal_exact("5"), Some((5, 0)));
        assert_eq!(parse_decimal_exact("-3.25"), Some((-325, 2)));
        assert_eq!(parse_decimal_exact(".5"), Some((5, 1)));
        assert_eq!(
            parse_decimal_exact("9007199254740993"),
            Some((9007199254740993, 0))
        );
        assert_eq!(parse_decimal_exact("1e10"), Some((10000000000, 0)));
        assert_eq!(parse_decimal_exact("1e-20"), Some((1, 20)));
        assert_eq!(
            parse_decimal_exact("-9.999999999e-1"),
            Some((-9999999999, 10))
        );
        // "inf"/"nan" and non-numeric text have no such representation
        // -- the caller falls back to f64 for these.
        assert_eq!(parse_decimal_exact("inf"), None);
        assert_eq!(parse_decimal_exact("abc"), None);
    }

    #[test]
    fn decimal_formatting_round_trips_and_trims() {
        assert_eq!(format_decimal(100, 2), "1"); // 1.00 -> bare integer
        assert_eq!(format_decimal(25, 2), "0.25");
        assert_eq!(format_decimal(-25, 2), "-0.25");
        assert_eq!(format_decimal(1, 10), "0.0000000001");
        assert_eq!(format_decimal(5, 0), "5");
    }

    #[test]
    fn comma_list_parses_in_order() {
        let values = parse_sweep_spec("4,1,9").unwrap();
        assert_eq!(
            values,
            vec![
                SweepValue::Decimal(4, 0),
                SweepValue::Decimal(1, 0),
                SweepValue::Decimal(9, 0)
            ]
        );
    }

    #[test]
    fn range_defaults_to_step_one_and_is_inclusive() {
        let values = parse_sweep_spec("1:4").unwrap();
        let texts: Vec<String> = values.into_iter().map(dec).collect();
        assert_eq!(texts, vec!["1", "2", "3", "4"]);
    }

    #[test]
    fn range_with_explicit_step_is_exact_no_float_drift() {
        // 0.1-style steps are exactly where the old f64 implementation
        // drifted (e.g. landing on 0.7000000000000001); exact decimal
        // arithmetic must not.
        let values = parse_sweep_spec("0:1:0.25").unwrap();
        let texts: Vec<String> = values.into_iter().map(dec).collect();
        assert_eq!(texts, vec!["0", "0.25", "0.5", "0.75", "1"]);
    }

    #[test]
    fn range_rejects_zero_or_negative_step() {
        assert!(parse_sweep_spec("0:1:0").is_err());
        assert!(parse_sweep_spec("0:1:-1").is_err());
    }

    #[test]
    fn range_rejects_a_greater_than_b() {
        assert!(parse_sweep_spec("5:1").is_err());
    }

    #[test]
    fn spec_over_the_cap_errors() {
        let spec = format!("0:{}", MAX_SWEEP);
        assert!(parse_sweep_spec(&spec).is_err());
    }

    /// Regression (cross-model review round 1, PR #66): a huge range
    /// used to eagerly `collect()` before the cap check ran, so a
    /// short spec like this could try to allocate a billion-element
    /// `Vec` instead of erroring immediately. This must return quickly.
    #[test]
    fn a_huge_range_is_rejected_without_allocating_it() {
        assert!(parse_sweep_spec("0:1000000000").is_err());
        assert!(parse_seed_spec("0:1000000000").is_err());
    }

    /// Regression (cross-model review round 2, PR #66): the frame
    /// count used to be precomputed via `((b-a)/step) as usize + 1`,
    /// which panics on `usize::MAX + 1` for a non-finite or maximally
    /// wide range instead of erroring. Must not panic.
    #[test]
    fn non_finite_and_extreme_ranges_error_instead_of_panicking() {
        assert!(parse_sweep_spec("0:inf:1").is_err());
        assert!(parse_sweep_spec("0:nan:1").is_err());
        assert!(parse_seed_spec("-9223372036854775808:9223372036854775807").is_err());
    }

    /// Regression (cross-model review round 2, PR #66): a fixed 1e-9
    /// tolerance on the old float-count formula could include a value
    /// past the declared upper bound (e.g. this spec used to also
    /// generate `X=1`, past the documented inclusive B=0.9999999999).
    /// Exact decimal arithmetic has no tolerance to get wrong.
    #[test]
    fn range_never_generates_past_its_upper_bound() {
        let values = parse_sweep_spec("0:0.9999999999:1").unwrap();
        assert_eq!(values, vec![SweepValue::Decimal(0, 10)]);
    }

    /// Regression (cross-model review round 2, PR #66): combining
    /// very large magnitudes at very different decimal scales could
    /// overflow `i128` during rescale -- must error, not panic.
    #[test]
    fn extreme_scale_mismatch_errors_instead_of_overflowing() {
        assert!(
            parse_sweep_spec("100000000000000000000000000000:1:0.000000000000000000000000000001")
                .is_err()
        );
    }

    /// Regression (cross-model review round 3, PR #66): scientific
    /// notation used to fall back to `f64` and then get truncated by
    /// a fixed 12-decimal rounding on the way out --
    /// `--sweep X=1e-20` silently became `/X 0 def`. Scientific
    /// notation is now read exactly by `parse_decimal_exact`, same as
    /// a plain decimal.
    #[test]
    fn scientific_notation_literal_preserves_exact_value() {
        let values = parse_sweep_spec("1e-20").unwrap();
        assert_eq!(values, vec![SweepValue::Decimal(1, 20)]);
        assert_eq!(dec(values[0]), "0.00000000000000000001");
    }

    /// Regression (cross-model review round 3, PR #66): a scientific-
    /// notation range used to fall back to the `f64` range path,
    /// whose tolerance could admit a value past the declared upper
    /// bound the same way a plain-decimal range once could. Now
    /// routed through the same exact integer path as a plain decimal.
    #[test]
    fn scientific_notation_range_never_generates_past_its_upper_bound() {
        let values = parse_sweep_spec("0e0:9.999999999e-1:1e0").unwrap();
        assert_eq!(values, vec![SweepValue::Decimal(0, 10)]);
    }

    /// Regression (cross-model review round 4, PR #66): an exponent
    /// near i32::MIN underflowed `exp - frac_part.len()` -- a panic
    /// in debug, a silently wrong value in release. Must not panic,
    /// either erroring or falling back cleanly.
    #[test]
    fn extreme_negative_exponent_does_not_panic() {
        let _ = parse_decimal_exact("1.0e-2147483648");
        let _ = parse_sweep_spec("1.0e-2147483648");
    }

    /// Regression (cross-model review round 4, PR #66): a range past
    /// the exact parser's cap where `step` is smaller than an ULP at
    /// that magnitude never advanced `v`, so the loop kept pushing
    /// the same value until it wrongly hit MAX_SWEEP and errored,
    /// instead of producing the one correct (A == B) frame.
    #[test]
    fn stalled_float_range_yields_exactly_one_value() {
        let values = parse_sweep_spec("1e31:1e31").unwrap();
        assert_eq!(values.len(), 1);
    }

    /// Regression (cross-model review round 5, PR #66): the
    /// multiplied-out `a + i as f64 * step` form's intermediate
    /// product could overflow to infinity for an opposite-sign range
    /// spanning near f64's limits, silently dropping the inclusive
    /// upper-bound endpoint even though every real value along the
    /// way (and B itself) is finite.
    #[test]
    fn opposite_sign_extreme_range_includes_its_endpoint() {
        let values = parse_sweep_spec("-1e308:1e308:1e308").unwrap();
        let SweepValue::Float(last) = *values.last().unwrap() else {
            panic!("expected a Float value");
        };
        assert_eq!(last, 1e308, "the declared upper bound must be included");
    }

    /// Regression (cross-model review round 4, PR #66): a comma list
    /// value that falls back to `f64` (past the exact parser's cap)
    /// still accepted "inf"/"nan"/an overflowing literal like "1e400"
    /// -- these must fail argument parsing, not reach run_sweep as an
    /// unusable PostScript value.
    #[test]
    fn comma_list_rejects_non_finite_fallback_values() {
        assert!(parse_sweep_spec("inf").is_err());
        assert!(parse_sweep_spec("nan").is_err());
        assert!(parse_sweep_spec("1e400").is_err());
    }

    #[test]
    fn empty_and_garbage_specs_error() {
        assert!(parse_sweep_spec("").is_err());
        assert!(parse_sweep_spec("abc").is_err());
    }

    #[test]
    fn integer_valued_decimals_format_bare() {
        assert_eq!(dec(SweepValue::Decimal(5, 0)), "5");
        assert_eq!(dec(SweepValue::Decimal(-3, 0)), "-3");
    }

    /// Regression (cross-model review round 2, PR #66): every
    /// parameter value -- list *or* range -- used to route through
    /// `f64`, so an integer above 2^53 silently changed value
    /// (`9007199254740993` became `9007199254740992`). Decimal values
    /// never touch `f64` at all now.
    #[test]
    fn huge_integer_literal_preserves_exact_value() {
        let values = parse_sweep_spec("9007199254740993").unwrap();
        assert_eq!(values, vec![SweepValue::Decimal(9007199254740993, 0)]);
        assert_eq!(dec(values[0]), "9007199254740993");
    }

    /// Regression (cross-model review round 1, PR #66): a literal
    /// value used to go through the same rounding as a computed
    /// range, so `--sweep X=0.0000000001` silently became `/X 0 def`.
    #[test]
    fn fractional_literal_values_print_exactly() {
        let values = parse_sweep_spec("0.0000000001").unwrap();
        assert_eq!(dec(values[0]), "0.0000000001");
    }

    #[test]
    fn seed_spec_comma_list_parses_exactly() {
        assert_eq!(parse_seed_spec("4,1,9").unwrap(), vec![4, 1, 9]);
    }

    #[test]
    fn seed_spec_range_is_inclusive() {
        assert_eq!(parse_seed_spec("1:4").unwrap(), vec![1, 2, 3, 4]);
    }

    /// Regression (cross-model review round 1, PR #66): seeds used to
    /// route through `f64`, which loses integer distinctness above
    /// 2^53 -- these two adjacent seeds used to collapse to one value.
    #[test]
    fn seed_spec_preserves_distinctness_above_2_pow_53() {
        let seeds = parse_seed_spec("9007199254740992,9007199254740993").unwrap();
        assert_eq!(seeds, vec![9007199254740992, 9007199254740993]);
        assert_ne!(seeds[0], seeds[1]);
    }

    #[test]
    fn seed_spec_rejects_non_integers() {
        assert!(parse_seed_spec("1.5,2").is_err());
    }
}

#[cfg(all(test, unix))]
mod spool_tests {
    use super::open_spool;

    #[test]
    fn the_spool_is_private_from_the_moment_it_exists() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("pscat-spool-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A permissive umask must not widen it.
        let (file, path) = open_spool(&dir).expect("opens");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "mode of {}", path.display());
        let again = open_spool(&dir).expect("a second one gets its own name");
        assert_ne!(path, again.1);
        drop((file, again));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod clock_flag_tests {
    use super::parse_clock;

    #[test]
    fn clock_takes_wall_or_a_fixed_number_of_milliseconds() {
        assert_eq!(parse_clock("wall"), Ok(None));
        assert_eq!(parse_clock("fixed:0"), Ok(Some(0)));
        assert_eq!(parse_clock("fixed:1500"), Ok(Some(1500)));
        assert_eq!(parse_clock("fixed:-3"), Ok(Some(-3)));
        for bad in [
            "",
            "fixed",
            "fixed:",
            "fixed:1.5",
            "fixed:x",
            "Wall",
            "0",
            "fixed:99999999999999999999",
        ] {
            assert!(parse_clock(bad).is_err(), "{bad:?} should be refused");
        }
    }
}

#[cfg(test)]
mod call_flag_tests {
    use super::{InputValue, is_identifier, parse_define};

    #[test]
    fn define_reads_an_integer_a_real_or_text_and_keeps_the_name() {
        let cases = [
            ("n=3", InputValue::Int(3)),
            ("n=-3", InputValue::Int(-3)),
            ("n=+3", InputValue::Int(3)),
            ("n=3.5", InputValue::Real(3.5)),
            ("n=1e3", InputValue::Real(1000.0)),
            ("n=.5", InputValue::Real(0.5)),
            ("n=", InputValue::Text(String::new())),
            ("n=abc", InputValue::Text("abc".into())),
            ("n=a=b", InputValue::Text("a=b".into())),
            ("n=nan", InputValue::Text("nan".into())),
            ("n=-inf", InputValue::Text("-inf".into())),
            ("n=infinity", InputValue::Text("infinity".into())),
            ("n=1e999", InputValue::Text("1e999".into())),
            // Past an i64 it is a real, as psanim's `--param` reads it.
            ("n=99999999999999999999", InputValue::Real(1e20)),
            ("n= 3", InputValue::Text(" 3".into())),
        ];
        for (spec, want) in cases {
            assert_eq!(parse_define(spec), Ok(("n".to_string(), want)), "{spec}");
        }
    }

    #[test]
    fn define_and_call_names_are_identifiers() {
        for bad in ["", "1x=3", "a b=3", "a-b=3", "=3", "a.b=3", "é=3", "/a=3"] {
            assert!(parse_define(bad).is_err(), "{bad:?}");
        }
        assert!(parse_define("no_equals").is_err());
        assert!(parse_define("a_1=2").is_ok());
        assert!(is_identifier("redraw") && is_identifier("a_1"));
        assert!(!is_identifier("") && !is_identifier("_a") && !is_identifier("a b"));
    }
}

/// Arguments that are not UTF-8 (#1597): the command line is read as
/// `OsString`s, so a file name is bytes and a text value that is not UTF-8
/// is a usage error. These run on any file system, since no file is made.
#[cfg(all(test, unix))]
mod non_utf8_arg_tests {
    use super::{EXIT_USAGE, UsageError, numbered_path, parse_args};
    use std::ffi::OsString;
    use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
    use std::path::{Path, PathBuf};

    fn os(args: &[&[u8]]) -> Vec<OsString> {
        args.iter()
            .map(|a| OsString::from_vec(a.to_vec()))
            .collect()
    }

    fn refused(args: &[&[u8]]) -> UsageError {
        match parse_args(os(args)) {
            Ok(_) => panic!("{args:?} should be refused"),
            Err(e) => e,
        }
    }

    #[test]
    fn a_file_name_that_is_not_utf8_is_the_input_file_as_it_is() {
        let o = parse_args(os(&[b"--headless", b"dir/\xff\xfe.ps"]))
            .ok()
            .unwrap();
        assert_eq!(
            o.file,
            Some(PathBuf::from(OsString::from_vec(
                b"dir/\xff\xfe.ps".to_vec()
            )))
        );
        // An output path is bytes too.
        let o = parse_args(os(&[
            b"--png",
            b"o\xffut.png",
            b"--svg",
            b"o\xff.svg",
            b"-",
        ]))
        .ok()
        .unwrap();
        assert_eq!(
            o.png.as_deref().map(|p| p.as_os_str().as_bytes()),
            Some(&b"o\xffut.png"[..])
        );
        assert_eq!(
            o.svg.as_deref().map(|p| p.as_os_str().as_bytes()),
            Some(&b"o\xff.svg"[..])
        );
        // Directories for the roots, too.
        let o = parse_args(os(&[
            b"--read-root",
            b"r\xff",
            b"--allow-write",
            b"w\xff",
            b"-",
        ]))
        .ok()
        .unwrap();
        assert_eq!(o.read_roots.unwrap()[0].as_os_str().as_bytes(), b"r\xff");
        assert_eq!(o.allow_write[0].as_os_str().as_bytes(), b"w\xff");
        // Two input files are still one too many.
        let e = refused(&[b"\xff.ps", b"b.ps"]);
        assert_eq!(
            (e.code, e.msg.as_str()),
            (1, "more than one input file given")
        );
        let e = refused(&[b"a.ps", b"\xff.ps"]);
        assert_eq!(
            (e.code, e.msg.as_str()),
            (1, "more than one input file given")
        );
    }

    #[test]
    fn a_text_value_that_is_not_utf8_is_a_usage_error() {
        for args in [
            &[&b"--dpi"[..], b"7\xff"][..],
            &[b"-e", b"(\xff) ="],
            &[b"--max-steps", b"\xff"],
            &[b"--call", b"re\xffdraw"],
            &[b"--define", b"a=\xff"],
            &[b"--define", b"\xff=1"],
            &[b"--page", b"\xffx2"],
            &[b"--sweep", b"a=\xff"],
            &[b"--profile-json", b"p\xff.json"],
            &[b"--capabilities", b"--name", b"\xff"],
        ] {
            let e = refused(args);
            assert_eq!(e.code, EXIT_USAGE, "{args:?}");
            assert!(e.msg.contains("is not valid UTF-8"), "{}", e.msg);
        }
        // A flag's own name too.
        let e = refused(&[b"--dp\xff", b"72"]);
        assert_eq!(e.code, EXIT_USAGE);
        assert!(
            e.msg.starts_with("an option is not valid UTF-8"),
            "{}",
            e.msg
        );
    }

    #[test]
    fn a_missing_value_is_still_the_old_message_and_status() {
        let e = refused(&[b"--dpi"]);
        assert_eq!((e.code, e.msg.as_str()), (1, "missing value after --dpi"));
    }

    #[test]
    fn numbered_pages_keep_the_bytes_of_the_name() {
        assert_eq!(
            numbered_path(Path::new("out.png"), 2),
            Path::new("out-002.png")
        );
        assert_eq!(numbered_path(Path::new("out"), 12), Path::new("out-012"));
        assert_eq!(
            numbered_path(Path::new("a.b.png"), 1),
            Path::new("a.b-001.png")
        );
        let p = PathBuf::from(OsString::from_vec(b"d/o\xffut.png".to_vec()));
        assert_eq!(
            numbered_path(&p, 3).as_os_str().as_bytes(),
            b"d/o\xffut-003.png"
        );
        let p = PathBuf::from(OsString::from_vec(b"o\xff".to_vec()));
        assert_eq!(numbered_path(&p, 3).as_os_str().as_bytes(), b"o\xff-003");
    }
}
