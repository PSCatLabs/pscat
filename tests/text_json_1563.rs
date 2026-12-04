//! `pscat --text-json FILE` (#1563): the text a page drew, with device boxes,
//! written as JSON after the run.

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

fn json_of(path: &std::path::Path) -> serde_json::Value {
    let text = std::fs::read_to_string(path).expect("the JSON file");
    serde_json::from_str(&text).expect("valid JSON")
}

/// The file has the canvas size and one object per string, in drawing order.
#[test]
fn text_json_lists_the_strings_with_font_size_and_box() {
    let dir = common::scratch_dir("text_json");
    let (json, png) = (dir.join("out.json"), dir.join("out.png"));
    let (ok, _, err) = pscat(&[
        "--page",
        "200x100",
        "--png",
        png.to_str().unwrap(),
        "--text-json",
        json.to_str().unwrap(),
        "-e",
        "/Helvetica 20 selectfont 10 60 moveto (Hello) show
         /Times-Roman 10 selectfont 10 20 moveto (a \"quoted\" \\\\ \\(back\\) caf\\351) show",
    ]);
    assert!(ok, "{err}");
    assert!(png.exists());
    let v = json_of(&json);
    assert_eq!(v["width"], 200);
    assert_eq!(v["height"], 100);
    let strings = v["strings"].as_array().expect("strings");
    assert_eq!(strings.len(), 2);
    assert_eq!(strings[0]["text"], "Hello");
    assert_eq!(strings[0]["font"], "Helvetica");
    assert_eq!(strings[0]["size"], 20.0);
    let b = strings[0]["box"].as_array().expect("box");
    assert_eq!(b.len(), 4);
    assert_eq!(b[0], 10.0);
    // Device y runs down: the baseline is at 100 - 60.
    assert!(b[1].as_f64().unwrap() < 40.0 && b[3].as_f64().unwrap() > 40.0);
    // Quotes, backslashes and parentheses survive the JSON escaping.
    assert_eq!(strings[1]["text"], "a \"quoted\" \\ (back) caf\u{d8}");
}

/// No text is an empty list, and `--call` is part of the run it reads.
#[test]
fn text_json_is_an_empty_list_for_a_page_with_no_text_and_follows_call() {
    let dir = common::scratch_dir("text_json_call");
    let json = dir.join("none.json");
    let (ok, _, err) = pscat(&[
        "--headless",
        "--text-json",
        json.to_str().unwrap(),
        "-e",
        "0 0 10 10 rectfill",
    ]);
    assert!(ok, "{err}");
    assert_eq!(json_of(&json)["strings"].as_array().unwrap().len(), 0);

    let json = dir.join("gauge.json");
    let (ok, _, err) = pscat(&[
        "--call",
        "redraw",
        "--headless",
        "--text-json",
        json.to_str().unwrap(),
        "examples/gauge.ps",
    ]);
    assert!(ok, "{err}");
    let v = json_of(&json);
    // The gauge's own state is whatever the example draws; the call's page
    // is the one read, and each string has the four fields.
    for s in v["strings"].as_array().unwrap() {
        assert!(s["text"].is_string() && s["font"].is_string());
        assert!(s["size"].is_number() && s["box"].as_array().unwrap().len() == 4);
    }
}

/// A file the run cannot write is an error, and the modes that never reach
/// the page are refused.
#[test]
fn text_json_reports_a_bad_path_and_refuses_the_modes_that_never_reach_it() {
    let (ok, _, err) = pscat(&[
        "--headless",
        "--text-json",
        "/no/such/dir/out.json",
        "-e",
        "1 pop",
    ]);
    assert!(!ok && err.contains("cannot write"), "{err}");
    let (ok, _, err) = pscat(&[
        "--text-json",
        "x.json",
        "--bands",
        "2",
        "--png",
        "x.png",
        "-e",
        "1 pop",
    ]);
    assert!(!ok && err.contains("doesn't combine with --bands"), "{err}");
    let (ok, _, err) = pscat(&["--text-json", "x.json", "examples/gauge.ps"]);
    assert!(!ok && err.contains("--text-json needs --headless"), "{err}");
    let (ok, _, err) = pscat(&["--text-json"]);
    assert!(!ok && err.contains("missing FILE"), "{err}");
}

/// Every page's text, and the text a clip hides is not there (#1652): `strings`
/// is the last page's, `pages` has each page with its own size.
#[test]
fn text_json_has_each_pages_text_angle_and_ink_and_leaves_out_clipped_text() {
    let dir = common::scratch_dir("text_json_pages");
    let json = dir.join("pages.json");
    let (ok, _, err) = pscat(&[
        "--page",
        "200x100",
        "--headless",
        "--text-json",
        json.to_str().unwrap(),
        "-e",
        "/Helvetica 20 selectfont 10 60 moveto (one) show showpage
         gsave 0 0 20 100 rectclip 100 50 moveto (hidden) show grestore
         gsave 150 20 translate 90 rotate 0 0 moveto (two) show grestore",
    ]);
    assert!(ok, "{err}");
    let v = json_of(&json);
    let pages = v["pages"].as_array().expect("pages");
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0]["strings"][0]["text"], "one");
    assert_eq!(pages[0]["strings"][0]["angle"], 0.0);
    assert_eq!(
        pages[0]["strings"][0]["ink"].as_array().map(Vec::len),
        Some(4)
    );
    assert_eq!(pages[1]["strings"].as_array().map(Vec::len), Some(1));
    assert_eq!(pages[1]["strings"][0]["text"], "two");
    assert_eq!(pages[1]["strings"][0]["angle"], 90.0);
    assert_eq!(pages[1]["width"], 200);
    assert_eq!(v["strings"], pages[1]["strings"]);
}
