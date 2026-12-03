//! `findencoding`, `rootfont` and `undefinefont` (issue #1272, the first
//! slice of the composite-font operators): three PLRM names that were
//! `undefined`. Every expected value was measured against Ghostscript
//! 10.07.1 (`gs -dNOSAFER -dNODISPLAY`);
//! `the_probes_agree_with_ghostscript` runs both again when `gs` is
//! installed. The `deviation_*` tests are pscat only, where it differs.
//!
//! `composefont` is still missing: it needs CMap and CIDFont resources and
//! a Type 0 font that `show` decodes, which pscat does not have yet. So
//! `rootfont` is always the current font here, as it is in gs outside a
//! composite font.

mod common;
use common::CommandDeadline as _;

use std::path::Path;
use std::process::Command;

use pscat::{Interp, Limits, PsError};

fn eval(src: &str) -> Result<Vec<String>, String> {
    let mut it = Interp::with_page(50, 50).expect("test page");
    match it.run_str(src) {
        Ok(()) => {
            let mut out = Vec::new();
            while let Ok(o) = it.pop() {
                out.push(o.repr());
            }
            out.reverse();
            Ok(out)
        }
        Err(e) => Err(format!("{e:?}").to_lowercase()),
    }
}

fn stack(src: &str) -> Vec<String> {
    eval(src).unwrap_or_else(|e| panic!("{src}: {e}"))
}

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// A Type 3 font whose `BuildChar` records whether `rootfont` is the
/// current font there, and the root font's type, in `R` and `RT`.
const TYPE3: &str = "/R null def /RT null def \
    /F3 << /FontType 3 /FontMatrix [0.001 0 0 0.001 0 0] /FontBBox [0 0 1000 1000] \
    /Encoding StandardEncoding /BuildChar { pop pop /R currentfont rootfont eq store \
    /RT rootfont /FontType get store 500 0 setcharwidth } >> definefont pop";

/// `source` -> the operand stack. An error is an entry of its own below:
/// see `ERRORS`. All values measured with gs 10.07.1.
const PROBES: &[(&str, &[&str])] = &[
    // findencoding: `key /Encoding findresource`.
    (
        "/StandardEncoding findencoding StandardEncoding eq",
        &["true"],
    ),
    (
        "/ISOLatin1Encoding findencoding ISOLatin1Encoding eq",
        &["true"],
    ),
    ("(StandardEncoding) findencoding length", &["256"]),
    (
        "/StandardEncoding findencoding /StandardEncoding /Encoding findresource eq",
        &["true"],
    ),
    (
        "/Enc1272 [/a /b /c] /Encoding defineresource pop /Enc1272 findencoding length",
        &["3"],
    ),
    (
        "/Enc1272b [/a] /Encoding defineresource pop /Enc1272b /Encoding undefineresource \
         /Enc1272b /Encoding resourcestatus",
        &["false"],
    ),
    // The built-in instances survive `undefineresource`.
    (
        "/StandardEncoding /Encoding undefineresource /StandardEncoding findencoding length",
        &["256"],
    ),
    ("/StandardEncoding findencoding 65 get", &["/A"]),
    (
        "save /Enc1272c [/x] /Encoding defineresource pop restore /Enc1272c /Encoding resourcestatus",
        &["false"],
    ),
    (
        "/findencoding where { systemdict eq } { false } ifelse",
        &["true"],
    ),
    ("systemdict /findencoding get xcheck", &["true"]),
    // rootfont: the current font, outside a composite font.
    ("systemdict /rootfont get type", &["operatortype"]),
    (
        "/Helvetica findfont 12 scalefont dup setfont rootfont eq",
        &["true"],
    ),
    (
        "/Helvetica findfont setfont rootfont currentfont eq",
        &["true"],
    ),
    (
        "/Helvetica findfont 10 scalefont setfont rootfont /FontName get",
        &["/Helvetica"],
    ),
    (
        "/Helvetica findfont 12 scalefont setfont gsave /Courier findfont setfont grestore \
         rootfont /FontName get",
        &["/Helvetica"],
    ),
    ("/Helvetica findfont setfont 1 2 rootfont pop", &["1", "2"]),
    // undefinefont: `key /Font undefineresource`.
    ("systemdict /undefinefont get type", &["operatortype"]),
    (
        "/U1 /Helvetica findfont definefont pop FontDirectory /U1 known \
         /U1 undefinefont FontDirectory /U1 known",
        &["true", "false"],
    ),
    (
        "/U2 /Helvetica findfont definefont pop /U2 undefinefont /U2 /Font resourcestatus",
        &["false"],
    ),
    (
        "/U3 /Helvetica findfont definefont pop (U3) undefinefont FontDirectory /U3 known",
        &["false"],
    ),
    (
        "/U4 /Helvetica findfont definefont pop save /U4 undefinefont FontDirectory /U4 known \
         exch restore FontDirectory /U4 known",
        &["false", "true"],
    ),
    (
        "/U5 /Helvetica findfont definefont pop true setglobal /U5 undefinefont \
         false setglobal FontDirectory /U5 known",
        &["false"],
    ),
    // The font dictionary itself is still usable once its entry is gone.
    (
        "/U6 /Helvetica findfont definefont /U6 undefinefont setfont currentfont /FontName get",
        &["/Helvetica"],
    ),
    // Any key, a missing one and `null` included, is no error.
    ("/NotAFont1272 undefinefont", &[]),
    ("7 5 undefinefont", &["7"]),
    ("7 (str) undefinefont", &["7"]),
    ("7 [1 2] undefinefont", &["7"]),
    ("7 null undefinefont", &["7"]),
    ("7 true undefinefont", &["7"]),
    ("7 1.5 undefinefont", &["7"]),
    ("7 << >> undefinefont", &["7"]),
    ("7 /add load undefinefont", &["7"]),
    ("7 mark undefinefont count", &["7", "1"]),
    // `undefineresource` takes a `null` key the same way (#1272).
    ("7 null /Font undefineresource", &["7"]),
    ("7 null /Form undefineresource", &["7"]),
    ("7 null /Encoding undefineresource", &["7"]),
];

/// `source` -> the error it raises, as gs 10.07.1 raises it.
const ERRORS: &[(&str, &str)] = &[
    ("clear findencoding", "stackunderflow"),
    ("clear undefinefont", "stackunderflow"),
    ("/NoSuchEncoding1272 findencoding", "undefinedresource"),
    ("(NoSuchEncoding1272) findencoding", "undefinedresource"),
    ("5 findencoding", "undefinedresource"),
    ("1.5 findencoding", "undefinedresource"),
    ("[1] findencoding", "undefinedresource"),
    ("<< >> findencoding", "undefinedresource"),
    ("null findencoding", "typecheck"),
    // A name neither gs nor pscat has (gs's fifteen Encoding resources are
    // pscat's too, #1658) is the same error.
    ("/Helvetica findencoding", "undefinedresource"),
];

#[test]
fn the_probes_give_the_values_gs_gives() {
    for (src, want) in PROBES {
        assert_eq!(stack(src), s(want), "{src}");
    }
}

#[test]
fn the_errors_are_the_ones_gs_raises() {
    for (src, want) in ERRORS {
        assert_eq!(eval(src), Err(want.to_string()), "{src}");
    }
}

/// A refused call leaves its operand in place.
#[test]
fn a_failed_findencoding_leaves_its_operand() {
    let mut it = Interp::new();
    assert_eq!(
        it.run_str("/NoSuchEncoding1272 findencoding"),
        Err(PsError::UndefinedResource)
    );
    assert_eq!(it.pop().map(|o| o.repr()), Ok("/NoSuchEncoding1272".into()));
}

/// Inside a Type 3 `BuildChar` the current font is the Type 3 font, and so
/// is the root font: there is no composite font above it.
#[test]
fn rootfont_inside_buildchar_is_the_type3_font() {
    assert_eq!(
        stack(&format!(
            "{TYPE3} /F3 findfont 10 scalefont setfont 0 0 moveto (A) show R RT"
        )),
        s(&["true", "3"])
    );
}

/// pscat only. With no font set, gs's `currentfont` and `rootfont` answer
/// its built-in default font dictionary; pscat has none, and `rootfont`
/// raises `invalidfont` as pscat's `currentfont` does.
#[test]
fn deviation_rootfont_with_no_font_set_is_invalidfont() {
    assert_eq!(eval("rootfont"), Err("invalidfont".into()));
    assert_eq!(eval("currentfont"), Err("invalidfont".into()));
}

/// pscat only. gs defines `findencoding` as a procedure (`packedarraytype`);
/// pscat's is an operator. Both are executable and run the same way.
#[test]
fn deviation_findencoding_is_an_operator() {
    assert_eq!(
        stack("systemdict /findencoding get type"),
        s(&["operatortype"])
    );
}

/// pscat only. gs loads a standard face such as Helvetica in global VM, so a
/// local `undefinefont` leaves `FontDirectory /Helvetica known` true there;
/// pscat has one VM and the face `findfont` put in `FontDirectory` goes.
/// `findfont` loads it again.
#[test]
fn deviation_undefinefont_removes_a_loaded_standard_face() {
    assert_eq!(
        stack(
            "/Helvetica findfont pop /Helvetica undefinefont FontDirectory /Helvetica known \
             /Helvetica findfont /FontName get"
        ),
        s(&["false", "/Helvetica"])
    );
}

/// `composefont` is the part of #1272 still to come.
#[test]
fn composefont_is_still_undefined() {
    assert_eq!(
        stack("/composefont where { pop true } { false } ifelse"),
        s(&["false"])
    );
}

// ---------------------------------------------------------------- limits

/// A 16 MiB string used as the key is made a name (copied and interned)
/// before the lookup: the copy is charged before it is made, and a refused
/// call leaves the string on the stack.
#[test]
fn a_huge_string_key_is_charged_before_it_is_made_a_name() {
    for op in ["findencoding", "undefinefont"] {
        let mut it = Interp::new();
        it.run_str("/K 16777216 string def").expect("a big string");
        it.set_limits(Limits::none().with_max_steps(1_000))
            .expect("no memory limit");
        assert_eq!(
            it.run_str(&format!("K {op}")),
            Err(PsError::StepsExceeded),
            "{op}"
        );
        assert!(it.steps_used() > 0, "{op}");
        it.set_limits(Limits::none()).expect("no memory limit");
        assert_eq!(
            it.run_str("count 1 eq exch type /stringtype eq and"),
            Ok(()),
            "{op}"
        );
        assert_eq!(it.pop().map(|o| o.repr()), Ok("true".into()), "{op}");
    }
}

/// The same key well under the step limit runs: the charge is the size of
/// the copy (a step per KiB), not a refusal of every string.
#[test]
fn a_short_string_key_runs_under_a_tight_step_limit() {
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_steps(1_000))
        .expect("no memory limit");
    it.run_str("(StandardEncoding) findencoding pop (NoFont1272) undefinefont")
        .expect("cheap");
}

/// Under a `save`, the first `undefinefont` copies all of `FontDirectory`
/// into the journal: the copy is charged before it is made, and a refused
/// call removes nothing.
#[test]
fn the_font_directory_snapshot_is_charged() {
    for op in ["undefinefont", "/Font undefineresource"] {
        let mut it = Interp::new();
        it.run_str(
            "/H /Helvetica findfont def 1 1 20000 { 20 string cvs cvn H definefont pop } for \
             /Victim1272 H definefont pop",
        )
        .expect("a big FontDirectory");
        it.set_limits(Limits::none().with_max_steps(200))
            .expect("no memory limit");
        assert_eq!(
            it.run_str(&format!("save /Victim1272 {op}")),
            Err(PsError::StepsExceeded),
            "{op}"
        );
        assert!(it.steps_used() > 0, "{op}");
        it.set_limits(Limits::none()).expect("no memory limit");
        it.run_str("FontDirectory /Victim1272 known")
            .expect("probe");
        assert_eq!(it.pop().map(|o| o.repr()), Ok("true".into()), "{op}");
    }
}

// ---------------------------------------------------------------- gs parity

fn harness(cases: &[String]) -> String {
    let mut src = String::from(
        "/T { mark exch stopped { $error /errorname get == clear } { ] == } ifelse } def\n",
    );
    for c in cases {
        src.push_str(&format!("{{ false setglobal {c} }} T\n"));
    }
    src
}

/// What one interpreter printed for the harness, and whether it exited cleanly.
struct Run {
    stdout: String,
    success: bool,
}

fn run_pscat(dir: &Path, program: &str) -> Run {
    std::fs::write(dir.join("harness.ps"), program).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pscat"))
        .args(["--headless"])
        .arg("harness.ps")
        .current_dir(dir)
        .output_deadline()
        .unwrap();
    Run {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        success: out.status.success(),
    }
}

fn run_gs(dir: &Path, program: &str) -> Run {
    std::fs::write(dir.join("harness-gs.ps"), program).unwrap();
    let out = Command::new("gs")
        .args(["-q", "-dNOSAFER", "-dBATCH", "-dNODISPLAY"])
        .arg("harness-gs.ps")
        .current_dir(dir)
        .output()
        .unwrap();
    Run {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        success: out.status.success(),
    }
}

/// The result line of each case, or why the run cannot be compared: a child
/// that failed, or printed anything but one line per case, would otherwise
/// pass by agreeing with its own truncated twin.
fn result_lines<'a>(who: &str, run: &'a Run, cases: usize) -> Result<Vec<&'a str>, String> {
    if !run.success {
        return Err(format!("{who} did not exit successfully"));
    }
    let lines: Vec<&str> = run.stdout.lines().collect();
    if lines.len() != cases {
        return Err(format!(
            "{who} printed {} lines for {cases} cases",
            lines.len()
        ));
    }
    Ok(lines)
}

#[test]
fn the_probes_agree_with_ghostscript() {
    if !common::gs_available() {
        return;
    }
    let mut cases: Vec<String> = PROBES.iter().map(|(src, _)| src.to_string()).collect();
    cases.extend(ERRORS.iter().map(|(src, _)| src.to_string()));
    cases.push(format!(
        "{TYPE3} /F3 findfont 10 scalefont setfont 0 0 moveto (A) show R RT"
    ));
    let dir = common::scratch_dir("composite-font-ops-gs");
    let program = harness(&cases);
    let (ours, theirs) = (run_pscat(&dir, &program), run_gs(&dir, &program));
    let a = result_lines("pscat", &ours, cases.len()).unwrap_or_else(|e| panic!("{e}"));
    let b = result_lines("gs", &theirs, cases.len()).unwrap_or_else(|e| panic!("{e}"));
    for (i, (a, b)) in a.into_iter().zip(b).enumerate() {
        assert_eq!(a, b, "{}", cases[i]);
    }
}
