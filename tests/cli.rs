//! CLI contract tests (Stage 14): the behaviors scripts and agents
//! rely on — `-` reads stdin, exit codes are honest, artifacts are
//! announced on stderr (stdout is the program's alone) and errors go to
//! stderr.

use std::process::{Command, Stdio};

use tiny_skia::Pixmap;

mod common;

const BIN: &str = env!("CARGO_BIN_EXE_pscat");

fn tmp(name: &str) -> std::path::PathBuf {
    common::scratch_dir("pscat-cli").join(name)
}

/// Run pscat with `args`, feeding `stdin`, returning (status, stdout, stderr).
fn run(args: &[&str], stdin: &str) -> (bool, String, String) {
    let mut child = Command::new(BIN)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn pscat");
    common::feed_stdin(&mut child, stdin.as_bytes());
    let out = common::wait_output(child);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn dash_reads_the_program_from_stdin() {
    let png = tmp("stdin.png");
    let (ok, stdout, stderr) = run(
        &["--page", "50x50", "--png", png.to_str().unwrap(), "-"],
        "0 0 50 50 rectfill",
    );
    assert!(ok, "stderr: {stderr}");
    assert!(
        stderr.contains("pscat: wrote"),
        "artifact announced: {stderr}"
    );
    assert!(stdout.is_empty(), "stdout is the program's alone: {stdout}");
    let bytes = std::fs::read(&png).expect("png written");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
}

#[test]
fn a_postscript_error_fails_the_exit_code() {
    let (ok, _out, stderr) = run(&["--headless", "-"], "1 0 div");
    assert!(!ok, "undefinedresult must exit nonzero");
    assert!(
        stderr.contains("undefinedresult"),
        "error named on stderr: {stderr}"
    );
}

#[test]
fn eval_prints_on_stdout_and_exits_clean() {
    let (ok, stdout, stderr) = run(&["-e", "3 4 add ="], "");
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.contains('7'), "= output on stdout: {stdout}");
}

#[test]
fn stdin_with_interactive_is_rejected() {
    let (ok, _out, stderr) = run(&["--interactive", "-"], "");
    assert!(!ok);
    assert!(stderr.contains("stdin"), "explains the conflict: {stderr}");
}

#[test]
fn lint_flags_an_unbalanced_gsave() {
    let (ok, _out, stderr) = run(&["--lint", "-"], "gsave");
    assert!(ok, "a lint finding isn't a program failure: {stderr}");
    assert!(
        stderr.contains("pscat: lint: [gsave-imbalance]"),
        "stderr: {stderr}"
    );
}

#[test]
fn lint_is_clean_when_nothing_is_wrong() {
    let png = tmp("lint-clean.png");
    let (ok, _out, stderr) = run(
        &[
            "--page",
            "40x40",
            "--png",
            png.to_str().unwrap(),
            "--lint",
            "-",
        ],
        "0 0 40 40 rectfill",
    );
    assert!(ok, "stderr: {stderr}");
    assert!(stderr.contains("pscat: lint: clean"), "stderr: {stderr}");
}

// --- issue #369: an errored run is never "clean" ---------------------

#[test]
fn lint_does_not_call_an_errored_run_clean() {
    // `pop` on an empty stack: the report said stackunderflow and the
    // very next line said `lint: clean`, which agents trust.
    for args in [
        vec!["--lint", "-e", "pop"],
        vec!["--lint", "-"],
        vec!["--lint-strict", "-e", "pop"],
    ] {
        let (ok, _out, stderr) = run(&args, "pop");
        assert!(!ok, "{args:?}: an errored run exits non-zero: {stderr}");
        assert!(stderr.contains("stackunderflow"), "{args:?}: {stderr}");
        assert!(
            stderr.contains("pscat: lint: [run-error]"),
            "{args:?}: {stderr}"
        );
        assert!(
            !stderr.contains("pscat: lint: clean"),
            "{args:?}: must not say clean: {stderr}"
        );
    }
}

#[test]
fn lint_strict_footer_counts_real_findings_not_the_run_error() {
    // Error only: no real finding, so no "failing because --lint-strict".
    let (ok, _out, stderr) = run(&["--lint-strict", "-e", "pop"], "");
    assert!(!ok);
    assert!(!stderr.contains("because --lint-strict"), "{stderr}");
    // An error plus what its abort left behind (the blank page): the abort
    // is not counted either, so there is still no footer (#947).
    let (ok, _out, stderr) = run(&["--lint-strict", "-"], "pop\nshowpage");
    assert!(!ok);
    assert!(stderr.contains("pscat: lint: [run-error]"), "{stderr}");
    assert!(!stderr.contains("because --lint-strict"), "{stderr}");
    // A real finding in a run that did not error still gets the footer.
    let (ok, _out, stderr) = run(&["--lint-strict", "-"], "showpage");
    assert!(!ok);
    assert!(stderr.contains("pscat: lint: [blank-page]"), "{stderr}");
    assert!(
        stderr.contains("pscat: lint: 1 finding(s) \u{2014} failing because --lint-strict"),
        "{stderr}"
    );
}

/// #947: after an error every other end-of-run check reports the abort, not
/// the program, so `--lint` says only `[run-error]` (as `pscat-mcp` does
/// since #942). The same programs without the error are still flagged.
#[test]
fn lint_after_an_error_reports_no_consequence_findings() {
    for src in [
        "1 0 div",
        "pop showpage",
        "gsave 5 dict begin 1 0 div",
        "1 2 3 1 0 div",
        "(unterminated",
    ] {
        for flag in ["--lint", "--lint-strict"] {
            let (ok, _out, stderr) = run(&[flag, "-"], src);
            assert!(!ok, "{src}: an errored run exits non-zero: {stderr}");
            assert!(
                stderr.contains("pscat: lint: [run-error]"),
                "{src}: {stderr}"
            );
            for check in [
                "blank-page",
                "gsave-imbalance",
                "dict-leak",
                "stack-leak",
                "shadowed-operator",
            ] {
                assert!(
                    !stderr.contains(&format!("[{check}]")),
                    "{flag} {src}: [{check}] is a consequence of the error: {stderr}"
                );
            }
            assert!(!stderr.contains("lint: clean"), "{src}: {stderr}");
        }
    }
    // Without the error, the real findings are still reported.
    let (_ok, _out, stderr) = run(&["--lint", "-"], "gsave 5 dict begin showpage");
    assert!(stderr.contains("[gsave-imbalance]"), "{stderr}");
    assert!(stderr.contains("[dict-leak]"), "{stderr}");
    let (_ok, _out, stderr) = run(&["--lint", "-"], "showpage");
    assert!(stderr.contains("[blank-page]"), "{stderr}");
}

/// #1110: a redefined operator can be why the run failed (`5 3 sub` with
/// `/sub` a string is a `typecheck` that never says `sub`), so `--lint` keeps
/// that finding after an error, behind the report and the `run-error` line.
/// The consequences of the abort stay dropped, and the allow comment still
/// silences it.
#[test]
fn lint_after_an_error_keeps_a_redefined_operator_that_may_explain_it() {
    let body = "/sub (hello) def\n0 0 moveto 5 3 sub 10 lineto stroke\nshowpage\n";
    for flag in ["--lint", "--lint-strict"] {
        let (ok, _out, stderr) = run(&[flag, "-"], body);
        assert!(!ok, "{flag}: {stderr}");
        let report = stderr.find("%%[ Error").expect("the error report");
        let run_error = stderr.find("[run-error]").expect("the run-error line");
        let shadow = stderr
            .find("[shadowed-operator] /sub was redefined as a string")
            .unwrap_or_else(|| panic!("{flag}: the shadow finding is kept: {stderr}"));
        assert!(report < run_error && run_error < shadow, "{stderr}");
        assert!(!stderr.contains("blank-page"), "{stderr}");
        assert!(!stderr.contains("lint: clean"), "{stderr}");
        assert!(!stderr.contains("because --lint-strict"), "{stderr}");
    }
    let allowed = format!("%lint: allow shadowed-operator\n{body}");
    let (ok, _out, stderr) = run(&["--lint", "-"], &allowed);
    assert!(!ok, "{stderr}");
    assert!(stderr.contains("[run-error]"), "{stderr}");
    assert!(!stderr.contains("[shadowed-operator]"), "{stderr}");
}

#[test]
fn lint_flags_a_redefined_operator_and_the_allow_comment_silences_it() {
    // Issue #1052: `/sub` meant as "subtitle" replaces the operator.
    let body = "/sub (hello) def\n/x 5 3 sub def\nshowpage\n";
    let (_ok, _out, stderr) = run(&["--lint", "-"], body);
    assert!(
        stderr.contains("[shadowed-operator] /sub was redefined as a string"),
        "{stderr}"
    );
    // The comment silences that finding and nothing else.
    let allowed = format!("%lint: allow shadowed-operator\n{body}");
    let (_ok, _out, stderr) = run(&["--lint", "-"], &allowed);
    assert!(!stderr.contains("[shadowed-operator]"), "{stderr}");
    assert!(stderr.contains("[blank-page]"), "{stderr}");
    // A procedure wrapper is not a shadow, and `--lint-strict` fails on the real thing.
    let (ok, _out, stderr) = run(
        &["--lint-strict", "-"],
        "/showpage { showpage } bind def 0 0 moveto 9 9 lineto stroke showpage",
    );
    assert!(ok && stderr.contains("lint: clean"), "{stderr}");
    let (ok, _out, _stderr) = run(&["--lint-strict", "-e", "/sub 1 def"], "");
    assert!(!ok);
    let (ok, _out, stderr) = run(
        &[
            "--lint-strict",
            "-e",
            "%lint: allow shadowed-operator\n/sub 1 def",
        ],
        "",
    );
    assert!(ok && stderr.contains("lint: clean"), "{stderr}");
}

/// #1412: `(aπb) show` in Helvetica reads the two bytes of the pi as two
/// characters and draws a stray accent, which is correct PostScript; lint
/// says so and names the fix. A font that opts into UTF-8, and a Latin-1
/// string, are left alone.
#[test]
fn lint_flags_utf8_text_in_a_byte_font_and_names_the_fix() {
    let font = "/Helvetica findfont 30 scalefont setfont 10 30 moveto ";
    let src = format!("{font}(aπb) show showpage");
    let (ok, _out, stderr) = run(&["--lint", "-"], &src);
    assert!(ok, "{stderr}");
    assert!(
        stderr.contains("[utf8-in-byte-font] a string holding UTF-8 text (π U+03C0)"),
        "{stderr}"
    );
    assert!(stderr.contains("/PSCatUnicode true"), "{stderr}");
    assert!(!stderr.contains("lint: clean"), "{stderr}");
    // Advisory, but a finding for `--lint-strict`.
    let (ok, _out, _stderr) = run(&["--lint-strict", "-"], &src);
    assert!(!ok);
    // The font the message asks for, and the Latin-1 idiom the guides teach.
    let unicode = "/Helvetica findfont dup length dict copy dup /PSCatUnicode true put \
                   /H-U exch definefont 30 scalefont setfont 10 30 moveto ";
    for ok_src in [
        format!("{unicode}(aπb) show showpage"),
        format!("{font}(caf\\351) show showpage"),
    ] {
        let (_ok, _out, stderr) = run(&["--lint", "-"], &ok_src);
        assert!(stderr.contains("lint: clean"), "{ok_src}: {stderr}");
    }
    // The comment silences it, and nothing else.
    let allowed = format!("%lint: allow utf8-in-byte-font\n{src}");
    let (_ok, _out, stderr) = run(&["--lint", "-"], &allowed);
    assert!(stderr.contains("lint: clean"), "{stderr}");
    // Without `--lint` nothing is traced or said.
    let (_ok, _out, stderr) = run(&["--headless", "-"], &src);
    assert!(!stderr.contains("utf8-in-byte-font"), "{stderr}");
}

/// #1446: a named main file does not change what the lint says: the line
/// has no file after it (a main-program line stays bare), a `run` file's
/// line names the file. The public host check shares the trace, and gives
/// the main program's name only to the host.
#[test]
fn lint_utf8_message_names_run_files_only_even_for_a_named_main_file() {
    let dir = common::scratch_dir("pscat-cli-utf8-lint");
    let font = "/Helvetica findfont 30 scalefont setfont 10 30 moveto\n";
    let main = dir.join("scene.ps");
    std::fs::write(&main, format!("{font}(aπb) show showpage")).expect("write");
    let (ok, _out, stderr) = run(&["--lint", main.to_str().unwrap()], "");
    assert!(ok, "{stderr}");
    assert!(
        stderr.contains(
            "was shown in the font /Helvetica when the program reached line 2; that font"
        ),
        "{stderr}"
    );
    let inner = dir.join("inner.ps");
    std::fs::write(&inner, format!("{font}\n(aπb) show")).expect("write");
    let outer = dir.join("outer.ps");
    std::fs::write(
        &outer,
        format!("({}) run showpage", common::ps_path(&inner)),
    )
    .expect("write");
    let (ok, _out, stderr) = run(&["--lint", outer.to_str().unwrap()], "");
    assert!(ok, "{stderr}");
    assert!(
        stderr.contains(&format!(
            "when the program reached line 3 ({}); that font",
            common::ps_path(&inner)
        )),
        "{stderr}"
    );
}

/// #1109: the finding says where the binding was made, catches a `store`
/// refused by the read-only systemdict (#1337), and still leaves a variable
/// kept in a local dictionary alone.
#[test]
fn lint_says_the_line_of_a_redefined_operator() {
    let body = "% header\n\n/sub (hello) def\n0 0 moveto 5 3 sub 10 lineto stroke\nshowpage\n";
    let (_ok, _out, stderr) = run(&["--lint", "-"], body);
    assert!(
        stderr.contains(
            "[shadowed-operator] /sub was redefined as a string when the program reached line 3, replacing the operator sub:"
        ),
        "{stderr}"
    );
    // The run failed (`5 3 sub` on a string); the kept finding above carries its line.
    assert!(stderr.contains("[run-error]"), "{stderr}");
    // A def made by a procedure names its own line, not the one that ran it (#1338).
    let (_ok, _out, stderr) = run(&["--lint", "-e", "/f {\n /ln 1 def\n} def\n\nf"], "");
    assert!(
        stderr.contains("/ln was redefined as an integer when the program reached line 2,"),
        "{stderr}"
    );
    // A body that never ran is not the def: an `exec` of a procedure off the
    // stack names the line that ran it (#1338).
    let (_ok, _out, stderr) = run(
        &[
            "--lint",
            "-e",
            "/unused { /ln 1 def } def\n/setter { exch def } def\n3 /ln /setter load exec",
        ],
        "",
    );
    assert!(
        stderr.contains("/ln was redefined as an integer when the program reached line 3,"),
        "{stderr}"
    );
    // `store` would replace the operator itself when nothing else defines
    // the name; systemdict is read-only (#1337), so the run fails with
    // invalidaccess and the finding says what was refused.
    let (_ok, _out, stderr) = run(&["--lint", "-e", "\n/sub 5 store"], "");
    assert!(
        stderr.contains(
            "/sub was stored as an integer into systemdict when the program reached line 2, which would replace the operator sub"
        ),
        "{stderr}"
    );
    assert!(stderr.contains("invalidaccess"), "{stderr}");
    // A local dictionary that ended is a variable, not a shadow.
    let (ok, _out, stderr) = run(&["--lint-strict", "-e", "4 dict begin /stop 3 def end"], "");
    assert!(ok && stderr.contains("lint: clean"), "{stderr}");
    // A `run` file is named with its line.
    let lib = tmp("shadow-lib.ps");
    std::fs::write(&lib, "% lib\n\n/sub 7 def\n").expect("write lib");
    // Forward slashes: a backslash in a PostScript string is an escape.
    let main = format!(
        "1 2 add pop\n({}) run\n",
        lib.to_str().unwrap().replace('\\', "/")
    );
    let (_ok, _out, stderr) = run(&["--lint", "-"], &main);
    assert!(
        stderr.contains("/sub was redefined as an integer when the program reached line 3 ("),
        "{stderr}"
    );
    assert!(stderr.contains("shadow-lib.ps)"), "{stderr}");
    // A def inside a procedure of a `run` file names its own line in that file (#1338).
    let lib = tmp("shadow-lib-proc.ps");
    std::fs::write(&lib, "% lib\n/f {\n  /sub 7 def\n} def\n\n\n\nf\n").expect("write lib");
    let main = format!(
        "1 2 add pop\n\n\n\n\n({}) run\n",
        lib.to_str().unwrap().replace('\\', "/")
    );
    let (_ok, _out, stderr) = run(&["--lint", "-"], &main);
    assert!(
        stderr.contains("/sub was redefined as an integer when the program reached line 3 ("),
        "{stderr}"
    );
    assert!(stderr.contains("shadow-lib-proc.ps)"), "{stderr}");
}

/// #1081: `[stack-leak]` names the line that left the oldest item, so a
/// missing `def` in a loop is found without rereading the program.
#[test]
fn lint_names_the_line_a_stack_leak_started_on() {
    let src = "0 1 9 {\n  /gq exch pop\n} for\nshowpage\n";
    let (ok, _out, stderr) = run(&["--lint", "-"], src);
    assert!(ok, "{stderr}");
    assert!(
        stderr.contains("[stack-leak] 10 item(s) left on the operand stack at the end of the program: /gq /gq /gq /gq /gq (top 5 of 10 shown, topmost first); the oldest, /gq, was left when the program reached line 3"),
        "{stderr}"
    );
}

/// #1081: a leak made by a `run` file names the file and its line.
#[test]
fn lint_names_the_run_file_a_stack_leak_came_from() {
    let lib = tmp("leak-lib.ps");
    std::fs::write(&lib, "% lib\n\n42\n").expect("write lib");
    // Forward slashes: a backslash in a PostScript string is an escape.
    let main = format!(
        "1 2 add pop\n({}) run\n",
        lib.to_str().unwrap().replace('\\', "/")
    );
    let (_ok, _out, stderr) = run(&["--lint", "-"], &main);
    assert!(
        stderr.contains("the oldest, 42, was left when the program reached line 3 ("),
        "{stderr}"
    );
    assert!(stderr.contains("leak-lib.ps)"), "{stderr}");
}

#[test]
fn lint_after_a_successful_run_is_still_clean_and_exits_zero() {
    let (ok, _out, stderr) = run(&["--lint", "-e", "3 4 add pop"], "");
    assert!(ok, "{stderr}");
    assert!(stderr.contains("pscat: lint: clean"), "{stderr}");
    assert!(!stderr.contains("[run-error]"), "{stderr}");
}

#[test]
fn lint_skips_the_blank_page_check_for_eval_style_usage() {
    // -e is the "leave a result on the stack, don't necessarily draw
    // anything" exception -- an untouched canvas isn't a mistake there.
    let (ok, _out, stderr) = run(&["--lint", "-e", "3 4 add pop"], "");
    assert!(ok, "stderr: {stderr}");
    assert!(!stderr.contains("blank-page"), "stderr: {stderr}");
}

#[test]
fn lint_flags_a_blank_page_on_a_plain_file_run_with_no_output_format() {
    // Regression test (Codex review round 2, PR #59): render_checks
    // used to key off whether --png/--svg/--pdf was given, so a plain
    // `pscat --lint file.ps` (a real program run, just not asked to
    // save an artifact) silently skipped blank-page/stack-leak. Only
    // -e should skip them.
    let (ok, _out, stderr) = run(&["--lint", "-"], "showpage");
    assert!(ok, "stderr: {stderr}");
    assert!(
        stderr.contains("pscat: lint: [blank-page]"),
        "stderr: {stderr}"
    );
}

#[test]
fn lint_flags_a_blank_page_for_eval_style_usage_when_an_output_format_is_also_requested() {
    // Regression test (Codex review round 7, PR #59): render_checks
    // gated purely on `eval.is_none()`, so `-e` paired with an
    // explicit --png/--svg/--pdf -- a real render request, not just a
    // "leave a result on the stack" calculator snippet -- silently
    // skipped blank-page/stack-leak too. An output format flag means
    // rendering was actually asked for, regardless of the source.
    let png = tmp("lint-eval-blank.png");
    let (ok, _out, stderr) = run(
        &[
            "--page",
            "40x40",
            "--png",
            png.to_str().unwrap(),
            "--lint",
            "-e",
            "showpage",
        ],
        "",
    );
    assert!(ok, "stderr: {stderr}");
    assert!(
        stderr.contains("pscat: lint: [blank-page]"),
        "stderr: {stderr}"
    );
}

#[test]
fn lint_flags_a_blank_page_when_an_output_format_is_requested() {
    let png = tmp("lint-blank.png");
    let (ok, _out, stderr) = run(
        &[
            "--page",
            "40x40",
            "--png",
            png.to_str().unwrap(),
            "--lint",
            "-",
        ],
        "showpage",
    );
    assert!(ok, "stderr: {stderr}");
    assert!(
        stderr.contains("pscat: lint: [blank-page]"),
        "stderr: {stderr}"
    );
}

#[test]
fn lint_is_clean_on_real_example_and_gallery_pieces() {
    // Toy programs can't catch what a real, library-loading piece
    // does — confirmed the hard way: the first version of this feature
    // passed every unit test while --lint against these exact files
    // found two real, previously undetected bugs (a `search` "not
    // found" leak in artkit's tfdrawline /justify, and a missing `and`
    // in etching.ps's et-hatch bounds check) — both fixed alongside
    // this test. Regression coverage for "the lint pass itself doesn't
    // cry wolf on ordinary library usage."
    for path in [
        "examples/paragraph_layout.ps",
        "examples/etching_demo.ps",
        "examples/sweep_demo.ps",
        "gallery/compositors_proof.ps",
        // The three committed files carrying a `%%Pages:` header, so
        // the page-count check (issue #95) is exercised against the
        // real corpus rather than only against drivers — a header that
        // drifts out of step with the pages actually rendered must
        // fail here, not surface as a mystery finding in pscat-mcp's
        // output on someone's file.
        "examples/font_catalog.ps",
        "examples/international_text.ps",
        "examples/pdf_document.ps",
    ] {
        let png = tmp(&format!("lint-corpus-{}.png", path.replace('/', "_")));
        let (ok, _out, stderr) = run(&["--png", png.to_str().unwrap(), "--lint", path], "");
        assert!(ok, "{path} stderr: {stderr}");
        assert!(
            stderr.contains("pscat: lint: clean"),
            "{path} should lint clean, stderr: {stderr}"
        );
    }
}

#[test]
fn error_report_includes_a_line_number() {
    let (ok, _out, stderr) = run(&["--headless", "-"], "1 0 div\n");
    assert!(!ok);
    assert!(stderr.contains("Line: 1"), "stderr: {stderr}");
}

// --- issue #21: sweep / contact-sheet ---------------------------------

/// The one test that catches "the override never fires": a script that
/// hardcodes its own `N srand` still produces genuinely different
/// pixels per swept seed, because `--sweep-seed` overrides `srand`'s
/// operand rather than requiring the source to cooperate.
#[test]
fn sweep_seed_produces_different_frames_from_a_hardcoded_srand() {
    let out = tmp("sweep-differ.png");
    let source = "7 srand 1 1 1 setrgbcolor 0 0 20 20 rectfill \
                  rand 255 mod 255 div rand 255 mod 255 div rand 255 mod 255 div setrgbcolor \
                  0 0 20 20 rectfill";
    let (ok, _out_text, stderr) = run(
        &[
            "--page",
            "20x20",
            "--sweep-seed",
            "1,2",
            "--png",
            out.to_str().unwrap(),
            "-",
        ],
        source,
    );
    assert!(ok, "stderr: {stderr}");
    let a = std::fs::read(out.with_file_name("sweep-differ-001.png")).unwrap();
    let b = std::fs::read(out.with_file_name("sweep-differ-002.png")).unwrap();
    assert_ne!(a, b, "different seeds must render different pixels");
}

/// Issue #753: the flag CLI's sweep also seeds the native noise table, so a
/// noise-only piece (no `srand`) differs per seed and repeats per seed, and
/// does not trigger the "had no effect" warning.
#[test]
fn sweep_seed_varies_native_noise() {
    let out = tmp("sweep-noise.png");
    let source = "0 1 9 { /i exch def 0 1 9 { /j exch def \
        i 0.37 mul j 0.37 mul 3 0.5 2 fbm2 0.5 add setgray \
        i 2 mul j 2 mul 2 2 rectfill } for } for";
    let (ok, _out_text, stderr) = run(
        &[
            "--page",
            "20x20",
            "--sweep-seed",
            "1,2,1",
            "--png",
            out.to_str().unwrap(),
            "-",
        ],
        source,
    );
    assert!(ok, "stderr: {stderr}");
    assert!(!stderr.contains("never called"), "stderr: {stderr}");
    let frame =
        |n: u32| std::fs::read(out.with_file_name(format!("sweep-noise-00{n}.png"))).unwrap();
    assert_ne!(
        frame(1),
        frame(2),
        "different seeds must give different noise"
    );
    assert_eq!(frame(1), frame(3), "the same seed must give the same frame");
}

/// The reproducible-art doctrine, through a sweep: the same seed
/// listed twice must render byte-identical frames.
#[test]
fn sweep_seed_repeated_value_is_byte_identical() {
    let out = tmp("sweep-same.png");
    let source = "7 srand rand 255 mod 255 div rand 255 mod 255 div rand 255 mod 255 div setrgbcolor \
         0 0 20 20 rectfill";
    let (ok, _out_text, stderr) = run(
        &[
            "--page",
            "20x20",
            "--sweep-seed",
            "5,5",
            "--png",
            out.to_str().unwrap(),
            "-",
        ],
        source,
    );
    assert!(ok, "stderr: {stderr}");
    let a = std::fs::read(out.with_file_name("sweep-same-001.png")).unwrap();
    let b = std::fs::read(out.with_file_name("sweep-same-002.png")).unwrap();
    assert_eq!(a, b, "same seed twice must render byte-identical frames");
}

#[test]
fn sweep_seed_warns_when_source_never_calls_srand() {
    let out = tmp("sweep-no-srand.png");
    let (ok, _out_text, stderr) = run(
        &[
            "--page",
            "20x20",
            "--sweep-seed",
            "1,2",
            "--png",
            out.to_str().unwrap(),
            "-",
        ],
        "0 0 20 20 rectfill",
    );
    assert!(ok, "a missing srand call isn't a program failure: {stderr}");
    assert!(stderr.contains("never called srand"), "stderr: {stderr}");
}

/// Issue #202: a seeded library call saves the caller's stream with
/// `rrand` and restores it with `srand`. A sweep forces every ordinary
/// `srand`, but the restore must put the saved stream back, or a piece
/// that replays its own random draws (Alpine Lake's reflection) stops
/// matching itself. Here the "replay" after a restore must draw the same
/// colour as the original, for every swept seed.
#[test]
fn sweep_seed_leaves_an_rrand_restore_alone() {
    let out = tmp("sweep-restore.png");
    let source = "7 srand rand pop /saved rrand def \
         rand 255 mod 255 div rand 255 mod 255 div rand 255 mod 255 div setrgbcolor \
         0 0 10 20 rectfill \
         saved srand \
         rand 255 mod 255 div rand 255 mod 255 div rand 255 mod 255 div setrgbcolor \
         10 0 10 20 rectfill";
    let (ok, _out_text, stderr) = run(
        &[
            "--page",
            "20x20",
            "--sweep-seed",
            "1,2",
            "--png",
            out.to_str().unwrap(),
            "-",
        ],
        source,
    );
    assert!(ok, "stderr: {stderr}");
    for frame in ["sweep-restore-001.png", "sweep-restore-002.png"] {
        let pixmap = Pixmap::load_png(out.with_file_name(frame)).expect("decode frame");
        let px = |x: u32| -> [u8; 4] {
            let i = ((10 * pixmap.width() + x) * 4) as usize;
            pixmap.data()[i..i + 4].try_into().unwrap()
        };
        assert_eq!(px(5), px(15), "{frame}: the restored stream must replay");
    }
}

/// The generic named-parameter sweep, and that a contact sheet lays
/// cells out left-to-right in sweep order: three frames each painted
/// a distinct solid color keyed off the swept value, probed at each
/// cell's center after compositing.
#[test]
fn sweep_param_orders_contact_sheet_cells_left_to_right() {
    let sheet = tmp("sweep-hue-sheet.png");
    let source = "/Shade where { pop Shade } { 0 } ifelse dup dup setrgbcolor 0 0 10 10 rectfill";
    let (ok, _out_text, stderr) = run(
        &[
            "--page",
            "10x10",
            "--sweep",
            "Shade=0,0.5,1",
            "--contact-sheet",
            sheet.to_str().unwrap(),
            "--grid",
            "3x1",
            "-",
        ],
        source,
    );
    assert!(ok, "stderr: {stderr}");
    let pixmap = Pixmap::load_png(&sheet).expect("decode contact sheet");
    // 3 cells of 10px + 2 gaps of 4px (contact_sheet::GAP) = 38.
    assert_eq!(pixmap.width(), 38);
    let sample = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * pixmap.width() + x) * 4) as usize;
        pixmap.data()[i..i + 4].try_into().unwrap()
    };
    let cell0 = sample(5, 5);
    let cell1 = sample(19, 5); // 10 + 4(gap) + 5
    let cell2 = sample(33, 5); // 20 + 8(gap) + 5
    assert_eq!(cell0, [0, 0, 0, 255], "Shade=0 -> black");
    assert_eq!(cell2, [255, 255, 255, 255], "Shade=1 -> white");
    assert!(
        cell1[0] == cell1[1] && cell1[1] == cell1[2] && cell1[0] > 0 && cell1[0] < 255,
        "Shade=0.5 -> a mid gray strictly between black and white, got {cell1:?}"
    );
}

/// No `--grid` given: the default layout is `ceil(sqrt(n))` columns.
/// 3 frames -> 2 columns, 2 rows (one cell blank).
#[test]
fn contact_sheet_default_grid_layout_is_square_ish() {
    let sheet = tmp("sweep-default-grid.png");
    let (ok, _out, stderr) = run(
        &[
            "--page",
            "10x10",
            "--sweep-seed",
            "1,2,3",
            "--contact-sheet",
            sheet.to_str().unwrap(),
            "-",
        ],
        "0.4 0.4 0.4 setrgbcolor 0 0 10 10 rectfill",
    );
    assert!(ok, "stderr: {stderr}");
    let pixmap = Pixmap::load_png(&sheet).expect("decode contact sheet");
    // 2 cols x 2 rows of 10px cells + 1 gap (4px, contact_sheet::GAP).
    assert_eq!(pixmap.width(), 24);
    assert_eq!(pixmap.height(), 24);
}

#[test]
fn sweep_requires_an_output_flag() {
    let (ok, _out, stderr) = run(&["--sweep-seed", "1,2", "-"], "");
    assert!(!ok);
    assert!(stderr.contains("--png and/or --contact-sheet"), "{stderr}");
}

#[test]
fn sweep_rejects_incompatible_flags() {
    let (ok, _out, stderr) = run(&["--sweep-seed", "1,2", "--svg", "out.svg", "-"], "");
    assert!(!ok);
    assert!(stderr.contains("--svg"), "{stderr}");
}

#[test]
fn sweep_rejects_both_axes_at_once() {
    let (ok, _out, stderr) = run(
        &[
            "--sweep-seed",
            "1,2",
            "--sweep",
            "Foo=1,2",
            "--png",
            "out.png",
            "-",
        ],
        "",
    );
    assert!(!ok);
    assert!(stderr.contains("mutually exclusive"), "{stderr}");
}

#[test]
fn contact_sheet_grid_too_small_errors() {
    let sheet = tmp("sweep-grid-too-small.png");
    let (ok, _out, stderr) = run(
        &[
            "--sweep-seed",
            "1,2,3",
            "--contact-sheet",
            sheet.to_str().unwrap(),
            "--grid",
            "1x1",
            "-",
        ],
        "0 0 10 10 rectfill",
    );
    assert!(!ok);
    assert!(stderr.contains("--grid 1x1"), "{stderr}");
}

/// A fat-fingered `--grid` must fail cleanly at parse time, not
/// overflow the `cols * rows` multiply downstream (regression: an
/// advisor pass caught this could panic in a debug build before the
/// per-axis cap was added).
#[test]
fn contact_sheet_grid_over_the_cap_errors_at_parse_time() {
    let (ok, _out, stderr) = run(
        &[
            "--sweep-seed",
            "1,2",
            "--png",
            "out.png",
            "--grid",
            "70000x70000",
            "-",
        ],
        "",
    );
    assert!(!ok);
    assert!(stderr.contains("--grid dimensions must be"), "{stderr}");
}

/// Regression (cross-model review round 2, PR #66): `--grid` with a
/// sweep active but no `--contact-sheet` used to validate cleanly and
/// then silently do nothing -- nothing ever reads `--grid` without a
/// sheet to lay out.
#[test]
fn grid_without_contact_sheet_errors() {
    let (ok, _out, stderr) = run(
        &[
            "--sweep-seed",
            "1,2",
            "--png",
            "out.png",
            "--grid",
            "2x1",
            "-",
        ],
        "",
    );
    assert!(!ok);
    assert!(stderr.contains("--grid needs --contact-sheet"), "{stderr}");
}

/// A frame that errors doesn't abort the sweep: later frames still
/// render, and the partial canvas from the failed frame is still
/// written (this CLI's existing partial-render-on-error philosophy),
/// but the process exits nonzero so a caller knows something failed.
#[test]
fn sweep_frame_error_continues_the_sweep_and_reports_nonzero() {
    let out = tmp("sweep-error.png");
    let source = "/Div where { pop Div } { 1 } ifelse 10 exch div pop 0 0 10 10 rectfill";
    let (ok, _out_text, stderr) = run(
        &[
            "--page",
            "10x10",
            "--sweep",
            "Div=0,1",
            "--png",
            out.to_str().unwrap(),
            "-",
        ],
        source,
    );
    assert!(!ok, "a failed frame must exit nonzero");
    assert!(
        stderr.contains("frame 1/2") && stderr.contains("undefinedresult"),
        "stderr: {stderr}"
    );
    assert!(
        out.with_file_name("sweep-error-001.png").exists(),
        "the failed frame's partial canvas is still written"
    );
    assert!(out.with_file_name("sweep-error-002.png").exists());
}

/// Regression (cross-model review, PR #66): `--pstack-on-error` was
/// silently ignored for a failed sweep frame, even though the flag is
/// accepted and works for a normal (non-sweep) headless run.
#[test]
fn sweep_frame_error_honors_pstack_on_error() {
    let out = tmp("sweep-pstack.png");
    let source = "/Div where { pop Div } { 1 } ifelse 10 exch div pop 0 0 10 10 rectfill";
    let (ok, _out_text, stderr) = run(
        &[
            "--page",
            "10x10",
            "--pstack-on-error",
            "--sweep",
            "Div=0",
            "--png",
            out.to_str().unwrap(),
            "-",
        ],
        source,
    );
    assert!(!ok);
    assert!(
        stderr.contains("Operand stack"),
        "pstack printed for the failed frame: {stderr}"
    );
}

/// The error dump for an ordinary stack is unchanged by the #703 bounds.
#[test]
fn pstack_dump_small_output_is_pinned() {
    let (ok, _out, stderr) = run(
        &["--headless", "--pstack-on-error", "-"],
        "1 (a\n) /n [1 2 {3}] null mark << >> /add load 1 0 div",
    );
    assert!(!ok);
    assert_eq!(
        stderr,
        "%%[ Error: undefinedresult; OffendingCommand: div; Line: 2 ]%%\n\
         Operand stack (10): 1 (a\\n) /n [1 2 {3}] null -mark- -dict- --add-- 1 0\n",
    );
}

/// #703: a huge or deeply nested operand must not flood the error dump.
/// Each case prints a few KB, keeps the error line first and marks the cut.
#[test]
fn pstack_dump_bounds_huge_operands() {
    let cases: [(&str, String); 5] = [
        ("1M-element array", "1000000 array foo".to_string()),
        ("100k-byte string", format!("({}) foo", "a".repeat(100_000))),
        (
            "10k-deep nesting",
            format!("{}{} foo", "[".repeat(10_000), "]".repeat(10_000)),
        ),
        (
            "shared references (2^40 leaves)",
            "/a [0] def 40 { [a a] /a exch def } repeat a foo".to_string(),
        ),
        ("1M-item stack", "1000000 { 1 } repeat foo".to_string()),
    ];
    for (label, source) in &cases {
        let (ok, _out, stderr) = run(&["--headless", "--pstack-on-error", "-"], source);
        assert!(!ok, "{label} fails as written");
        assert!(
            stderr.starts_with("%%[ Error: undefined"),
            "{label}: the error line comes first"
        );
        assert!(
            stderr.len() < 16 * 1024,
            "{label}: dump is {} bytes",
            stderr.len()
        );
        assert!(
            stderr.contains("... truncated"),
            "{label}: marker: {stderr}"
        );
    }
}

/// Regression (cross-model review, PR #66): `--contact-sheet`/`--grid`
/// with no sweep axis used to validate cleanly and then silently do
/// nothing (no file written, since no code path ever consumed them).
#[test]
fn contact_sheet_without_a_sweep_axis_errors() {
    let sheet = tmp("orphan-sheet.png");
    let (ok, _out, stderr) = run(
        &[
            "--headless",
            "--contact-sheet",
            sheet.to_str().unwrap(),
            "-",
        ],
        "0 0 10 10 rectfill",
    );
    assert!(!ok);
    assert!(stderr.contains("--sweep-seed or --sweep"), "{stderr}");
    assert!(!sheet.exists());
}

/// Regression for #630: pscat rejects bad arguments and exits without reading
/// stdin. With more input than a pipe buffer holds the write cannot finish
/// before the child exits, so `run()` always meets BrokenPipe here (it used to
/// panic on it); the exit status and stderr must still be reported.
#[test]
fn run_tolerates_a_child_that_exits_before_reading_stdin() {
    let sheet = tmp("orphan-sheet-big.png");
    let big = "0 0 10 10 rectfill\n".repeat(64 * 1024);
    let (ok, _out, stderr) = run(
        &[
            "--headless",
            "--contact-sheet",
            sheet.to_str().unwrap(),
            "-",
        ],
        &big,
    );
    assert!(!ok);
    assert!(stderr.contains("--sweep-seed or --sweep"), "{stderr}");
}

/// Regression (cross-model review, PR #66): an oversized contact
/// sheet used to be rejected only *after* every frame had already
/// rendered (and stayed resident in memory). It must now fail before
/// the first frame renders -- no `pscat: sweep:` progress line at all.
#[test]
fn oversized_contact_sheet_fails_before_any_frame_renders() {
    let sheet = tmp("oversized-sheet.png");
    let (ok, stdout, stderr) = run(
        &[
            "--page",
            "8000x8000",
            "--sweep-seed",
            "1:8",
            "--contact-sheet",
            sheet.to_str().unwrap(),
            "-",
        ],
        "0 0 10 10 rectfill",
    );
    assert!(!ok);
    assert!(stderr.contains("over the"), "stderr: {stderr}");
    assert!(
        !stdout.contains("pscat: sweep:"),
        "no frame should have started rendering: {stdout}"
    );
}

// ---- --transparent (issue #146) ------------------------------------------

/// Artwork for garments: with --transparent, untouched pixels have alpha 0,
/// painted ones are opaque, and the SVG has no white backdrop rect. The
/// default run stays opaque white.
#[test]
fn transparent_flag_leaves_the_background_unpainted() {
    let art = "1 0 0 setrgbcolor 20 20 60 60 rectfill";
    let png = tmp("transparent.png");
    let svg = tmp("transparent.svg");
    let (ok, _, stderr) = run(
        &[
            "--page",
            "100x100",
            "--transparent",
            "--png",
            png.to_str().unwrap(),
            "--svg",
            svg.to_str().unwrap(),
            "-",
        ],
        art,
    );
    assert!(ok, "stderr: {stderr}");
    let pm = Pixmap::load_png(&png).expect("png");
    assert_eq!(
        pm.pixel(2, 2).unwrap().alpha(),
        0,
        "corner must be transparent"
    );
    let ink = pm.pixel(50, 50).unwrap();
    assert_eq!((ink.alpha(), ink.red()), (255, 255));
    let text = std::fs::read_to_string(&svg).unwrap();
    assert!(!text.contains("#ffffff"), "no white backdrop rect: {text}");

    let opaque = tmp("opaque.png");
    let (ok, _, stderr) = run(
        &["--page", "100x100", "--png", opaque.to_str().unwrap(), "-"],
        art,
    );
    assert!(ok, "stderr: {stderr}");
    let pm = Pixmap::load_png(&opaque).expect("png");
    let c = pm.pixel(2, 2).unwrap();
    assert_eq!((c.alpha(), c.red(), c.green()), (255, 255, 255));
}

#[test]
fn transparent_is_rejected_where_it_cannot_apply() {
    let (ok, _, stderr) = run(&["--transparent", "-e", "1 pop"], "");
    assert!(!ok && stderr.contains("--transparent"), "{stderr}");
    let png = tmp("t-halftone.png");
    let (ok, _, stderr) = run(
        &[
            "--transparent",
            "--halftone",
            "--png",
            png.to_str().unwrap(),
            "-",
        ],
        "",
    );
    assert!(!ok && stderr.contains("--halftone"), "{stderr}");
}

/// Codex review of PR #152: a contact-sheet-only sweep may use
/// --transparent; frames are blitted raw, so untouched cells keep alpha 0.
#[test]
fn transparent_works_with_a_contact_sheet_only_sweep() {
    let sheet = tmp("transparent-sheet.png");
    let (ok, _, stderr) = run(
        &[
            "--page",
            "20x20",
            "--transparent",
            "--sweep-seed",
            "1,2",
            "--contact-sheet",
            sheet.to_str().unwrap(),
            "-",
        ],
        "1 0 0 setrgbcolor 5 5 5 5 rectfill",
    );
    assert!(ok, "stderr: {stderr}");
    let pm = Pixmap::load_png(&sheet).expect("sheet");
    let alphas: Vec<u8> = (0..pm.height())
        .flat_map(|y| (0..pm.width()).map(move |x| (x, y)))
        .map(|(x, y)| pm.pixel(x, y).unwrap().alpha())
        .collect();
    assert!(
        alphas.contains(&0),
        "untouched cell pixels stay transparent"
    );
    assert!(alphas.contains(&255), "ink is opaque");
    // the 4px gutter between the two 20px cells stays clear, not white
    assert_eq!(pm.pixel(21, 2).unwrap().alpha(), 0, "gutter is transparent");
}

// --- issue #95: --selftest and --lint-strict --------------------------

#[test]
fn selftest_runs_alone() {
    // Same contract as --spool: it builds its own interpreter per block
    // and produces no page, so pairing it with a render request would
    // silently ignore one of the two.
    for extra in [
        vec!["--selftest", "lib/paintkit.ps", "--png", "out.png"],
        vec!["--selftest", "lib/paintkit.ps", "-e", "showpage"],
        vec!["--selftest", "lib/paintkit.ps", "--lint"],
        vec!["--selftest", "lib/paintkit.ps", "examples/postcard.ps"],
        // Refused rather than honored: each block renders on a fixed
        // canvas it never reads back, so accepting these would mean
        // quietly ignoring them.
        vec!["--selftest", "lib/paintkit.ps", "--page", "200x200"],
        vec!["--selftest", "lib/paintkit.ps", "--dpi", "144"],
        vec!["--selftest", "lib/paintkit.ps", "--halftone"],
        // Accepted-and-ignored is the same silent-no-op class this
        // whole feature exists to close (Codex review, PR #136).
        vec!["--selftest", "lib/paintkit.ps", "--pstack-on-error"],
        vec!["--selftest", "lib/paintkit.ps", "--speed", "10"],
        // Explicitly passed *defaults* count too: comparing each
        // option against its default value accepted these silently
        // (Codex review, PR #136).
        vec!["--selftest", "lib/paintkit.ps", "--page", "612x792"],
        vec!["--selftest", "lib/paintkit.ps", "--dpi", "72"],
        vec!["--selftest", "lib/paintkit.ps", "--speed", "100"],
    ] {
        let (ok, _, err) = run(&extra, "");
        assert!(!ok, "expected a refusal for {extra:?}");
        assert!(err.contains("--selftest runs alone"), "{err}");
    }
}

#[test]
fn selftest_list_runs_alone_too() {
    // It returned before any mode-exclusion check, so
    // `--selftest-list a.ps --selftest b.ps --png out.png` listed a.ps
    // and silently ignored both the test and the output.
    let (ok, _, err) = run(
        &["--selftest-list", "lib/artkit.ps", "--png", "out.png"],
        "",
    );
    assert!(!ok);
    assert!(err.contains("--selftest-list runs alone"), "{err}");
}

#[test]
fn selftest_list_prints_block_names() {
    let (ok, out, err) = run(&["--selftest-list", "lib/artkit.ps"], "");
    assert!(ok, "{err}");
    assert!(out.contains("scatter-validates-its-option-dict"), "{out}");
}

#[test]
fn selftest_reports_a_missing_file_without_panicking() {
    let (ok, _, err) = run(&["--selftest", "no/such/file.ps"], "");
    assert!(!ok);
    assert!(err.contains("cannot read"), "{err}");
}

#[test]
fn selftest_names_each_block_it_ran() {
    let (ok, _, err) = run(&["--selftest", "lib/paintkit.ps"], "");
    assert!(ok, "{err}");
    assert!(
        err.contains("pkribbon-rejects-a-non-callable-pressure"),
        "{err}"
    );
    assert!(err.contains("block(s) passed"), "{err}");
}

#[test]
fn lint_strict_implies_lint_and_its_mode_exclusions() {
    // --lint-strict sets `lint` too, so every place that refuses
    // --lint refuses this without naming it separately.
    let (ok, _, err) = run(&["--lint-strict", "--spool", "jobs"], "");
    assert!(!ok);
    assert!(err.contains("--spool runs alone"), "{err}");
}

#[test]
fn usage_lists_the_new_flags() {
    let (_, out, _) = run(&["--help"], "");
    assert!(out.contains("--lint-strict"), "{out}");
    assert!(out.contains("--selftest"), "{out}");
    assert!(out.contains("--selftest-list"), "{out}");
}

#[test]
fn version_flag_prints_the_build_version_and_exits_clean() {
    let want = format!("pscat {}\n", common::built_version());
    for flag in ["--version", "-V"] {
        let (ok, out, err) = run(&[flag], "");
        assert!(ok, "{flag} must exit 0; stderr: {err}");
        assert_eq!(out, want, "{flag}");
        assert!(err.is_empty(), "{flag} stderr: {err}");
    }
    let (_, usage, _) = run(&["--help"], "");
    assert!(
        usage.contains("--version"),
        "usage lists --version: {usage}"
    );
}

// --- execution limits (issue #604) ---------------------------------------

#[test]
fn max_steps_stops_a_runaway_loop_with_a_structured_error() {
    let (ok, _out, stderr) = run(
        &["--headless", "--max-steps", "100000", "-e", "{ } loop"],
        "",
    );
    assert!(!ok, "a stopped run exits nonzero");
    assert!(
        stderr.contains("%%[ Error: limitexceeded (steps);"),
        "{stderr}"
    );
}

#[test]
fn max_time_and_max_memory_stop_a_runaway() {
    let (ok, _out, stderr) = run(&["--headless", "--max-time", "0.3", "-e", "{ } loop"], "");
    assert!(!ok);
    assert!(stderr.contains("limitexceeded (time)"), "{stderr}");
    let (ok, _out, stderr) = run(
        &["--headless", "--max-memory", "50", "-e", "{ 1 } loop"],
        "",
    );
    assert!(!ok);
    assert!(stderr.contains("limitexceeded (memory)"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn limits_stop_a_whole_file_read_of_dev_zero() {
    // Issue #702: the read happens inside one operator, so the limits are
    // looked at as the bytes arrive.
    let src = "(/dev/zero) (r) file pop";
    for (flag, value, limit) in [
        ("--max-time", "0.3", "time"),
        ("--max-memory", "50", "memory"),
        ("--max-steps", "5000", "steps"),
    ] {
        let (ok, _out, stderr) = run(&["--headless", flag, value, "-e", src], "");
        assert!(!ok, "{flag}");
        assert!(
            stderr.contains(&format!("limitexceeded ({limit})")),
            "{flag}: {stderr}"
        );
    }
}

#[test]
fn stopped_cannot_catch_a_cli_limit() {
    let (ok, out, stderr) = run(
        &[
            "--headless",
            "--max-steps",
            "50000",
            "-e",
            "{ { { } loop } stopped pop } loop (survived) print",
        ],
        "",
    );
    assert!(!ok && !out.contains("survived"), "{out} {stderr}");
    assert!(stderr.contains("limitexceeded (steps)"), "{stderr}");
}

#[test]
fn a_limited_run_still_writes_the_partial_canvas() {
    let png = tmp("limit-partial.png");
    let (ok, _out, stderr) = run(
        &[
            "--page",
            "20x20",
            "--max-steps",
            "50000",
            "--png",
            png.to_str().unwrap(),
            "-",
        ],
        "0 0 20 20 rectfill { } loop",
    );
    assert!(!ok, "{stderr}");
    let img =
        Pixmap::load_png(&png).expect("the canvas is written after a limit, as after any error");
    assert_eq!(img.pixel(5, 5).unwrap().alpha(), 255);
    assert_eq!(img.pixel(5, 5).unwrap().red(), 0, "the fill is there");
}

#[test]
fn limits_are_off_by_default_and_zero_means_off() {
    let (ok, out, stderr) = run(
        &[
            "--headless",
            "--max-steps",
            "0",
            "--max-time",
            "0",
            "--max-memory",
            "0",
            "-e",
            "1 1 10000 { pop } for 3 4 add =",
        ],
        "",
    );
    assert!(ok, "{stderr}");
    assert_eq!(out.trim(), "7");
}

#[test]
fn a_program_inside_its_limits_prints_what_it_did_without_them() {
    let prog = "0 1 1 50000 { add } for =";
    let (_, free, _) = run(&["--headless", "-e", prog], "");
    let (ok, limited, stderr) = run(
        &[
            "--headless",
            "--max-steps",
            "5000000",
            "--max-time",
            "60",
            "--max-memory",
            "500",
            "-e",
            prog,
        ],
        "",
    );
    assert!(ok, "{stderr}");
    assert_eq!(free, limited);
}

/// `--max-time` takes at most a year (#1661): that runs, and anything past
/// it, including seconds that stand for `u64::MAX` ms or `Duration::MAX`,
/// is refused at the flag, before a program starts, not wrapped into a
/// deadline that has passed.
#[test]
fn a_huge_max_time_is_a_year_or_refused_never_an_instant_deadline() {
    for secs in ["31536000", "31536000.0", "1e7"] {
        let (ok, out, stderr) = run(
            &[
                "--headless",
                "--max-time",
                secs,
                "-e",
                "(PROGRAM-RAN-1661) print",
            ],
            "",
        );
        assert!(ok, "--max-time {secs}: {stderr}");
        assert!(out.contains("PROGRAM-RAN-1661"), "--max-time {secs}: {out}");
        assert!(!stderr.contains("limitexceeded"), "{stderr}");
    }
    for secs in [
        "31536000.001",
        "18446744073709551.615",
        "18446744073709551615",
        "1.7976931348623157e308",
        "1e30",
        "inf",
    ] {
        let (ok, out, stderr) = run(
            &[
                "--headless",
                "--max-time",
                secs,
                "-e",
                "(PROGRAM-RAN-1661) print",
            ],
            "",
        );
        assert!(!ok, "--max-time {secs} should be refused");
        assert!(
            stderr.contains("invalid --max-time value"),
            "{secs}: {stderr}"
        );
        assert!(!out.contains("PROGRAM-RAN-1661"), "no program ran: {out}");
    }
}

#[test]
fn bad_limit_values_are_refused() {
    for args in [
        &["--max-steps", "many"][..],
        &["--max-steps", "-5"],
        &["--max-time", "soon"],
        &["--max-time", "-1"],
        &["--max-time", "inf"],
        &["--max-memory", "lots"],
        &["--max-steps"],
    ] {
        let mut full = vec!["--headless"];
        full.extend_from_slice(args);
        full.extend(["-e", "1 pop"]);
        let (ok, _out, stderr) = run(&full, "");
        assert!(!ok, "{args:?} should be refused");
        assert!(stderr.contains("--max-"), "{args:?}: {stderr}");
    }
}

#[test]
fn spool_takes_the_limits_and_the_selftest_modes_refuse_them() {
    // `--spool` takes the limits since #701 (each job runs under them): the
    // run gets as far as the directory, which is missing here, so no window
    // opens, and the error is about the directory, not the flags.
    let dir = tmp("limit-spool-missing");
    let _ = std::fs::remove_dir_all(&dir);
    let (ok, _out, stderr) = run(&["--spool", dir.to_str().unwrap(), "--max-steps", "9"], "");
    assert!(!ok);
    assert!(stderr.contains("cannot watch"), "{stderr}");
    assert!(!stderr.contains("--max-"), "{stderr}");
    // The self-test modes run alone.
    let (ok, _out, stderr) = run(&["--selftest", "lib/artkit.ps", "--max-steps", "9"], "");
    assert!(!ok);
    assert!(stderr.contains("runs alone"), "{stderr}");
}

#[test]
fn a_limit_passed_in_the_final_slice_still_fails_the_run() {
    // A program that is over its memory cap when it ends, having never reached
    // a second slice, is not a clean run (Codex review of #604, round 1). The
    // procedure is kept (`def`): memory freed again within the slice is not
    // seen, which SECURITY.md says.
    let big = format!("/p {{ {} }} def", "0 ".repeat(100_000));
    let (ok, _out, stderr) = run(&["--headless", "--max-memory", "1", "-"], &big);
    assert!(!ok, "{stderr}");
    assert!(stderr.contains("limitexceeded (memory)"), "{stderr}");
    // The same program with room to spare is fine.
    let (ok, _out, stderr) = run(&["--headless", "--max-memory", "200", "-"], &big);
    assert!(ok, "{stderr}");
}

#[test]
fn the_largest_step_limit_does_not_overflow() {
    // u64::MAX once panicked (overflow checks) or wrapped the budget to zero.
    let (ok, out, stderr) = run(
        &[
            "--headless",
            "--max-steps",
            "18446744073709551615",
            "-e",
            "1 pop 7 =",
        ],
        "",
    );
    assert!(ok, "{stderr}");
    assert_eq!(out.trim(), "7");
}

/// #1058: the "wrote FILE" report is on stderr, so a program's own output
/// can be piped on unchanged, whichever file it writes.
#[test]
fn the_wrote_report_is_not_on_stdout() {
    let dir = common::scratch_dir("pscat-cli-wrote");
    for flag in ["--png", "--svg", "--pdf"] {
        let out = dir.join(format!("w{flag}.out"));
        let (ok, stdout, stderr) = run(
            &[flag, out.to_str().unwrap(), "-"],
            "(x) print 0 0 1 1 rectfill showpage",
        );
        assert!(ok, "{flag}: {stderr}");
        assert_eq!(stdout, "x", "{flag}: program output only");
        assert!(stderr.contains("pscat: wrote"), "{flag}: {stderr}");
    }
}

/// #1335: `common::collect` waits for a pipe's EOF with no fixed window. The
/// old helper gave up 2 s after the child exited; here the EOF comes after 3 s
/// and the drained bytes still arrive. No process timing is involved.
#[test]
fn a_pipe_that_reaches_eof_late_is_waited_for_not_timed() {
    use std::time::{Duration, Instant};
    let (tx, rx) = std::sync::mpsc::channel();
    // Taken before the sender starts, so no scheduling delay here can make the
    // measured wait shorter than the sender's 3 s.
    let started = Instant::now();
    let sender = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        tx.send(b"late".to_vec()).unwrap();
    });
    let got = common::collect(&rx, &[], Duration::from_secs(60));
    assert_eq!(got.as_deref(), Some(&b"late"[..]));
    assert!(started.elapsed() >= Duration::from_secs(3));
    sender.join().unwrap();
}

/// #1335: the one window that is left. A descendant seen alive before the
/// child exited and still alive 2 s later is the runaway the check exists to
/// catch (`tests/child_deadline.rs` runs the whole thing); `collect` gives up
/// on it long before the hang guard.
#[cfg(unix)]
#[test]
fn a_live_descendant_holding_the_pipe_is_given_up_on() {
    use std::time::{Duration, Instant};
    let mut sleeper = Command::new("sleep")
        .arg("30")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn sleep");
    let (_tx, rx) = std::sync::mpsc::channel::<Vec<u8>>(); // never sends
    let started = Instant::now();
    let got = common::collect(&rx, &[sleeper.id()], Duration::from_secs(60));
    let waited = started.elapsed();
    let _ = sleeper.kill();
    let _ = sleeper.wait();
    assert_eq!(got, None, "gave up on the live descendant");
    assert!(waited >= Duration::from_secs(2), "{waited:?}");
    assert!(waited < Duration::from_secs(30), "{waited:?}");
}

/// A child whose stdout reader is already gone when it starts (#1294, #1201).
///
/// The read end is closed before `spawn`, so the child's first write finds no
/// reader and fails with `EPIPE`, whatever the pipe's size and however fast the
/// child runs. Dropping the read end after `spawn` raced the child instead: a
/// child that wrote its output into the pipe's buffer first got no `EPIPE`. A
/// REPL then waited on its open stdin until the deadline killed it (seen on
/// Linux CI), and a short `--capabilities` exited 0 rather than 141 (seen with
/// a delay injected between `spawn` and the drop).
/// `child.stdout` is `None`, and stderr is piped for `common::wait_output`.
#[cfg(unix)]
fn spawn_with_closed_stdout(args: &[&str], stdin: Stdio) -> std::process::Child {
    let (reader, writer) = std::io::pipe().expect("a pipe for the child's stdout");
    drop(reader);
    Command::new(BIN)
        .args(args)
        .stdin(stdin)
        .stdout(writer)
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn pscat")
}

/// #1059: a reader that goes away (`| head`) is not a crash. The CLI's own
/// stdout writes end quietly, and so does a program's `print`: no Rust panic,
/// no `ioerror` report, a non-zero status, and the page still written.
#[cfg(unix)]
#[test]
fn a_closed_stdout_ends_quietly() {
    let spawn = |args: &[&str]| common::wait_output(spawn_with_closed_stdout(args, Stdio::null()));
    let out = spawn(&["--capabilities"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert!(stderr.is_empty(), "{stderr}");
    assert_eq!(out.status.code(), Some(141), "the SIGPIPE status");

    let png = common::scratch_dir("pscat-cli-epipe").join("p.png");
    let out = spawn(&[
        "--page",
        "20x20",
        "--png",
        png.to_str().unwrap(),
        "-e",
        "0 0 10 10 rectfill 1 1 200000 { = } for",
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert!(!stderr.contains("ioerror"), "{stderr}");
    assert_eq!(out.status.code(), Some(141));
    assert!(png.exists(), "the page is still written");

    // Short text with no newline is buffered; the failure shows only when
    // it is flushed, and still decides the status.
    let out = spawn(&[
        "--png",
        png.to_str().unwrap(),
        "-e",
        "(%stdout) (w) file (hello) writestring",
    ]);
    assert_eq!(out.status.code(), Some(141), "buffered output");

    // The exit still flushes a file the program left open, on a plain run and
    // on a banded one (which must not report band 1 as failed).
    let dir = common::scratch_dir("pscat-cli-epipe-flush");
    let program = format!(
        "({}/kept.txt) (w) file dup (kept) writestring pop 1 1 200000 {{ = }} for",
        dir.display()
    );
    for bands in [None, Some("2")] {
        let kept = dir.join("kept.txt");
        let _ = std::fs::remove_file(&kept);
        let mut args = vec!["--page", "20x20", "--allow-write", dir.to_str().unwrap()];
        args.extend(["--png", png.to_str().unwrap()]);
        if let Some(n) = bands {
            args.extend(["--bands", n]);
        }
        args.extend(["-e", &program]);
        let out = spawn(&args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!stderr.contains("panicked"), "{bands:?}: {stderr}");
        assert!(!stderr.contains("ioerror"), "{bands:?}: {stderr}");
        assert!(!stderr.contains("failed"), "{bands:?}: {stderr}");
        assert_eq!(out.status.code(), Some(141), "{bands:?}");
        assert_eq!(std::fs::read(&kept).unwrap(), b"kept", "{bands:?}: flushed");
    }
}

/// #1059: a REPL whose stdout reader has gone stops at once, flushing as it
/// leaves, instead of waiting on a stdin that stays open.
///
/// The reader is gone before the child starts (`spawn_with_closed_stdout`).
#[cfg(unix)]
#[test]
fn a_repl_stops_when_its_stdout_reader_goes() {
    let mut child = spawn_with_closed_stdout(&[], Stdio::piped());
    // Held open until the child has exited: it must not need the EOF.
    let stdin = child.stdin.take();
    let out = common::wait_output(child);
    drop(stdin);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert_eq!(out.status.code(), Some(141), "{stderr}");
}

/// #1117: `pscat fonts list | head` is as quiet as the rest of the CLI: no
/// panic, the SIGPIPE status. The reader is gone before the child starts, so
/// the failed write is certain rather than a race.
#[cfg(unix)]
#[test]
fn fonts_list_stops_quietly_when_its_stdout_reader_goes() {
    let home = common::scratch_dir("pscat-cli-fonts-epipe");
    let (reader, writer) = std::io::pipe().expect("a pipe for the child's stdout");
    drop(reader);
    let child = Command::new(BIN)
        .args(["fonts", "list"])
        .env("PSCAT_HOME", &home)
        .env("HOME", home.join("user"))
        .env("XDG_DATA_HOME", home.join("user/data"))
        .env_remove("PSCAT_ROOT")
        .env_remove("PSCAT_LIB")
        .stdin(Stdio::null())
        .stdout(writer)
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn pscat");
    let out = common::wait_output(child);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert!(stderr.is_empty(), "{stderr}");
    assert_eq!(out.status.code(), Some(141), "the SIGPIPE status");
}

/// #1117: a sweep whose stdout reader has gone reports no `ioerror` for the
/// frame that met it, as a plain render reports none, and still writes every
/// frame's PNG.
#[cfg(unix)]
#[test]
fn a_sweep_stops_quietly_when_its_stdout_reader_goes() {
    let dir = common::scratch_dir("pscat-cli-sweep-epipe");
    let png = dir.join("f.png");
    let prog = dir.join("p.ps");
    std::fs::write(&prog, "0 0 10 10 rectfill 1 1 200000 { = } for\n").unwrap();
    let (reader, writer) = std::io::pipe().expect("a pipe for the child's stdout");
    drop(reader);
    let child = Command::new(BIN)
        .args(["--page", "20x20", "--sweep", "X=1,2,3", "--png"])
        .arg(&png)
        .arg(&prog)
        .stdin(Stdio::null())
        .stdout(writer)
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn pscat");
    let out = common::wait_output(child);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert!(!stderr.contains("ioerror"), "{stderr}");
    assert!(!stderr.contains("failed"), "{stderr}");
    assert_eq!(out.status.code(), Some(141), "{stderr}");
    for n in 1..=3 {
        let f = dir.join(format!("f-{n:03}.png"));
        assert!(f.exists(), "{}: the frame is still written", f.display());
    }
}

/// An `ioerror` the program raises later is still reported after it caught
/// the one from a closed stdout: only the error that came from the failed
/// write is silenced.
#[cfg(unix)]
#[test]
fn only_the_error_from_the_closed_stdout_is_silenced() {
    let child = spawn_with_closed_stdout(
        &[
            "--headless",
            "-e",
            "{ 1 1 200000 { = } for } stopped pop (%stdout) (w) file read",
        ],
        Stdio::null(),
    );
    let out = common::wait_output(child);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("ioerror"), "the read's own error: {stderr}");
    assert_eq!(out.status.code(), Some(1), "{stderr}");
}
