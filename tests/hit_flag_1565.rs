//! `pscat --hit X,Y` (#1565): the hit region query from the command line.

use std::process::{Command, Stdio};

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

#[test]
fn hit_prints_each_point_and_its_names_after_the_call() {
    let (ok, out, err) = pscat(&[
        "--call",
        "redraw",
        "--headless",
        "--hit",
        "200,110",
        "--hit",
        "232,48",
        "--hit",
        "5,5",
        "examples/buttons.ps",
    ]);
    assert!(ok, "{err}");
    assert_eq!(out, "200,110: ok card\n232,48: card\n5,5:\n");
}

/// After the program's own output, and for a plain run with no `--call`.
#[test]
fn hit_follows_the_program_output_of_a_plain_run() {
    let (ok, out, err) = pscat(&[
        "--page",
        "100x100",
        "-e",
        "newpath 0 0 moveto 50 0 lineto 50 50 lineto closepath /tri hitregion (done) =",
        "--hit",
        "40.5,90.5",
        "--hit",
        "10.5,60.5",
    ]);
    assert!(ok, "{err}");
    assert_eq!(out, "done\n40.5,90.5: tri\n10.5,60.5:\n");
}

/// `%` and a line break in a name are escaped, so each name stays one part
/// of one line.
#[test]
fn hit_escapes_percent_and_line_breaks_in_names() {
    let (ok, out, err) = pscat(&[
        "--page",
        "10x10",
        "-e",
        "0 0 moveto 10 0 lineto 10 10 lineto closepath (a%0Ab) hitregion (c\\nd) hitregion",
        "--hit",
        "9.5,5.5",
    ]);
    assert!(ok, "{err}");
    assert_eq!(out, "9.5,5.5: c%0Ad a%250Ab\n");
}

#[test]
fn hit_refuses_a_bad_point_and_the_modes_that_never_reach_it() {
    for bad in ["1", "1,x", "nan,1", "1,inf"] {
        let (ok, _, err) = pscat(&["--hit", bad, "-e", "1 pop"]);
        assert!(!ok && err.contains("invalid --hit value"), "{bad}: {err}");
    }
    let (ok, _, err) = pscat(&[
        "--hit", "1,1", "--bands", "2", "--png", "x.png", "-e", "1 pop",
    ]);
    assert!(!ok && err.contains("doesn't combine with --bands"), "{err}");
    let (ok, _, err) = pscat(&["--hit", "1,1", "examples/buttons.ps"]);
    assert!(!ok && err.contains("--hit needs --headless"), "{err}");
}
