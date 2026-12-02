//! `pscat --call NAME --define NAME=VALUE` (#1564): the `/redraw` convention
//! from the command line, and `examples/gauge.ps` as the program that
//! shows it.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use tiny_skia::Pixmap;

mod common;
use common::CommandDeadline as _;

const BIN: &str = env!("CARGO_BIN_EXE_pscat");

/// Run pscat in the repository with `args`: (success, stdout, stderr).
fn pscat(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(BIN)
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::null())
        .output_deadline()
        .expect("spawn pscat");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// One directory for the whole file: `scratch_dir` makes a new one per call.
fn scratch(name: &str) -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| common::scratch_dir("pscat-call"))
        .join(name)
}

/// A program file under the scratch directory.
fn program(name: &str, source: &str) -> String {
    let path = scratch(name);
    std::fs::write(&path, source).expect("write program");
    path.to_str().expect("utf-8 path").to_string()
}

fn load(path: &PathBuf) -> Pixmap {
    Pixmap::load_png(path).expect("a PNG")
}

/// A 40x20 bar whose length is `/value`; the setup paints nothing.
const BAR: &str = "%!PS-Adobe-3.0 EPSF-3.0
%%BoundingBox: 0 0 40 20
/value 0 def
/redraw { 0.2 0.5 0.8 setrgbcolor 0 0 value 40 mul 20 rectfill } def
";

fn blue_columns(png: &PathBuf) -> usize {
    let pixmap = load(png);
    let w = pixmap.width() as usize;
    let top_row = &pixmap.data()[..w * 4];
    top_row.chunks(4).filter(|p| p[0] == 51).count()
}

#[test]
fn three_values_draw_three_frames_and_the_same_value_draws_the_same_bytes() {
    let file = program("bar.ps", BAR);
    let mut sizes = Vec::new();
    for (i, v) in ["0.25", "0.5", "1"].iter().enumerate() {
        let png = scratch(&format!("bar-{i}.png"));
        let (ok, _out, err) = pscat(&[
            "--call",
            "redraw",
            "--define",
            &format!("value={v}"),
            "--png",
            png.to_str().expect("path"),
            &file,
        ]);
        assert!(ok, "value={v}: {err}");
        sizes.push(blue_columns(&png));
    }
    assert_eq!(sizes, [10, 20, 40]);
    let again = scratch("bar-again.png");
    let (ok, _, err) = pscat(&[
        "--call",
        "redraw",
        "--define",
        "value=0.25",
        "--png",
        again.to_str().expect("path"),
        &file,
    ]);
    assert!(ok, "{err}");
    assert_eq!(
        std::fs::read(&again).expect("png"),
        std::fs::read(scratch("bar-0.png")).expect("png"),
        "one input, one set of bytes"
    );
}

#[test]
fn the_gauge_example_shows_three_states_and_is_repeatable() {
    let render = |name: &str, args: &[&str]| -> Vec<u8> {
        let png = scratch(name);
        let mut full = vec!["--call", "redraw"];
        full.extend_from_slice(args);
        full.extend(["--png", png.to_str().expect("path"), "examples/gauge.ps"]);
        let (ok, _out, err) = pscat(&full);
        assert!(ok, "{args:?}: {err}");
        std::fs::read(&png).expect("png")
    };
    let low = render("low.png", &["--define", "value=0.15"]);
    let mid = render("mid.png", &["--define", "value=0.55"]);
    let high = render("high.png", &["--define", "value=0.95"]);
    assert_ne!(low, mid);
    assert_ne!(mid, high);
    assert_ne!(low, high);
    assert_eq!(low, render("low-again.png", &["--define", "value=0.15"]));
    // The caption is an input too.
    assert_ne!(
        high,
        render(
            "disk.png",
            &["--define", "value=0.95", "--define", "label=DISK"]
        )
    );
    // Without --call the program is setup only: a page with nothing on it.
    let plain = scratch("plain.png");
    let (ok, _, err) = pscat(&["--png", plain.to_str().expect("path"), "examples/gauge.ps"]);
    assert!(ok, "{err}");
    let pixmap = load(&plain);
    assert!(pixmap.data().chunks(4).all(|p| p[..3] == [255, 255, 255]));
}

#[test]
fn a_define_reads_as_an_integer_a_real_or_a_string() {
    let file = program(
        "types.ps",
        "%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 10 10\n/value 0 def\n\
         /redraw { value type = } def\n",
    );
    for (value, ty) in [
        ("3", "integertype"),
        ("-3", "integertype"),
        ("3.5", "realtype"),
        ("1e3", "realtype"),
        ("abc", "stringtype"),
        ("", "stringtype"),
        // Words that Rust reads as reals are words here.
        ("nan", "stringtype"),
        ("inf", "stringtype"),
        ("3 apples", "stringtype"),
    ] {
        let (ok, out, err) = pscat(&[
            "--call",
            "redraw",
            "--define",
            &format!("value={value}"),
            "--headless",
            &file,
        ]);
        assert!(ok, "value={value:?}: {err}");
        assert_eq!(out.trim(), ty, "value={value:?}");
    }
}

#[test]
fn init_runs_once_before_the_redraw_and_a_later_define_wins_over_the_programs_own() {
    let file = program(
        "init.ps",
        "/value 1 def\n/init { (init) = value = } def\n/redraw { (redraw) = value = } def\n",
    );
    let (ok, out, err) = pscat(&[
        "--call",
        "redraw",
        "--define",
        "value=7",
        "--headless",
        &file,
    ]);
    assert!(ok, "{err}");
    assert_eq!(out, "init\n7\nredraw\n7\n");
}

#[test]
fn call_takes_another_procedure_name_and_works_with_eval() {
    let (ok, out, err) = pscat(&[
        "--call",
        "paint",
        "--define",
        "n=4",
        "-e",
        "/paint { n n mul = } def",
    ]);
    assert!(ok, "{err}");
    assert_eq!(out.trim(), "16");
}

/// Setup that paints (outside the convention) is erased by the call, in the
/// vector recorders too: the file holds the redrawn frame only.
#[test]
fn svg_png_and_pdf_outputs_hold_the_redrawn_frame_only() {
    let file = program(
        "vector.ps",
        &BAR.replace(
            "/value 0 def",
            "/value 0 def\n0.9 0.1 0.1 setrgbcolor 0 0 40 20 rectfill",
        ),
    );
    let flags = ["--call", "redraw", "--define", "value=0.5"];
    let svg = scratch("bar.svg");
    let (ok, _, err) =
        pscat(&[&flags[..], &["--svg", svg.to_str().expect("path"), &file]].concat());
    assert!(ok, "{err}");
    let text = std::fs::read_to_string(&svg).expect("svg");
    assert!(text.contains("#3380cc"), "the redrawn bar: {text}");
    assert!(
        !text.contains("#e61a1a"),
        "not the setup's rectangle: {text}"
    );
    let png = scratch("vector.png");
    let (ok, _, err) =
        pscat(&[&flags[..], &["--png", png.to_str().expect("path"), &file]].concat());
    assert!(ok, "{err}");
    assert_eq!(blue_columns(&png), 20);
    assert!(!png.with_file_name("vector-002.png").exists(), "one page");
    let pdf = scratch("bar.pdf");
    let (ok, _, err) =
        pscat(&[&flags[..], &["--pdf", pdf.to_str().expect("path"), &file]].concat());
    assert!(ok, "{err}");
    assert_eq!(&std::fs::read(&pdf).expect("pdf")[..5], b"%PDF-");
}

#[test]
fn a_missing_procedure_or_an_error_in_it_fails_the_run_and_names_the_error() {
    let file = program("bar-err.ps", BAR);
    let (ok, _, err) = pscat(&["--call", "nosuch", "--headless", &file]);
    assert!(!ok);
    assert!(
        err.contains("Error: undefined; OffendingCommand: nosuch"),
        "{err}"
    );
    // `value` is a string here, so the `mul` inside the procedure fails,
    // and the report says where.
    let (ok, _, err) = pscat(&[
        "--call",
        "redraw",
        "--define",
        "value=abc",
        "--pstack-on-error",
        "--headless",
        &file,
    ]);
    assert!(!ok);
    assert!(
        err.contains("Error: typecheck; OffendingCommand: mul"),
        "{err}"
    );
    assert!(err.contains("in redraw"), "the backtrace names it: {err}");
    assert!(err.contains("Operand stack"), "{err}");
}

#[test]
fn a_bad_flag_combination_is_refused_before_anything_runs() {
    let file = program("bar-flags.ps", BAR);
    for (args, message) in [
        (
            vec!["--define", "a=1", "--headless", &file[..]],
            "--define needs --call",
        ),
        (
            vec!["--call", "redraw", &file[..]],
            "--call needs --headless, --png, --svg, --pdf or -e",
        ),
        (
            vec!["--call", "redraw", "--headless"],
            "--call needs a program",
        ),
        (
            vec![
                "--call",
                "redraw",
                "--bands",
                "2",
                "--png",
                "x.png",
                &file[..],
            ],
            "doesn't combine with --bands",
        ),
        (
            vec![
                "--call",
                "redraw",
                "--sweep-seed",
                "1:3",
                "--png",
                "x.png",
                &file[..],
            ],
            "doesn't combine with --sweep-seed",
        ),
        (
            vec!["--call", "redraw", "--spool", "somewhere"],
            "doesn't combine with --spool",
        ),
        (
            vec!["--call", "bad name", "--headless", &file[..]],
            "invalid --call name",
        ),
        (
            vec![
                "--call",
                "redraw",
                "--define",
                "novalue",
                "--headless",
                &file[..],
            ],
            "expected NAME=VALUE",
        ),
        (
            vec![
                "--call",
                "redraw",
                "--define",
                "1x=3",
                "--headless",
                &file[..],
            ],
            "invalid --define name",
        ),
        (vec!["--call"], "missing procedure name after --call"),
        (
            vec![
                "--call",
                "redraw",
                "--call",
                "init",
                "--headless",
                &file[..],
            ],
            "--call given twice",
        ),
        (vec!["--define"], "missing NAME=VALUE after --define"),
    ] {
        let (ok, _out, err) = pscat(&args);
        assert!(!ok, "{args:?} should fail");
        assert!(err.contains(message), "{args:?}: {err}");
    }
}

/// `restore` drops the fonts embedded since the `save`; the text of the frame
/// is drawn after it in the file's page, so it must still be in the output.
#[test]
fn the_gauge_text_survives_into_svg_and_pdf() {
    let flags = ["--call", "redraw", "--define", "value=0.4"];
    let svg = scratch("gauge-text.svg");
    let (ok, _, err) = pscat(
        &[
            &flags[..],
            &[
                "--svg-text",
                "--svg",
                svg.to_str().expect("path"),
                "examples/gauge.ps",
            ],
        ]
        .concat(),
    );
    assert!(ok, "{err}");
    let text = std::fs::read_to_string(&svg).expect("svg");
    assert!(text.contains(">40%") && text.contains(">LOAD"), "{text}");
    let pdf = scratch("gauge-text.pdf");
    let (ok, _, err) = pscat(
        &[
            &flags[..],
            &["--pdf", pdf.to_str().expect("path"), "examples/gauge.ps"],
        ]
        .concat(),
    );
    assert!(ok, "{err}");
    let bytes = std::fs::read(&pdf).expect("pdf");
    assert!(
        bytes.windows(5).any(|w| w == b"/Font"),
        "the PDF embeds the text's font"
    );
}

#[test]
fn lint_runs_with_call() {
    let png = scratch("lint.png");
    let (ok, _, err) = pscat(&[
        "--call",
        "redraw",
        "--lint-strict",
        "--png",
        png.to_str().expect("path"),
        "examples/gauge.ps",
    ]);
    assert!(ok, "{err}");
    assert!(err.contains("lint: clean"), "{err}");
}

#[test]
fn call_runs_the_procedure_even_when_the_program_defines_its_own_exec() {
    // The #1626 repro: a blank page and no error before the fix.
    let file = program(
        "own-exec.ps",
        "/exec {} def /redraw { 0 0 20 20 rectfill (drawn) = } def",
    );
    let png = scratch("own-exec.png");
    let (ok, out, err) = pscat(&[
        "--call",
        "redraw",
        "--png",
        png.to_str().expect("path"),
        &file,
    ]);
    assert!(ok, "{err}");
    assert!(out.contains("drawn"), "the procedure ran: {out}");
    let page = load(&png);
    assert!(
        page.data().chunks(4).any(|p| p[0] < 128),
        "something was filled on the page"
    );
}
