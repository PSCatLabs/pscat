//! #1582: a run that ends in a contained panic (#1560) exits 101 and writes
//! no PNG, SVG, PDF or `--text-json` file. The panic comes from a hidden
//! operator the CLI registers only in a build with debug assertions and only
//! with `PSCAT_TEST_PANIC_OPERATOR` set (`register_test_panic_operator` in
//! `src/main.rs`), so these tests run under `--profile ci` and a dev build
//! and are absent from a release one. An ordinary PostScript error still
//! leaves its partial canvas, as it always did.

#![cfg(debug_assertions)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

mod common;

const BIN: &str = env!("CARGO_BIN_EXE_pscat");

/// A program that draws, then hits the panic operator.
const PANICS: &str = "0 0 20 20 rectfill __testpanic 20 20 20 20 rectfill";
/// The same drawing, with no panic.
const FINE: &str = "0 0 20 20 rectfill 20 20 20 20 rectfill";

fn dir(test: &str) -> PathBuf {
    common::scratch_dir("pscat-panic-1582").join(test)
}

fn fresh(test: &str) -> PathBuf {
    let d = dir(test);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("scratch dir");
    d
}

/// Run pscat on `program` (stdin) with `args`; `hook` turns the panic
/// operator on. Returns (exit code, stdout, stderr).
fn run(args: &[&str], program: &str, hook: bool) -> (Option<i32>, String, String) {
    let mut cmd = Command::new(BIN);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if hook {
        cmd.env("PSCAT_TEST_PANIC_OPERATOR", "1");
    } else {
        cmd.env_remove("PSCAT_TEST_PANIC_OPERATOR");
    }
    let mut child = cmd.spawn().expect("spawn pscat");
    common::feed_stdin(&mut child, program.as_bytes());
    let out = common::wait_output(child);
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn files(d: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(d)
        .expect("read scratch dir")
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// Exit 101, the panic reported on stderr, nothing announced as written.
fn assert_panicked(code: Option<i32>, stderr: &str) {
    assert_eq!(code, Some(101), "a contained panic exits 101: {stderr}");
    assert!(
        stderr.contains("%%[ Error: panic;"),
        "the panic is reported: {stderr}"
    );
    assert!(
        !stderr.contains("pscat: wrote"),
        "nothing is announced as written: {stderr}"
    );
}

#[test]
fn png_pdf_svg_and_text_json_are_not_written_after_a_panic() {
    let d = fresh("single");
    let (png, pdf, svg, json) = (
        d.join("a.png"),
        d.join("a.pdf"),
        d.join("a.svg"),
        d.join("a.json"),
    );
    let (code, _out, err) = run(
        &[
            "--page",
            "40x40",
            "--png",
            s(&png),
            "--pdf",
            s(&pdf),
            "--svg",
            s(&svg),
            "--text-json",
            s(&json),
            "-",
        ],
        PANICS,
        true,
    );
    assert_panicked(code, &err);
    assert!(
        err.contains("no output file was written"),
        "the skipped output is explained: {err}"
    );
    assert_eq!(files(&d), Vec::<String>::new(), "no file of any kind");
}

#[test]
fn a_multi_page_png_is_not_written_after_a_panic() {
    let d = fresh("pages");
    let png = d.join("p.png");
    let (code, _out, err) = run(
        &["--page", "40x40", "--png", s(&png), "-"],
        &format!("0 0 20 20 rectfill showpage {PANICS} showpage"),
        true,
    );
    assert_panicked(code, &err);
    assert_eq!(files(&d), Vec::<String>::new(), "no numbered page either");
}

#[test]
fn eval_writes_nothing_after_a_panic() {
    let d = fresh("eval");
    let png = d.join("e.png");
    let (code, _out, err) = run(
        &["--page", "40x40", "--png", s(&png), "-e", PANICS],
        "",
        true,
    );
    assert_panicked(code, &err);
    assert_eq!(files(&d), Vec::<String>::new());
}

#[test]
fn bands_write_nothing_after_a_panic() {
    let d = fresh("bands");
    let banded = d.join("b.png");
    let (code, _out, err) = run(
        &["--page", "40x40", "--bands", "2", "--png", s(&banded), "-"],
        PANICS,
        true,
    );
    assert_eq!(code, Some(101), "a band's panic exits 101: {err}");
    assert!(!err.contains("pscat: wrote"), "{err}");
    assert_eq!(files(&d), Vec::<String>::new());
}

#[test]
fn text_json_alone_is_not_written_after_a_panic() {
    let d = fresh("text-json");
    let json = d.join("t.json");
    let (code, _out, err) = run(
        &[
            "--headless",
            "--page",
            "40x40",
            "--text-json",
            s(&json),
            "-",
        ],
        PANICS,
        true,
    );
    assert_eq!(code, Some(101), "{err}");
    assert_eq!(files(&d), Vec::<String>::new());
    // #1668: with no PNG, SVG or PDF beside it, the skipped file is still named.
    assert!(
        err.contains("no output file was written"),
        "the skipped output is explained: {err}"
    );
}

/// #1668: `--profile-json PATH` is a written output too: not after a panic.
#[test]
fn profile_json_is_not_written_after_a_panic() {
    let d = fresh("profile-json");
    let json = d.join("p.json");
    let args = [
        "--headless",
        "--page",
        "40x40",
        "--allow-write",
        s(&d),
        "--profile-json",
        s(&json),
        "-",
    ];
    let (code, _out, err) = run(&args, PANICS, true);
    assert_panicked(code, &err);
    assert!(
        err.contains("no output file was written"),
        "the skipped output is explained: {err}"
    );
    assert_eq!(files(&d), Vec::<String>::new(), "no profile file: {err}");
    // The control: the same run without a panic writes it.
    let (code, _out, err) = run(&args, FINE, true);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(files(&d), vec!["p.json".to_string()], "{err}");
}

/// #1668: a seed sweep whose frames all panic says nothing about `srand`: the
/// frames never got to it. The warning still shows for a sweep that ran.
#[test]
fn a_sweep_of_panicked_frames_does_not_warn_about_srand() {
    let d = fresh("sweep-srand");
    let png = d.join("f.png");
    let args = [
        "--page",
        "40x40",
        "--sweep-seed",
        "1:3",
        "--png",
        s(&png),
        "-",
    ];
    let (code, _out, err) = run(&args, PANICS, true);
    assert_eq!(code, Some(101), "{err}");
    assert!(!err.contains("never called srand"), "{err}");
    let (code, _out, err) = run(&args, FINE, true);
    assert_eq!(code, Some(0), "{err}");
    assert!(
        err.contains("never called srand"),
        "the control warns: {err}"
    );
}

#[test]
fn a_sweep_skips_the_frame_that_panicked_and_the_contact_sheet() {
    let d = fresh("sweep");
    let png = d.join("f.png");
    let sheet = d.join("sheet.png");
    // Frame 2 (width=2) panics; the others draw.
    let program = format!("width 2 eq {{ {PANICS} }} {{ {FINE} }} ifelse");
    let (code, out, err) = run(
        &[
            "--page",
            "40x40",
            "--sweep",
            "width=1:3",
            "--png",
            s(&png),
            "--contact-sheet",
            s(&sheet),
            "-",
        ],
        &program,
        true,
    );
    assert_eq!(code, Some(101), "a frame's panic exits 101: {err}");
    assert!(out.contains("2/3 width=2 (panicked, not written)"), "{out}");
    assert_eq!(
        files(&d),
        vec!["f-001.png".to_string(), "f-003.png".to_string()],
        "the frames that ran are written, the panicked one and the sheet are not: {err}"
    );
}

#[test]
fn without_a_panic_the_same_run_writes_its_files() {
    let d = fresh("control-fine");
    let png = d.join("c.png");
    let pdf = d.join("c.pdf");
    let (code, _out, err) = run(
        &["--page", "40x40", "--png", s(&png), "--pdf", s(&pdf), "-"],
        FINE,
        true,
    );
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(files(&d), vec!["c.pdf".to_string(), "c.png".to_string()]);
}

#[test]
fn the_operator_is_absent_without_the_variable() {
    let d = fresh("control-nohook");
    let png = d.join("n.png");
    let (code, _out, err) = run(&["--page", "40x40", "--png", s(&png), "-"], PANICS, false);
    assert_eq!(code, Some(1), "undefined, an ordinary error: {err}");
    assert!(err.contains("undefined"), "{err}");
    assert!(!err.contains("%%[ Error: panic"), "{err}");
}

#[test]
fn an_ordinary_error_still_leaves_its_partial_canvas() {
    let d = fresh("control-error");
    let png = d.join("x.png");
    let (code, _out, err) = run(
        &["--page", "40x40", "--png", s(&png), "-"],
        "0 0 20 20 rectfill 1 0 div",
        true,
    );
    assert_eq!(code, Some(1), "{err}");
    assert_eq!(files(&d), vec!["x.png".to_string()], "the debugging canvas");
}

#[test]
fn a_sheet_with_a_panicked_cell_is_not_written() {
    let d = fresh("sheet");
    let (bad, good, out) = (d.join("bad.ps"), d.join("good.ps"), d.join("sheet.png"));
    std::fs::write(&bad, PANICS).unwrap();
    std::fs::write(&good, FINE).unwrap();
    let args = ["sheet", "-o", s(&out), s(&good), s(&bad)];
    let (code, _out, err) = run(&args, "", true);
    assert_eq!(code, Some(101), "a cell's panic exits 101: {err}");
    assert!(!err.contains("pscat: wrote"), "{err}");
    assert!(!out.exists(), "no sheet with a hole in it: {err}");
    // The control: the same sheet without the panic is written.
    let (code, _out, err) = run(&args, "", false);
    assert_eq!(code, Some(1), "the operator is undefined without it: {err}");
    let (code, _out, err) = run(&["sheet", "-o", s(&out), s(&good)], "", true);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.exists(), "{err}");
}

#[test]
fn a_contact_sheet_alone_is_not_written_when_a_frame_panicked() {
    let d = fresh("sheet-only");
    let sheet = d.join("sheet.png");
    let program = format!("width 2 eq {{ {PANICS} }} {{ {FINE} }} ifelse");
    let (code, _out, err) = run(
        &[
            "--page",
            "40x40",
            "--sweep",
            "width=1:3",
            "--contact-sheet",
            s(&sheet),
            "-",
        ],
        &program,
        true,
    );
    assert_eq!(code, Some(101), "{err}");
    assert_eq!(files(&d), Vec::<String>::new(), "{err}");
}
